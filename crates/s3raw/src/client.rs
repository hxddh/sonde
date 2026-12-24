//! The client: builds, signs, sends, retries and logs one request.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use chrono::{DateTime, Utc};
use reqlog::{Header, Record, RequestLog, Text};
use serde::{Deserialize, Serialize};

use crate::credentials::{Credentials, CredentialsProvider};
use crate::error::{ErrorKind, S3Error};
use crate::sigv4;
use crate::throttle::Throttle;

/// How buckets appear in URLs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Addressing {
    /// `https://host/bucket/key`
    Path,
    /// `https://bucket.host/key`
    Virtual,
    /// Virtual-hosted when the bucket name and the host allow it.
    #[default]
    Auto,
}

/// Retries of throttled and failed requests.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryPolicy {
    /// Attempts in total (1 = no retry).
    pub max_attempts: u32,
    pub base_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy {
            max_attempts: 5,
            base_delay_ms: 100,
            max_delay_ms: 20_000,
        }
    }
}

impl RetryPolicy {
    pub fn none() -> Self {
        RetryPolicy {
            max_attempts: 1,
            ..Default::default()
        }
    }

    /// Exponential backoff with full jitter: `rand(0, min(max, base·2^n))`.
    pub fn delay(&self, attempt: u32) -> Duration {
        let cap = self
            .base_delay_ms
            .saturating_mul(1u64 << attempt.min(20))
            .min(self.max_delay_ms);
        let ms = if cap == 0 {
            0
        } else {
            rand::random::<u64>() % (cap + 1)
        };
        Duration::from_millis(ms.max(self.base_delay_ms.min(cap) / 2))
    }
}

/// What a client talks to.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// The endpoint's id, written on every record.
    pub endpoint_id: String,
    /// `https://s3.us-east-1.amazonaws.com`, `http://127.0.0.1:9000`, ...
    pub endpoint: url::Url,
    pub region: String,
    pub addressing: Addressing,
    /// Extra trusted CA certificates (PEM).
    pub ca_pem: Option<Vec<u8>>,
    pub timeout: Duration,
    pub retry: RetryPolicy,
    /// Send `UNSIGNED-PAYLOAD` instead of hashing bodies.
    pub unsigned_payload: bool,
    pub user_agent: String,
}

impl ClientConfig {
    pub fn new(endpoint_id: &str, endpoint: &str, region: &str) -> Result<Self, S3Error> {
        let endpoint = url::Url::parse(endpoint)
            .map_err(|e| S3Error::config(format!("endpoint URL {endpoint:?}: {e}")))?;
        if !matches!(endpoint.scheme(), "http" | "https") {
            return Err(S3Error::config(format!(
                "endpoint scheme must be http or https, got {}",
                endpoint.scheme()
            )));
        }
        Ok(ClientConfig {
            endpoint_id: endpoint_id.into(),
            endpoint,
            region: region.into(),
            addressing: Addressing::Auto,
            ca_pem: None,
            timeout: Duration::from_secs(60),
            retry: RetryPolicy::default(),
            unsigned_payload: false,
            user_agent: format!("sonde/{}", env!("CARGO_PKG_VERSION")),
        })
    }
}

/// A request body.
#[derive(Debug, Clone, Default)]
pub enum Body {
    #[default]
    Empty,
    Bytes(Bytes),
    /// Sent whole, its hash not said (`UNSIGNED-PAYLOAD`).
    Unsigned(Bytes),
    /// Framed as `aws-chunked`.
    Chunked(Chunked),
    /// Sent whole under a hash that is another body's: what a probe asks a
    /// store to refuse.
    Misnamed(Bytes),
}

/// An `aws-chunked` body: its payload in chunks of `chunk` bytes (the last
/// may be shorter), each signed or none, and a checksum after them.
#[derive(Debug, Clone, Default)]
pub struct Chunked {
    pub data: Bytes,
    /// Bytes of payload a chunk; 0 is one chunk of all of it.
    pub chunk: usize,
    /// Each chunk (and the trailer) signed, as `STREAMING-AWS4-HMAC-SHA256-PAYLOAD`.
    pub signed: bool,
    /// The trailing checksum's header and value. S3 knows no unsigned
    /// framing without one.
    pub trailer: Option<(String, String)>,
    /// Its first chunk under a signature that is not its own: what a probe
    /// asks a store to refuse.
    pub forged: bool,
}

impl Chunked {
    fn payload_hash(&self) -> &'static str {
        match (self.signed, &self.trailer) {
            (true, None) => sigv4::STREAMING_SIGNED,
            (true, Some(_)) => sigv4::STREAMING_SIGNED_TRAILER,
            (false, _) => sigv4::STREAMING_UNSIGNED_TRAILER,
        }
    }

    fn headers(&self) -> Vec<(String, String)> {
        let mut out = vec![
            ("content-encoding".into(), "aws-chunked".into()),
            (
                "x-amz-decoded-content-length".into(),
                self.data.len().to_string(),
            ),
        ];
        if let Some((name, _)) = &self.trailer {
            out.push(("x-amz-trailer".into(), name.to_ascii_lowercase()));
        }
        out
    }

    /// The body on the wire. `signer`: what signs its chunks, begun from
    /// the request's own signature.
    fn framed(&self, mut signer: Option<sigv4::ChunkSigner>) -> Bytes {
        let size = if self.chunk == 0 {
            self.data.len().max(1)
        } else {
            self.chunk
        };
        let mut out = Vec::with_capacity(self.data.len() + 256);
        for (i, piece) in self
            .data
            .chunks(size)
            .chain(std::iter::once(&[][..]))
            .enumerate()
        {
            out.extend_from_slice(format!("{:x}", piece.len()).as_bytes());
            if let Some(s) = &mut signer {
                let own = s.chunk(piece);
                let sig = if self.forged && i == 0 {
                    sigv4::sha256_hex(own.as_bytes())
                } else {
                    own
                };
                out.extend_from_slice(format!(";chunk-signature={sig}").as_bytes());
            }
            out.extend_from_slice(b"\r\n");
            if !piece.is_empty() {
                out.extend_from_slice(piece);
                out.extend_from_slice(b"\r\n");
            }
        }
        if let Some((name, value)) = &self.trailer {
            let name = name.to_ascii_lowercase();
            out.extend_from_slice(format!("{name}:{value}\r\n").as_bytes());
            if let Some(s) = &mut signer {
                let sig = s.trailer(&name, value);
                out.extend_from_slice(format!("x-amz-trailer-signature:{sig}\r\n").as_bytes());
            }
        }
        out.extend_from_slice(b"\r\n");
        Bytes::from(out)
    }
}

impl Body {
    pub fn len(&self) -> u64 {
        match self {
            Body::Empty => 0,
            Body::Bytes(b) | Body::Unsigned(b) | Body::Misnamed(b) => b.len() as u64,
            Body::Chunked(c) => c.data.len() as u64,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl From<Bytes> for Body {
    fn from(b: Bytes) -> Self {
        Body::Bytes(b)
    }
}
impl From<Vec<u8>> for Body {
    fn from(b: Vec<u8>) -> Self {
        Body::Bytes(b.into())
    }
}
impl From<&'static str> for Body {
    fn from(b: &'static str) -> Self {
        Body::Bytes(Bytes::from_static(b.as_bytes()))
    }
}
impl From<String> for Body {
    fn from(b: String) -> Self {
        Body::Bytes(b.into())
    }
}

/// One S3 request.
#[derive(Debug, Clone)]
pub struct S3Request {
    pub operation: String,
    pub method: http::Method,
    pub bucket: Option<String>,
    pub key: Option<String>,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    /// The service to sign for (`s3`, `sts`).
    pub service: String,
    /// Overrides the endpoint (STS).
    pub endpoint: Option<url::Url>,
    /// Skip retries for this request (probes want the first answer).
    pub no_retry: bool,
}

impl S3Request {
    pub fn new(operation: &str, method: http::Method) -> Self {
        S3Request {
            operation: operation.into(),
            method,
            bucket: None,
            key: None,
            query: Vec::new(),
            headers: Vec::new(),
            body: Body::Empty,
            service: "s3".into(),
            endpoint: None,
            no_retry: false,
        }
    }
    pub fn bucket(mut self, b: &str) -> Self {
        self.bucket = Some(b.into());
        self
    }
    pub fn key(mut self, k: &str) -> Self {
        self.key = Some(k.into());
        self
    }
    pub fn query(mut self, k: &str, v: impl Into<String>) -> Self {
        self.query.push((k.into(), v.into()));
        self
    }
    pub fn query_opt(self, k: &str, v: Option<impl Into<String>>) -> Self {
        match v {
            Some(v) => self.query(k, v),
            None => self,
        }
    }
    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
    pub fn header_opt(self, k: &str, v: Option<impl Into<String>>) -> Self {
        match v {
            Some(v) => self.header(k, v),
            None => self,
        }
    }
    pub fn body(mut self, b: impl Into<Body>) -> Self {
        self.body = b.into();
        self
    }
    pub fn no_retry(mut self) -> Self {
        self.no_retry = true;
        self
    }
}

/// The wait before the next attempt, as a failure's answer asks:
/// `x-amz-retry-after` (milliseconds; AWS's) as the SDKs take it, no shorter
/// than the backoff's own and at most 5 s longer; else `Retry-After`
/// (seconds; Ceph's rate limits), up to 30 s.
fn asked_delay(r: &S3Response, backoff: Duration) -> Duration {
    if let Some(ms) = r
        .header("x-amz-retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok())
    {
        return Duration::from_millis(ms).clamp(backoff, backoff + Duration::from_secs(5));
    }
    match r
        .header("retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok())
    {
        Some(secs) => backoff.max(Duration::from_secs(secs.min(30))),
        None => backoff,
    }
}

/// A response, whatever its status.
#[derive(Debug, Clone)]
pub struct S3Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    pub record_id: u64,
    pub request_id: Option<String>,
    pub host_id: Option<String>,
    pub latency: Duration,
    pub retries: u32,
}

impl S3Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
    /// The error this response stands for (`None` when it succeeded).
    pub fn error(&self) -> Option<S3Error> {
        if self.is_success() {
            None
        } else {
            Some(S3Error::from_response(
                self.status,
                &self.body,
                self.request_id.clone(),
                self.host_id.clone(),
                self.record_id,
            ))
        }
    }
    /// `Err` for a non-2xx status.
    pub fn ok(self) -> Result<S3Response, S3Error> {
        match self.error() {
            Some(e) => Err(e),
            None => Ok(self),
        }
    }
}

/// A raw S3 client. Cheap to clone; clones share the HTTP pool and log.
#[derive(Clone)]
pub struct S3Client {
    cfg: Arc<ClientConfig>,
    http: reqwest::Client,
    /// The same, without a time for the whole exchange.
    streaming: reqwest::Client,
    creds: Arc<dyn CredentialsProvider>,
    log: RequestLog,
    throttle: Option<Arc<Throttle>>,
    job: Option<String>,
    /// Seconds added to the signing clock (probes of clock skew).
    skew: Arc<AtomicI64>,
}

impl std::fmt::Debug for S3Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Client")
            .field("endpoint", &self.cfg.endpoint.as_str())
            .field("credentials", &self.creds.describe())
            .finish()
    }
}

/// A response body being read: each chunk has the client's timeout to
/// arrive, the whole has none.
pub struct Download {
    resp: reqwest::Response,
    idle: Duration,
}

impl Download {
    pub fn content_length(&self) -> Option<u64> {
        self.resp.content_length()
    }

    /// The next chunk; `None` at the end. A body silent for the timeout is an
    /// error, as is one that breaks off.
    pub async fn chunk(&mut self) -> Result<Option<bytes::Bytes>, S3Error> {
        match tokio::time::timeout(self.idle, self.resp.chunk()).await {
            Ok(Ok(c)) => Ok(c),
            Ok(Err(e)) => Err(S3Error::new(ErrorKind::Transport, e.to_string())),
            Err(_) => Err(S3Error::new(
                ErrorKind::Transport,
                format!("the download stopped for {} s", self.idle.as_secs_f32()),
            )),
        }
    }
}

/// Whether `bucket` can be a DNS label under the endpoint host.
pub fn dns_compatible(bucket: &str, https: bool) -> bool {
    let len_ok = (3..=63).contains(&bucket.len());
    let chars_ok = bucket
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
    let ends_ok = !bucket.starts_with(['-', '.']) && !bucket.ends_with(['-', '.']);
    let dots_ok = !https || !bucket.contains('.');
    len_ok && chars_ok && ends_ok && dots_ok && !bucket.contains("..")
}

fn is_ip_or_local(host: &str) -> bool {
    host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok()
        || host.starts_with('[')
        || !host.contains('.')
}

const REQUEST_ID_HEADERS: &[&str] = &[
    "x-amz-request-id",
    "x-oss-request-id",
    "x-guploader-uploadid",
    "x-request-id",
    "cf-ray",
    "x-bz-request-id",
];

/// Every HTTP client sonde makes starts here: TLS through rustls and
/// aws-lc-rs (post-quantum key exchange where the store offers it, D-549),
/// the certificate checked by the operating system's verifier (its roots,
/// its policy, the trust an organisation manages). The first call makes
/// aws-lc-rs the process's provider, which reqwest needs before it builds a
/// client.
pub fn http_client() -> reqwest::ClientBuilder {
    static PROVIDER: std::sync::Once = std::sync::Once::new();
    PROVIDER.call_once(|| {
        // (a provider already installed, by the app or a test, is kept)
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
    reqwest::Client::builder()
}

impl S3Client {
    pub fn new(
        cfg: ClientConfig,
        creds: Arc<dyn CredentialsProvider>,
        log: RequestLog,
    ) -> Result<Self, S3Error> {
        let certs = match &cfg.ca_pem {
            Some(pem) => {
                let certs = reqwest::Certificate::from_pem_bundle(pem)
                    .map_err(|e| S3Error::config(format!("CA certificate: {e}")))?;
                if certs.is_empty() {
                    return Err(S3Error::config(
                        "CA certificate file holds no PEM certificate",
                    ));
                }
                certs
            }
            None => Vec::new(),
        };
        let builder = || {
            http_client()
                .connect_timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(cfg.user_agent.clone())
                .pool_max_idle_per_host(32)
                .tls_certs_merge(certs.iter().cloned())
        };
        let http = builder()
            .timeout(cfg.timeout)
            .build()
            .map_err(|e| S3Error::config(format!("HTTP client: {e}")))?;
        // no time for the whole exchange: a body of any size takes what it takes
        let streaming = builder()
            .build()
            .map_err(|e| S3Error::config(format!("HTTP client: {e}")))?;
        Ok(S3Client {
            cfg: Arc::new(cfg),
            http,
            streaming,
            creds,
            log,
            throttle: None,
            job: None,
            skew: Arc::new(AtomicI64::new(0)),
        })
    }

    pub fn config(&self) -> &ClientConfig {
        &self.cfg
    }

    pub fn log(&self) -> &RequestLog {
        &self.log
    }

    /// The HTTP client (its pool, CA roots and timeouts), for callers that
    /// stream bodies themselves.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The HTTP client without `timeout` over the whole exchange (it still
    /// gives up connecting after 10 s), for bodies of any size passed
    /// through: the caller watches for one that has stopped moving.
    pub fn http_streaming(&self) -> &reqwest::Client {
        &self.streaming
    }

    pub fn credentials_provider(&self) -> &Arc<dyn CredentialsProvider> {
        &self.creds
    }

    /// A clone whose requests share `throttle` and are tagged with `job`.
    pub fn for_job(&self, job: Option<String>, throttle: Option<Arc<Throttle>>) -> Self {
        let mut c = self.clone();
        c.job = job;
        c.throttle = throttle;
        c
    }

    /// A clone that asks another address, as it asks this one.
    pub fn with_endpoint(&self, endpoint: &str) -> Result<Self, S3Error> {
        let mut cfg = (*self.cfg).clone();
        cfg.endpoint = ClientConfig::new(&cfg.endpoint_id, endpoint, &cfg.region)?.endpoint;
        let mut c = self.clone();
        c.cfg = Arc::new(cfg);
        Ok(c)
    }

    /// A clone that records into another log.
    pub fn with_log(&self, log: RequestLog) -> Self {
        let mut c = self.clone();
        c.log = log;
        c
    }

    /// A clone with another retry policy.
    pub fn with_retry(&self, retry: RetryPolicy) -> Self {
        let mut cfg = (*self.cfg).clone();
        cfg.retry = retry;
        let mut c = self.clone();
        c.cfg = Arc::new(cfg);
        c
    }

    /// A clone that addresses buckets another way.
    pub fn with_addressing(&self, addressing: Addressing) -> Self {
        let mut cfg = (*self.cfg).clone();
        cfg.addressing = addressing;
        let mut c = self.clone();
        c.cfg = Arc::new(cfg);
        c
    }

    /// A clone that signs with `creds` (probes of what a store refuses).
    pub fn with_credentials(&self, creds: Arc<dyn CredentialsProvider>) -> Self {
        let mut c = self.clone();
        c.creds = creds;
        c
    }

    /// A clone whose signing clock is shifted by `secs` (clock-skew probes).
    pub fn with_clock_skew(&self, secs: i64) -> Self {
        let mut c = self.clone();
        c.skew = Arc::new(AtomicI64::new(secs));
        c
    }

    /// GETs (or HEADs) a URL as is, unsigned: presigned URLs. Logged like
    /// every request.
    pub async fn send_url(
        &self,
        operation: &str,
        method: http::Method,
        url: &str,
    ) -> Result<S3Response, S3Error> {
        let parsed = url::Url::parse(url).map_err(|e| S3Error::config(format!("URL: {e}")))?;
        // the parser collapses dot segments: such a URL would go elsewhere
        if raw_path(url).split('/').any(is_dot_segment) {
            return Err(S3Error::refused(DOT_SEGMENT));
        }
        let req = S3Request::new(operation, method.clone());
        let (start, time) = (Instant::now(), Utc::now());
        let sent = self.http.request(method, parsed).send().await;
        let latency = start.elapsed();
        let mut record = self.record(&req, url, &[], 0, time, latency);
        record.lists_mut().query = url::Url::parse(url)
            .map(|u| {
                u.query_pairs()
                    .map(|(k, v)| (Text::new(&k), Text::new(&v)))
                    .collect()
            })
            .unwrap_or_default();
        match sent {
            Ok(resp) => {
                let status = resp.status().as_u16();
                let headers = header_pairs(resp.headers());
                let body = match resp.bytes().await {
                    Ok(b) => b,
                    Err(e) => {
                        let msg = e.to_string();
                        record.status = Some(status);
                        record.rare_mut().transport_error = Some(msg.clone());
                        let record_id = self.log.push(record);
                        let mut err = S3Error::new(ErrorKind::Transport, msg);
                        err.record_id = Some(record_id);
                        return Err(err);
                    }
                };
                record.status = Some(status);
                record.response_bytes = Some(body.len() as u64).into();
                fill_ids(&mut record, &headers);
                record.lists_mut().response_headers =
                    headers.iter().map(|(k, v)| Header::new(k, v)).collect();
                listed(&mut record, &body);
                if !(200..300).contains(&status) && !body.is_empty() {
                    record.rare_mut().error_body = Some(String::from_utf8_lossy(&body).to_string());
                }
                let (request_id, host_id) = (
                    record.rare().request_id.clone(),
                    record.rare().host_id.clone(),
                );
                let record_id = self.log.push(record);
                Ok(S3Response {
                    status,
                    headers,
                    body,
                    record_id,
                    request_id,
                    host_id,
                    latency,
                    retries: 0,
                })
            }
            Err(e) => {
                record.rare_mut().transport_error = Some(e.to_string());
                let id = self.log.push(record);
                let mut err = S3Error::new(ErrorKind::Transport, e.to_string());
                err.record_id = Some(id);
                Err(err)
            }
        }
    }

    pub async fn credentials(&self) -> Result<Option<Credentials>, S3Error> {
        self.creds
            .credentials()
            .await
            .map_err(|e| S3Error::new(ErrorKind::Credentials, e))
    }

    fn path_style(&self, bucket: &str) -> bool {
        let unsafe_host = bucket.is_empty()
            || bucket.bytes().any(|b| {
                b.is_ascii_control()
                    || b.is_ascii_whitespace()
                    || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'@' | b':')
            });
        match self.cfg.addressing {
            Addressing::Path => true,
            Addressing::Virtual => unsafe_host,
            Addressing::Auto => {
                let host = self.cfg.endpoint.host_str().unwrap_or("");
                unsafe_host
                    || is_ip_or_local(host)
                    || !dns_compatible(bucket, self.cfg.endpoint.scheme() == "https")
            }
        }
    }

    /// The scheme://host[:port], the canonical (encoded) path, and the host header.
    pub fn address(
        &self,
        endpoint: &url::Url,
        bucket: Option<&str>,
        key: Option<&str>,
    ) -> (String, String, String) {
        self.address_raw(endpoint, bucket, key.map(encode_key).as_deref())
    }

    /// [`S3Client::address`] for a key already written for the wire
    /// (percent-encoded by whoever sent it): it goes into the path as it is,
    /// byte for byte, so `a%2Fb`, `%FF` or `a//b` reach the store as sent.
    /// The path is the one to send, not the one to sign
    /// ([`sigv4::canonical_uri`]).
    pub fn address_raw(
        &self,
        endpoint: &url::Url,
        bucket: Option<&str>,
        raw_key: Option<&str>,
    ) -> (String, String, String) {
        let scheme = endpoint.scheme();
        let mut host = endpoint.host_str().unwrap_or("").to_string();
        let port = endpoint.port().map(|p| format!(":{p}")).unwrap_or_default();
        let base = endpoint.path().trim_end_matches('/').to_string();
        let mut path = base;
        if let Some(b) = bucket {
            if self.path_style(b) {
                path.push('/');
                path.push_str(&sigv4::uri_encode(b, false));
            } else {
                host = format!("{b}.{host}");
            }
        }
        path.push('/');
        if let Some(k) = raw_key {
            path.push_str(k);
        }
        let host_header = format!("{host}{port}");
        (format!("{scheme}://{host_header}"), path, host_header)
    }

    /// A presigned URL for `method` on `bucket/key`.
    pub async fn presign(
        &self,
        method: &str,
        bucket: &str,
        key: &str,
        expires_secs: u64,
        extra_query: &[(String, String)],
    ) -> Result<String, S3Error> {
        let creds = self
            .credentials()
            .await?
            .ok_or_else(|| S3Error::config("presigning needs credentials"))?;
        let (origin, path, host) = self.address(&self.cfg.endpoint, Some(bucket), Some(key));
        let time = Utc::now() + chrono::Duration::seconds(self.skew.load(Ordering::Relaxed));
        let (query, _) = sigv4::presign(
            method,
            &path,
            &host,
            extra_query,
            &self.cfg.region,
            "s3",
            time,
            expires_secs,
            &creds,
        );
        Ok(format!("{origin}{path}?{}", sigv4::canonical_query(&query)))
    }

    /// Sends a request; any status is an `Ok`. Retries throttled and failed
    /// attempts by the policy; each attempt is a record of its own.
    pub async fn send_raw(&self, req: S3Request) -> Result<S3Response, S3Error> {
        let attempts = if req.no_retry {
            1
        } else {
            self.cfg.retry.max_attempts.max(1)
        };
        let mut attempt = 0;
        loop {
            let result = self.attempt(&req, attempt).await;
            let retryable = match &result {
                Ok(r) => is_retryable_status(r),
                Err(e) => e.kind == ErrorKind::Transport,
            };
            if !retryable || attempt + 1 >= attempts {
                return result;
            }
            let mut delay = self.cfg.retry.delay(attempt);
            if let Ok(r) = &result {
                delay = asked_delay(r, delay);
            }
            tracing::debug!(op = %req.operation, attempt, ?delay, "retrying");
            tokio::time::sleep(delay).await;
            attempt += 1;
        }
    }

    /// Sends a request; a non-2xx status is an `Err`.
    pub async fn send(&self, req: S3Request) -> Result<S3Response, S3Error> {
        self.send_raw(req).await?.ok()
    }

    /// Sends a GET and returns its body unread, for downloads of any size:
    /// the timeout is for the headers and then for each stretch of silence,
    /// never for the whole. Logged when the headers arrive.
    pub async fn send_stream(&self, req: S3Request) -> Result<(Download, u64), S3Error> {
        let _permit = match &self.throttle {
            Some(t) => Some(t.acquire().await),
            None => None,
        };
        let Prepared {
            request,
            url,
            headers: sent_headers,
        } = self.prepare(&req).await?;
        let prepared = Meta {
            url,
            headers: sent_headers,
        };
        let (start, time) = (Instant::now(), Utc::now());
        let idle = self.cfg.timeout;
        let sent = match tokio::time::timeout(idle, self.streaming.execute(request)).await {
            Ok(sent) => sent,
            Err(_) => {
                let msg = format!("no answer in {} s", idle.as_secs_f32());
                let mut record = self.record(
                    &req,
                    &prepared.url,
                    &prepared.headers,
                    0,
                    time,
                    start.elapsed(),
                );
                record.rare_mut().transport_error = Some(msg.clone());
                let mut err = S3Error::new(ErrorKind::Transport, msg);
                err.record_id = Some(self.log.push(record));
                return Err(err);
            }
        };
        let latency = start.elapsed();
        match sent {
            Ok(resp) => {
                let status = resp.status().as_u16();
                let headers = header_pairs(resp.headers());
                let mut record =
                    self.record(&req, &prepared.url, &prepared.headers, 0, time, latency);
                record.status = Some(status);
                record.response_bytes = resp.content_length().into();
                fill_ids(&mut record, &headers);
                record.lists_mut().response_headers =
                    headers.iter().map(|(k, v)| Header::new(k, v)).collect();
                if !(200..300).contains(&status) {
                    let rid = record.rare().request_id.clone();
                    let hid = record.rare().host_id.clone();
                    let body = resp.bytes().await.unwrap_or_default();
                    record.rare_mut().error_body = Some(String::from_utf8_lossy(&body).to_string());
                    let id = self.log.push(record);
                    return Err(S3Error::from_response(status, &body, rid, hid, id));
                }
                let id = self.log.push(record);
                Ok((Download { resp, idle }, id))
            }
            Err(e) => Err(self.transport_error(&req, &prepared, 0, time, latency, e)),
        }
    }

    async fn attempt(&self, req: &S3Request, attempt: u32) -> Result<S3Response, S3Error> {
        let _permit = match &self.throttle {
            Some(t) => Some(t.acquire().await),
            None => None,
        };
        let Prepared {
            request,
            url,
            headers: sent_headers,
        } = self.prepare(req).await?;
        let prepared = Meta {
            url,
            headers: sent_headers,
        };
        // the record's time is when the request went, as the proxy's is
        let (start, time) = (Instant::now(), Utc::now());
        let sent = self.http.execute(request).await;
        match sent {
            Ok(resp) => {
                let status = resp.status().as_u16();
                let headers = header_pairs(resp.headers());
                let body = match resp.bytes().await {
                    Ok(b) => b,
                    Err(e) => {
                        return Err(self.transport_error(
                            req,
                            &prepared,
                            attempt,
                            time,
                            start.elapsed(),
                            e,
                        ));
                    }
                };
                let latency = start.elapsed();
                let mut record = self.record(
                    req,
                    &prepared.url,
                    &prepared.headers,
                    attempt,
                    time,
                    latency,
                );
                record.status = Some(status);
                record.response_bytes = Some(body.len() as u64).into();
                fill_ids(&mut record, &headers);
                record.lists_mut().response_headers =
                    headers.iter().map(|(k, v)| Header::new(k, v)).collect();
                listed(&mut record, &body);
                if !(200..300).contains(&status) && !body.is_empty() {
                    record.rare_mut().error_body = Some(String::from_utf8_lossy(&body).to_string());
                }
                let request_id = record.rare().request_id.clone();
                let host_id = record.rare().host_id.clone();
                let record_id = self.log.push(record);
                Ok(S3Response {
                    status,
                    headers,
                    body,
                    record_id,
                    request_id,
                    host_id,
                    latency,
                    retries: attempt,
                })
            }
            Err(e) => Err(self.transport_error(req, &prepared, attempt, time, start.elapsed(), e)),
        }
    }

    fn transport_error(
        &self,
        req: &S3Request,
        prepared: &Meta,
        attempt: u32,
        time: DateTime<Utc>,
        latency: Duration,
        e: reqwest::Error,
    ) -> S3Error {
        let mut msg = e.to_string();
        let mut src: Option<&dyn std::error::Error> = std::error::Error::source(&e);
        while let Some(s) = src {
            msg.push_str(": ");
            msg.push_str(&s.to_string());
            src = s.source();
        }
        let mut record = self.record(
            req,
            &prepared.url,
            &prepared.headers,
            attempt,
            time,
            latency,
        );
        record.rare_mut().transport_error = Some(msg.clone());
        let id = self.log.push(record);
        let mut err = S3Error::new(ErrorKind::Transport, msg);
        err.record_id = Some(id);
        err
    }

    fn record(
        &self,
        req: &S3Request,
        url: &str,
        headers: &[(String, String)],
        attempt: u32,
        time: DateTime<Utc>,
        latency: Duration,
    ) -> Record {
        Record {
            id: 0,
            time,
            kind: req.operation.as_str().into(),
            method: req.method.as_str().into(),
            bucket: req.bucket.as_deref().map(Into::into),
            key: req.key.as_deref().map(Into::into),
            status: None,
            latency_ms: latency.as_secs_f64() * 1000.0,
            retries: u16::try_from(attempt).unwrap_or(u16::MAX),
            request_bytes: Some(req.body.len()).into(),
            response_bytes: None.into(),
            first_byte_ms: None.into(),
            rare: reqlog::Rare {
                endpoint: self.cfg.endpoint_id.as_str().into(),
                url: url.to_string(),
                request_body: match &req.body {
                    Body::Bytes(b) if reqlog::is_control_operation(&req.operation) => {
                        Some(String::from_utf8_lossy(b).into_owned())
                    }
                    _ => None,
                },
                region: Some(self.cfg.region.as_str().into()),
                job: self.job.clone(),
                ..Default::default()
            }
            .into(),
            lists: reqlog::Lists {
                query: req
                    .query
                    .iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect(),
                request_headers: headers.iter().map(|(k, v)| Header::new(k, v)).collect(),
                ..Default::default()
            }
            .into(),
        }
    }

    async fn prepare(&self, req: &S3Request) -> Result<Prepared, S3Error> {
        // the URL library collapses `.` and `..` segments, percent-encoded
        // or not: the request would reach another key than the one signed
        if req.key.as_deref().is_some_and(has_dot_segment) {
            return Err(S3Error::refused(DOT_SEGMENT));
        }
        let endpoint = req
            .endpoint
            .clone()
            .unwrap_or_else(|| self.cfg.endpoint.clone());
        let (origin, path, host) =
            self.address(&endpoint, req.bucket.as_deref(), req.key.as_deref());
        let query = sigv4::canonical_query(&req.query);
        let url = if query.is_empty() {
            format!("{origin}{path}")
        } else {
            format!("{origin}{path}?{query}")
        };

        let (payload_hash, mut body_bytes, mut extra): (String, Bytes, Vec<(String, String)>) =
            match &req.body {
                Body::Empty => {
                    let h = if self.cfg.unsigned_payload {
                        sigv4::UNSIGNED_PAYLOAD.to_string()
                    } else {
                        sigv4::EMPTY_SHA256.to_string()
                    };
                    (h, Bytes::new(), vec![])
                }
                Body::Bytes(b) => {
                    let h = if self.cfg.unsigned_payload {
                        sigv4::UNSIGNED_PAYLOAD.to_string()
                    } else {
                        sigv4::sha256_hex(b)
                    };
                    (h, b.clone(), vec![])
                }
                Body::Unsigned(b) => (sigv4::UNSIGNED_PAYLOAD.to_string(), b.clone(), vec![]),
                Body::Misnamed(b) => {
                    let another = sigv4::sha256_hex(sigv4::sha256_hex(b).as_bytes());
                    (another, b.clone(), vec![])
                }
                // framed below: its chunks are signed from the request's signature
                Body::Chunked(c) => (c.payload_hash().to_string(), Bytes::new(), c.headers()),
            };

        let creds = self.credentials().await?;
        let time = Utc::now() + chrono::Duration::seconds(self.skew.load(Ordering::Relaxed));
        let mut headers: Vec<(String, String)> = req.headers.clone();
        headers.append(&mut extra);
        headers.push(("host".into(), host.clone()));
        let mut signer = None;
        if let Some(c) = &creds {
            let region = if req.service == "sts" && self.cfg.region.is_empty() {
                "us-east-1"
            } else {
                &self.cfg.region
            };
            let sig = sigv4::sign_headers(
                &mut headers,
                req.method.as_str(),
                &path,
                &req.query,
                &payload_hash,
                region,
                &req.service,
                time,
                c,
            );
            signer = Some(sigv4::ChunkSigner::new(&sig, region, &req.service, time, c));
        }
        if let Body::Chunked(c) = &req.body {
            if c.signed && signer.is_none() {
                return Err(S3Error::config(
                    "signed chunks need credentials, and this endpoint has none".to_string(),
                ));
            }
            body_bytes = c.framed(signer.filter(|_| c.signed));
        }

        let mut rb = self.http.request(req.method.clone(), &url);
        for (k, v) in &headers {
            if k.eq_ignore_ascii_case("host") {
                continue;
            }
            rb = rb.header(k.as_str(), v.as_bytes());
        }
        if body_bytes.is_empty() && matches!(req.method, http::Method::PUT | http::Method::POST) {
            // hyper sends no Content-Length for an empty body; S3 wants one
            rb = rb.header("content-length", "0");
            headers.push(("content-length".into(), "0".into()));
        }
        if !body_bytes.is_empty() || matches!(req.method, http::Method::PUT | http::Method::POST) {
            rb = rb.body(body_bytes);
        }
        let request = rb
            .build()
            .map_err(|e| S3Error::config(format!("request: {e}")))?;
        Ok(Prepared {
            request,
            url,
            headers,
        })
    }
}

struct Prepared {
    request: reqwest::Request,
    url: String,
    headers: Vec<(String, String)>,
}

struct Meta {
    url: String,
    headers: Vec<(String, String)>,
}

fn is_retryable_status(r: &S3Response) -> bool {
    matches!(r.status, 500 | 502 | 503 | 504 | 429)
        || (r.status == 400 && r.text().contains("<Code>RequestTimeout</Code>"))
        // signed again, with the clock as it is now
        || (r.status == 403 && r.text().contains("<Code>RequestTimeTooSkewed</Code>"))
}

/// Header (name, value) pairs of a map, values read lossily.
pub fn header_pairs(map: &http::HeaderMap) -> Vec<(String, String)> {
    map.iter()
        .map(|(k, v)| {
            (
                k.as_str().to_string(),
                String::from_utf8_lossy(v.as_bytes()).to_string(),
            )
        })
        .collect()
}

/// A listing answered well says on its record how many keys it listed
/// ([`reqlog::KEYS_HEADER`]).
fn listed(record: &mut Record, body: &[u8]) {
    if reqlog::is_listing(&record.kind) && record.status.is_some_and(|s| s < 300) {
        let mut k = reqlog::KeyCounter::default();
        k.feed(body);
        record
            .lists_mut()
            .response_headers
            .push(Header::new(reqlog::KEYS_HEADER, k.keys.to_string()));
    }
}

/// Fills a record's request id and host id from response headers.
pub fn fill_ids(record: &mut Record, headers: &[(String, String)]) {
    for name in REQUEST_ID_HEADERS {
        if let Some((_, v)) = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
            record.rare_mut().request_id = Some(v.clone());
            break;
        }
    }
    record.rare_mut().host_id = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("x-amz-id-2"))
        .map(|(_, v)| v.clone());
}

/// What a request for a key the HTTP library would rewrite is refused with.
pub const DOT_SEGMENT: &str = "a key with a . or .. segment cannot be sent correctly: sonde's HTTP library \
     collapses such segments, so the request would reach another object. Nothing was sent.";

/// Whether a key has a `.` or `..` segment between its slashes: a key the
/// HTTP library cannot put on the wire as it is.
pub fn has_dot_segment(key: &str) -> bool {
    key.split('/').any(|seg| seg == "." || seg == "..")
}

/// Whether an error is the local refusal of such a key.
pub fn is_dot_segment_refusal(e: &S3Error) -> bool {
    e.kind == ErrorKind::Refused && e.message == DOT_SEGMENT
}

/// A path segment a URL parser takes for `.` or `..`, encoded or not.
fn is_dot_segment(seg: &str) -> bool {
    let plain = seg.to_ascii_lowercase().replace("%2e", ".");
    plain == "." || plain == ".."
}

/// The path of a URL as written, before any parser normalises it.
fn raw_path(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let rest = &rest[..end];
    match rest.find('/') {
        Some(i) => &rest[i..],
        None => "/",
    }
}

/// Encodes a key for the path: each byte outside the unreserved set, and
/// the dot segments `.` and `..` (which URL parsers would collapse).
pub fn encode_key(key: &str) -> String {
    key.split('/')
        .map(|seg| match seg {
            "." => "%2E".to_string(),
            ".." => "%2E%2E".to_string(),
            s => sigv4::uri_encode(s, false),
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::StaticProvider;

    #[test]
    fn a_throttle_a_timeout_and_a_skewed_clock_are_sent_again_and_a_403_is_not() {
        let answer = |status: u16, code: &str| S3Response {
            status,
            headers: Vec::new(),
            body: Bytes::from(format!("<Error><Code>{code}</Code></Error>")),
            record_id: 0,
            request_id: None,
            host_id: None,
            latency: Duration::ZERO,
            retries: 0,
        };
        assert!(is_retryable_status(&answer(503, "SlowDown")));
        assert!(is_retryable_status(&answer(400, "RequestTimeout")));
        assert!(is_retryable_status(&answer(403, "RequestTimeTooSkewed")));
        assert!(!is_retryable_status(&answer(403, "AccessDenied")));
        assert!(!is_retryable_status(&answer(400, "InvalidRequest")));
    }

    #[test]
    fn a_retry_waits_as_the_answer_asks() {
        let with = |h: &[(&str, &str)]| S3Response {
            status: 503,
            headers: h
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: Bytes::new(),
            record_id: 0,
            request_id: None,
            host_id: None,
            latency: Duration::ZERO,
            retries: 0,
        };
        let ms = Duration::from_millis;
        let backoff = ms(80);
        assert_eq!(asked_delay(&with(&[]), backoff), backoff);
        // AWS's, in ms: as asked, never under the backoff, at most 5 s over it
        assert_eq!(
            asked_delay(&with(&[("x-amz-retry-after", "500")]), backoff),
            ms(500)
        );
        assert_eq!(
            asked_delay(&with(&[("x-amz-retry-after", "10")]), backoff),
            backoff
        );
        assert_eq!(
            asked_delay(&with(&[("x-amz-retry-after", "60000")]), backoff),
            ms(5080)
        );
        // the standard one, in seconds (Ceph 21.2's rate limits)
        assert_eq!(
            asked_delay(&with(&[("Retry-After", "2")]), backoff),
            ms(2000)
        );
        assert_eq!(
            asked_delay(&with(&[("Retry-After", "600")]), backoff),
            ms(30_000)
        );
    }

    fn client(endpoint: &str, addressing: Addressing) -> S3Client {
        let mut cfg = ClientConfig::new("t", endpoint, "us-east-1").unwrap();
        cfg.addressing = addressing;
        S3Client::new(cfg, Arc::new(StaticProvider(None)), RequestLog::new(10)).unwrap()
    }

    /// A store that answers a GET with `chunks` chunks, `gap` apart.
    async fn dribble(chunks: usize, gap: Duration) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut c, _) = l.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = c.read(&mut buf).await;
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", chunks * 4);
            c.write_all(head.as_bytes()).await.unwrap();
            for _ in 0..chunks {
                tokio::time::sleep(gap).await;
                if c.write_all(b"data").await.is_err() {
                    return;
                }
            }
        });
        format!("http://{addr}")
    }

    /// A store that answers every request `wait` after it arrives.
    async fn slow(wait: Duration) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut c, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = c.read(&mut buf).await;
                    tokio::time::sleep(wait).await;
                    let _ = c
                        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\ndata")
                        .await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn a_record_is_timed_from_when_its_request_was_sent() {
        let url = slow(Duration::from_millis(500)).await;
        let c = client(&url, Addressing::Path);
        let get = || {
            S3Request::new("GetObject", http::Method::GET)
                .bucket("b")
                .key("k")
                .no_retry()
        };
        let sent = Utc::now();
        let r = c.send_raw(get()).await.unwrap();
        let (_, streamed) = c.send_stream(get()).await.unwrap();
        let sent_again = Utc::now() - chrono::Duration::milliseconds(500);
        let at = |id| c.log.get(id).unwrap().time;
        // its start, not its end half a second later
        let early = |t: chrono::DateTime<Utc>, from: chrono::DateTime<Utc>| {
            (t - from).num_milliseconds().abs() < 200
        };
        assert!(
            early(at(r.record_id), sent),
            "{} vs {sent}",
            at(r.record_id)
        );
        assert!(
            early(at(streamed), sent_again),
            "{} vs {sent_again}",
            at(streamed)
        );
    }

    async fn download(url: &str, timeout: Duration) -> Result<usize, S3Error> {
        let mut cfg = ClientConfig::new("t", url, "us-east-1").unwrap();
        cfg.timeout = timeout;
        let c = S3Client::new(cfg, Arc::new(StaticProvider(None)), RequestLog::new(10)).unwrap();
        let (mut body, _) = c
            .send_stream(
                S3Request::new("GetObject", http::Method::GET)
                    .bucket("b")
                    .key("k"),
            )
            .await?;
        let mut n = 0;
        while let Some(chunk) = body.chunk().await? {
            n += chunk.len();
        }
        Ok(n)
    }

    /// A store that answers 200 to every request and keeps each request line.
    async fn lines() -> (String, Arc<parking_lot::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let seen = Arc::new(parking_lot::Mutex::new(vec![]));
        let kept = seen.clone();
        tokio::spawn(async move {
            loop {
                let (mut c, _) = l.accept().await.unwrap();
                let mut got = vec![];
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut buf).await {
                        Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                        _ => break,
                    }
                }
                let text = String::from_utf8_lossy(&got).to_string();
                kept.lock()
                    .push(text.lines().next().unwrap_or_default().to_string());
                let _ = c
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .await;
            }
        });
        (format!("http://{addr}"), seen)
    }

    #[tokio::test]
    async fn a_key_with_a_dot_segment_is_refused_and_never_sent_elsewhere() {
        let (url, seen) = lines().await;
        let c = client(&url, Addressing::Path);
        let get = |k: &str| {
            S3Request::new("GetObject", http::Method::GET)
                .bucket("b")
                .key(k)
        };
        for key in ["a/../b", "./dot", "a/.", "..", "a/./b"] {
            let e = c.send_raw(get(key).no_retry()).await.unwrap_err();
            assert_eq!(e.kind, ErrorKind::Refused, "{key}: {e}");
            assert!(is_dot_segment_refusal(&e), "{key}: {e}");
            assert!(e.message.contains(". or .. segment"), "{e}");
            assert!(c.send_stream(get(key)).await.is_err(), "{key}");
        }
        // nothing reached the store: not `GET /b/b`, not anything
        assert_eq!(*seen.lock(), Vec::<String>::new());
        // dots that are not a segment of their own are a key like another,
        // and the path on the wire is the encoded key, byte for byte
        for key in ["a/..b/.c/...", "a b/x+y", "double//slash", ".hidden/..."] {
            let r = c.send_raw(get(key).no_retry()).await.unwrap();
            assert_eq!(r.status, 200);
            assert_eq!(
                seen.lock().pop().unwrap(),
                format!("GET /b/{} HTTP/1.1", encode_key(key))
            );
        }
    }

    #[tokio::test]
    async fn a_presigned_url_with_a_dot_segment_is_refused() {
        let (url, seen) = lines().await;
        let c = client(&url, Addressing::Path);
        for path in ["/b/a/../k", "/b/a/%2E%2E/k", "/b/%2e/k", "/b/a/.%2E"] {
            let e = c
                .send_url(
                    "GetObject",
                    http::Method::GET,
                    &format!("{url}{path}?X-Amz-Signature=0"),
                )
                .await
                .unwrap_err();
            assert!(is_dot_segment_refusal(&e), "{path}: {e}");
        }
        assert_eq!(*seen.lock(), Vec::<String>::new());
        let ok = format!("{url}/b/a/..k?x=1");
        c.send_url("GetObject", http::Method::GET, &ok)
            .await
            .unwrap();
        assert_eq!(seen.lock().pop().unwrap(), "GET /b/a/..k?x=1 HTTP/1.1");
    }

    #[tokio::test]
    async fn a_download_longer_than_the_timeout_is_whole() {
        // 8 chunks 100 ms apart: 800 ms through a 300 ms timeout
        let url = dribble(8, Duration::from_millis(100)).await;
        assert_eq!(
            download(&url, Duration::from_millis(300)).await.unwrap(),
            32
        );
    }

    #[tokio::test]
    async fn a_download_that_goes_quiet_is_an_error() {
        let url = dribble(2, Duration::from_millis(600)).await;
        let e = download(&url, Duration::from_millis(200))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("stopped"), "{e}");
    }

    /// A key written for the wire goes into the path as it is, under
    /// either style, and is signed as the store reads it.
    #[test]
    fn a_key_already_written_for_the_wire_is_addressed_as_it_is() {
        let raw = "a%2Fb//%ff/../c+d";
        let path_style = client("https://s3.example.com/base/", Addressing::Path);
        let ep = path_style.cfg.endpoint.clone();
        assert_eq!(
            path_style.address_raw(&ep, Some("data"), Some(raw)),
            (
                "https://s3.example.com".to_string(),
                format!("/base/data/{raw}"),
                "s3.example.com".to_string()
            )
        );
        let virtual_host = client("https://s3.example.com", Addressing::Virtual);
        let ep = virtual_host.cfg.endpoint.clone();
        let (origin, path, host) = virtual_host.address_raw(&ep, Some("data"), Some(raw));
        assert_eq!(
            (origin.as_str(), path.as_str(), host.as_str()),
            (
                "https://data.s3.example.com",
                "/a%2Fb//%ff/../c+d",
                "data.s3.example.com"
            )
        );
        assert_eq!(sigv4::canonical_uri(&path), "/a/b//%FF/../c%2Bd");
        // a key sonde names itself is written by `encode_key`, as before
        assert_eq!(
            virtual_host.address(&ep, Some("data"), Some("a b/c")).1,
            "/a%20b/c"
        );
    }

    #[test]
    fn addressing_styles() {
        let c = client("https://s3.us-east-1.amazonaws.com", Addressing::Auto);
        let ep = c.config().endpoint.clone();
        assert_eq!(
            c.address(&ep, Some("my-bucket"), Some("a b/c")),
            (
                "https://my-bucket.s3.us-east-1.amazonaws.com".into(),
                "/a%20b/c".into(),
                "my-bucket.s3.us-east-1.amazonaws.com".into()
            )
        );
        // dots over https fall back to path style
        assert_eq!(
            c.address(&ep, Some("my.bucket"), Some("k")).1,
            "/my.bucket/k"
        );
        let c = client("http://127.0.0.1:9000", Addressing::Auto);
        let ep = c.config().endpoint.clone();
        assert_eq!(
            c.address(&ep, Some("b"), Some("k")),
            (
                "http://127.0.0.1:9000".into(),
                "/b/k".into(),
                "127.0.0.1:9000".into()
            )
        );
        let c = client("http://minio.local:9000", Addressing::Virtual);
        let ep = c.config().endpoint.clone();
        assert_eq!(
            c.address(&ep, Some("b"), None),
            (
                "http://b.minio.local:9000".into(),
                "/".into(),
                "b.minio.local:9000".into()
            )
        );
        let c = client("https://gw.example.com/s3/", Addressing::Path);
        let ep = c.config().endpoint.clone();
        assert_eq!(c.address(&ep, Some("b"), Some("k")).1, "/s3/b/k");
        assert_eq!(c.address(&ep, None, None).1, "/s3/");
    }

    #[test]
    fn key_encoding() {
        assert_eq!(encode_key("a/./b/../c"), "a/%2E/b/%2E%2E/c");
        assert_eq!(encode_key("日本/x+y=z"), "%E6%97%A5%E6%9C%AC/x%2By%3Dz");
        assert_eq!(encode_key("a//b"), "a//b");
    }

    #[test]
    fn dns_names() {
        assert!(dns_compatible("abc", true));
        assert!(!dns_compatible("ABC", true));
        assert!(!dns_compatible("a.b", true));
        assert!(dns_compatible("a.b.c", false));
        assert!(!dns_compatible("ab", false));
    }

    #[test]
    fn backoff_bounds() {
        let p = RetryPolicy {
            max_attempts: 5,
            base_delay_ms: 100,
            max_delay_ms: 1000,
        };
        for a in 0..10 {
            assert!(p.delay(a) <= Duration::from_millis(1000));
        }
    }
}
