//! A local S3 endpoint for recording what an application does.
//!
//! The application talks to `http://127.0.0.1:<port>` with any credentials.
//! Each request is parsed back into bucket, key and query, re-signed with the
//! credentials of the endpoint sonde is configured for (they never leave
//! Rust, and the application never sees them), forwarded, and recorded in a
//! [`RequestLog`] with the headers the application sent. Responses stream
//! back unchanged.
//!
//! What it records is read by `sonde-analysis`: runs, operations, findings,
//! programs and trials.

mod asis;
pub mod callers;
pub mod chunked;
pub mod clients;
pub mod container;
pub mod crash;
pub mod fault;
pub mod jvm;
mod named;
pub mod op;
mod other;
pub mod part;
pub mod tls;

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use chrono::Utc;
use futures::StreamExt;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use reqlog::{Header, Record, RequestLog};
use s3raw::{S3Client, sigv4};
use tokio::net::TcpListener;

type Out = BoxBody<Bytes, std::io::Error>;

/// What the proxy lets through. A plain run records under [`Policy::Allow`]
/// and a trial's runs under [`Policy::NoDelete`], unless told otherwise
/// (`--policy`, `[record] policy`, the app's Run); a proxy built by hand
/// ([`ProxyConfig::default`]) forwards all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Policy {
    /// Everything: a program does with its data what it would without sonde.
    #[default]
    Allow,
    /// Nothing that removes data or what guards it ([`no_delete`]):
    /// deletes, aborts, lifecycle rules, bucket policies and ACLs, the
    /// public access block, versioning suspended, a legal hold lifted, a
    /// retention bypassed, but for what the recording made itself
    /// ([`Made`]). Writes go through, over an object or not. A trial's
    /// default.
    NoDelete,
    /// GET and HEAD only.
    ReadOnly,
}

impl Policy {
    /// By its name, as the flags, `sonde.toml` and the app say it.
    pub fn named(name: &str) -> Option<Policy> {
        match name {
            "allow" => Some(Policy::Allow),
            "no-delete" => Some(Policy::NoDelete),
            "read-only" => Some(Policy::ReadOnly),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Policy::Allow => "allow",
            Policy::NoDelete => "no-delete",
            Policy::ReadOnly => "read-only",
        }
    }

    /// The one of two that lets less through.
    pub fn stricter(self, other: Policy) -> Policy {
        self.max(other)
    }

    /// Why `op` is refused, if it is. No-delete goes by the method and the
    /// query as well as the name: a request the proxy cannot name is forwarded
    /// as it came, and the store may read it as a delete.
    pub fn refuses(
        self,
        method: &str,
        op: &str,
        query: &[(String, String)],
    ) -> Option<&'static str> {
        let q = |n: &str| query.iter().any(|(k, _)| k == n);
        let read = method == "GET" || method == "HEAD";
        // by the table, and by the method and the query whatever the name
        // (a bucket policy can deny its owner the bucket; combining multiple
        // subresources is ambiguous across stores with different precedence)
        let removes = !read
            && (matches!(no_delete(op), NoDelete::Refused | NoDelete::Own)
                || op::has_multiple_subresources(query)
                || method == "DELETE"
                || (method == "POST" && q("delete"))
                || (method == "PUT"
                    && (q("lifecycle")
                        || q("policy")
                        || q("publicAccessBlock")
                        || q("ownershipControls")
                        || q("acl")
                        || q("renameObject")
                        || (q("versioning") && op != "PutBucketVersioning")
                        || (q("legal-hold") && op != "PutObjectLegalHold"))));
        match self {
            Policy::Allow => None,
            Policy::NoDelete if removes => Some("no-delete"),
            Policy::ReadOnly if method != "GET" && method != "HEAD" => Some("read-only"),
            _ => None,
        }
    }

    /// Why a request is refused for what its document says, once it is
    /// read: under no-delete, versioning anything but enabled and a legal
    /// hold anything but on (or a document not read). A suspended bucket's
    /// next write replaces the version it would keep; a hold lifted leaves
    /// its version to be deleted.
    pub fn refuses_document(self, op: &str, body: Option<&str>) -> Option<&'static str> {
        let keeps = match op {
            "PutBucketVersioning" => keeps_versions,
            "PutObjectLegalHold" => keeps_hold,
            _ => return None,
        };
        (self == Policy::NoDelete && !body.is_some_and(keeps)).then_some("no-delete")
    }

    /// Why a request is refused for a header it carries: under no-delete,
    /// one that asks the store to set a governance retention aside
    /// (`x-amz-bypass-governance-retention`), on a delete or on a shorter
    /// retention, of the recording's own objects too. Without it the store
    /// itself lets a retention only grow.
    /// Or that asks MinIO to delete all there is under a bucket or a prefix
    /// (`x-minio-force-delete`): what others wrote there goes too. The header
    /// it is refused for.
    pub fn refuses_headers(self, headers: &[(String, String)]) -> Option<&'static str> {
        if self != Policy::NoDelete {
            return None;
        }
        ["x-amz-bypass-governance-retention", "x-minio-force-delete"]
            .into_iter()
            .find(|name| {
                headers.iter().any(|(k, v)| {
                    k.eq_ignore_ascii_case(name) && !v.trim().eq_ignore_ascii_case("false")
                })
            })
    }
}

/// What no-delete does with a write ([`no_delete`]). A read (GET, HEAD) is
/// never refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoDelete {
    /// Goes through: it removes nothing and lifts no guard.
    Passes,
    /// Refused, whatever it names.
    Refused,
    /// Refused, but on what the recording made itself ([`Made::may_remove`]).
    Own,
    /// Goes through when its document reads as keeping what is there
    /// ([`Policy::refuses_document`]).
    Document,
}

/// The table no-delete goes by: every operation [`op::classify`] names, and
/// `Refused` for a name it does not hold (a write sonde cannot name). Data
/// is removed by a delete, an abort, a rename and a lifecycle rule; what
/// guards it is lifted by a bucket policy, an ACL, the public access block,
/// ownership controls, versioning suspended and a legal hold turned off.
pub fn no_delete(op: &str) -> NoDelete {
    use NoDelete::*;
    match op {
        "PutObject"
        | "CopyObject"
        | "CreateMultipartUpload"
        | "UploadPart"
        | "UploadPartCopy"
        | "CompleteMultipartUpload"
        | "PutObjectTagging"
        // without the bypass header ([`Policy::refuses_headers`]) the store
        // lets a retention only grow
        | "PutObjectRetention"
        | "RestoreObject"
        | "SelectObjectContent"
        // re-encrypting keeps every byte
        | "UpdateObjectEncryption"
        | "CreateBucket"
        | "PutBucketCors"
        | "PutBucketTagging"
        | "PutBucketEncryption"
        | "PutObjectLockConfiguration"
        | "PutBucketNotificationConfiguration"
        | "PutBucketReplication"
        | "PutBucketWebsite"
        | "PutBucketLogging"
        | "PutBucketAccelerateConfiguration"
        | "PutBucketRequestPayment"
        | "PutBucketAnalyticsConfiguration"
        | "PutBucketMetricsConfiguration"
        | "PutBucketInventoryConfiguration"
        | "PutBucketIntelligentTieringConfiguration"
        // where a write without a class goes: nothing stored is changed
        | "PutBucketDefaultStorageClass" => Passes,
        "PutBucketVersioning" | "PutObjectLegalHold" => Document,
        "DeleteObject"
        | "DeleteObjects"
        | "DeleteBucket"
        | "AbortMultipartUpload"
        // who may reach an object: the recording's own to change, like its
        // own to remove
        | "PutObjectAcl" => Own,
        _ if op.starts_with("Get") || op.starts_with("List") || op.starts_with("Head") => Passes,
        "CreateSession" => Passes,
        // RenameObject (its source's key goes), PutBucketLifecycleConfiguration,
        // PutBucketPolicy, PutBucketAcl, PutPublicAccessBlock,
        // PutBucketOwnershipControls, DeleteObjectTagging, every Delete of a
        // bucket's setting, and `Unknown`
        _ => Refused,
    }
}

/// The fields of a small S3 document read as an XML reader reads it:
/// `root` (the S3 namespace its only attribute) holding at most one of each
/// of `fields`, as plain text. None for anything else (entities, comments,
/// CDATA, prefixes, another encoding).
fn plain_fields(doc: &str, root: &str, fields: &[&str]) -> Option<Vec<(String, String)>> {
    use quick_xml::events::Event;
    const NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";
    let space = |t: &str| t.chars().all(|c| matches!(c, ' ' | '\t' | '\r' | '\n'));
    let mut reader = quick_xml::Reader::from_str(doc);
    // the open element, what its text was, and the fields seen
    let mut open: Vec<String> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    let (mut first, mut rooted) = (true, false);
    loop {
        let Ok(event) = reader.read_event() else {
            return None;
        };
        match event {
            Event::Decl(_) if first => {}
            Event::Start(e) => {
                let name = e.name().0.to_string();
                let fits = match open.len() {
                    0 => !rooted && name == root,
                    1 => fields.contains(&name.as_str()) && !seen.iter().any(|(n, _)| *n == name),
                    _ => false,
                };
                let plain = e.attributes().all(|a| {
                    a.is_ok_and(|a| open.is_empty() && a.key.0 == "xmlns" && a.value == NS)
                });
                if !(fits && plain) {
                    return None;
                }
                rooted = true;
                if open.len() == 1 {
                    seen.push((name.clone(), String::new()));
                }
                open.push(name);
            }
            Event::End(_) => {
                open.pop();
            }
            Event::Text(t) if open.len() == 2 => match seen.last_mut() {
                Some((_, text)) if text.is_empty() => text.push_str(&t),
                _ => return None,
            },
            Event::Text(t) if space(&t) => {}
            Event::Eof => return (rooted && open.is_empty()).then_some(seen),
            _ => return None,
        }
        first = false;
    }
}

/// Whether a PutBucketVersioning document leaves versioning on:
/// `VersioningConfiguration` holding at most one `Status`, `Enabled`, and
/// one `MfaDelete`, `Enabled` or `Disabled` ([`plain_fields`]).
fn keeps_versions(doc: &str) -> bool {
    plain_fields(doc, "VersioningConfiguration", &["Status", "MfaDelete"]).is_some_and(|seen| {
        seen.iter().all(|(n, v)| match n.as_str() {
            "Status" => v == "Enabled",
            _ => v == "Enabled" || v == "Disabled",
        })
    })
}

/// Whether a PutObjectLegalHold document leaves the hold on: `LegalHold`
/// holding one `Status`, `ON` ([`plain_fields`]).
fn keeps_hold(doc: &str) -> bool {
    plain_fields(doc, "LegalHold", &["Status"])
        .is_some_and(|seen| seen.len() == 1 && seen[0].1 == "ON")
}

/// Whether `text` holds `word` as a whole word: no letter or digit on
/// either side (`etl-slowdown/state` holds `slowdown`, `slowdowns/x` does
/// not). How a trial's run is known to be in its own place.
pub fn has_word(text: &str, word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let part = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(word).any(|(i, _)| {
        !part(text[..i].chars().next_back()) && !part(text[i + word.len()..].chars().next())
    })
}

/// Whether `op` reads an object at its key: answered 404, nothing is there.
fn reads_object(op: &str) -> bool {
    matches!(op, "GetObject" | "HeadObject")
}

/// Whether `op` writes an object whole at its key.
pub fn writes_object(op: &str) -> bool {
    matches!(
        op,
        "PutObject" | "CompleteMultipartUpload" | "CopyObject" | "RenameObject"
    )
}

/// What a recording made itself, which no-delete lets it remove: objects
/// it created (and versions it wrote), uploads it started, buckets it
/// created, and what is under a trial's own place ([`Made::own_place`]).
///
/// An object is the recording's when its key held nothing before: the
/// store answered a create (`If-None-Match: *`) 2xx, or answered 404 for
/// the key before the write, or keeps versions (the write's answer names
/// one, so a delete only adds a marker). A write over a key not seen
/// absent proves nothing: on a bucket without versions it would otherwise
/// make an object that stood before the run the recording's to delete.
/// sonde asks the store nothing of its own to know, so a program that
/// writes a temporary key blindly and deletes it is refused the delete
/// (its trial's `{trial}` place, or `--policy allow`, lifts that).
#[derive(Debug, Default)]
pub struct Made {
    objects: parking_lot::Mutex<std::collections::HashSet<(String, String)>>,
    /// Keys the store answered 404 for: a write there makes an object.
    absent: parking_lot::Mutex<std::collections::HashSet<(String, String)>>,
    /// The word a trial's run writes under ([`Made::keep_to`]).
    kept_to: parking_lot::Mutex<Option<String>>,
    versions: parking_lot::Mutex<std::collections::HashSet<(String, String, String)>>,
    uploads: parking_lot::Mutex<std::collections::HashSet<(String, String, String)>>,
    buckets: parking_lot::Mutex<std::collections::HashSet<String>>,
    /// Prefixes of `key` or `bucket/key` that are a trial's own place.
    places: parking_lot::Mutex<Vec<String>>,
}

impl Made {
    /// What `records` made: a trial's runs may remove what its clean run
    /// made, as that run could.
    pub fn of(records: &[Record]) -> Made {
        let m = Made::default();
        let mut in_time: Vec<&Record> = records
            .iter()
            .filter(|r| r.rare().injected.is_none())
            .collect();
        in_time.sort_by_key(|r| (r.time, r.id));
        for r in in_time {
            let header = |n: &str| {
                r.response_headers()
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case(n))
                    .map(|h| h.value.as_str())
            };
            let versioned = r.query().iter().any(|(k, _)| k == "versionId");
            // a key as live no-delete knows it ([`made_key`]): text by the
            // path the record kept (`%25FF` is the text `%FF`, `%FF` no
            // text); with no path, a record's `%FF` could be either
            let key = r.key.as_deref().filter(|k| match url_path(&r.rare().url) {
                Some(path) => text_key(path),
                None => !may_be_bytes(k),
            });
            match (r.bucket.as_deref(), key) {
                (Some(b), Some(k))
                    if r.status == Some(404) && reads_object(&r.kind) && !versioned =>
                {
                    m.missing(b, k)
                }
                _ if r.is_error() => {}
                (Some(b), Some(k)) if writes_object(&r.kind) => m.object(
                    b,
                    k,
                    header("x-amz-version-id"),
                    fault::condition_of(r) == Some(fault::Condition::Create),
                ),
                (Some(b), None) if r.kind == "CreateBucket" => m.bucket(b),
                _ => {}
            }
        }
        m
    }

    /// The store answered 404 for `bucket/key`: nothing is there, and a
    /// write there makes an object of the recording's own.
    pub fn missing(&self, bucket: &str, key: &str) {
        self.absent
            .lock()
            .insert((bucket.to_string(), key.to_string()));
    }

    /// A trial's run writes only where `word` stands as a whole word (the
    /// run's name, which the program put in its keys from `SONDE_TRIAL`):
    /// what [`Made::strays`] holds each write to.
    pub fn keep_to(&self, word: Option<&str>) {
        *self.kept_to.lock() = word.filter(|w| !w.is_empty()).map(str::to_string);
    }

    /// The word a write strays from, if the run is kept to one
    /// ([`Made::keep_to`]) and the write names a place without it: its
    /// bucket and key, each object of a batch of deletes (`document`), the
    /// bucket alone for a request without a key.
    pub fn strays(
        &self,
        method: &str,
        op: &str,
        bucket: Option<&str>,
        key: Option<&str>,
        document: Option<&str>,
    ) -> Option<String> {
        if method == "GET" || method == "HEAD" {
            return None;
        }
        let word = self.kept_to.lock().clone()?;
        let b = bucket.unwrap_or("");
        let within = |key: &str| has_word(&format!("{b}/{key}"), &word);
        let stays = match (op, key) {
            (_, Some(k)) => within(k),
            ("DeleteObjects", None) => document
                .and_then(reqlog::deleted_objects_strict)
                .is_some_and(|objects| objects.iter().all(|(k, _)| within(k))),
            (_, None) => has_word(b, &word),
        };
        (!stays).then_some(word)
    }

    /// Keys under `place` (a prefix of the key, or of `bucket/key`, ending
    /// where a word ends) are the recording's own: a trial's `{trial}`
    /// place, which only that trial's run writes.
    pub fn own_place(&self, place: &str) {
        if !place.is_empty() {
            self.places.lock().push(place.to_string());
        }
    }

    /// The store answered a write of `bucket/key` 2xx (as `version`, when
    /// the bucket keeps versions; `created`: sent with `If-None-Match: *`).
    /// The version is the recording's to delete. The key is when the write
    /// made it: a create, a key the store had answered 404 for, or a
    /// bucket that keeps versions (a delete there removes none).
    pub fn object(&self, bucket: &str, key: &str, version: Option<&str>, created: bool) {
        let place = (bucket.to_string(), key.to_string());
        let version = version.filter(|v| !v.is_empty() && *v != "null");
        if created || version.is_some() || self.absent.lock().contains(&place) {
            self.objects.lock().insert(place);
        }
        if let Some(v) = version {
            self.versions
                .lock()
                .insert((bucket.to_string(), key.to_string(), v.to_string()));
        }
    }

    /// The recording started upload `id` of `bucket/key`: it may abort it.
    pub fn upload(&self, bucket: &str, key: &str, id: &str) {
        self.uploads
            .lock()
            .insert((bucket.to_string(), key.to_string(), id.to_string()));
    }

    /// The recording created `bucket`: it may delete it.
    pub fn bucket(&self, bucket: &str) {
        self.buckets.lock().insert(bucket.to_string());
    }

    /// Whether removing `bucket/key` (its `version`, if named) takes only
    /// what this recording made: an object it wrote (or one under a trial's
    /// own place), a version it wrote.
    fn own_object(&self, bucket: &str, key: &str, version: Option<&str>) -> bool {
        match version {
            Some(v) => {
                self.versions
                    .lock()
                    .contains(&(bucket.to_string(), key.to_string(), v.to_string()))
            }
            None => {
                self.objects
                    .lock()
                    .contains(&(bucket.to_string(), key.to_string()))
                    || self.in_place(bucket, key)
            }
        }
    }

    /// Whether a removal no-delete would refuse takes only what this
    /// recording made: an upload it started, an object or version it wrote,
    /// a bucket it created (and so for an object's ACL, changed in
    /// place). A batch of deletes (`document`) goes by each of
    /// its objects; one that does not read is not the recording's.
    pub fn may_remove(
        &self,
        op: &str,
        bucket: Option<&str>,
        key: Option<&str>,
        query: &[(String, String)],
        document: Option<&str>,
    ) -> bool {
        let one = |n: &str| -> Result<Option<&str>, ()> {
            let mut found = None;
            for (k, v) in query {
                if k == n {
                    if found.is_some() {
                        return Err(());
                    }
                    found = Some(v.as_str());
                }
            }
            Ok(found)
        };
        // more than one subresource is a removal whatever the name says
        // (`refuses`): what the store does with it is not the run's own write
        if op::has_multiple_subresources(query) {
            return false;
        }
        match (op, bucket, key) {
            ("AbortMultipartUpload", Some(b), Some(k)) => {
                let Ok(Some(id)) = one("uploadId") else {
                    return false;
                };
                self.uploads
                    .lock()
                    .contains(&(b.to_string(), k.to_string(), id.to_string()))
            }
            ("DeleteObject" | "PutObjectAcl", Some(b), Some(k)) => {
                let Ok(version) = one("versionId") else {
                    return false;
                };
                self.own_object(b, k, version)
            }
            ("DeleteObjects", Some(b), None) => document
                .and_then(reqlog::deleted_objects_strict)
                .is_some_and(|objects| {
                    objects
                        .iter()
                        .all(|(k, v)| self.own_object(b, k, v.as_deref()))
                }),
            ("DeleteBucket", Some(b), None) => self.buckets.lock().contains(b),
            _ => false,
        }
    }

    fn in_place(&self, bucket: &str, key: &str) -> bool {
        let full = format!("{bucket}/{key}");
        let under = |text: &str, place: &str| {
            text.strip_prefix(place)
                .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        };
        self.places
            .lock()
            .iter()
            .any(|p| under(key, p) || under(&full, p))
    }
}

/// Proxy settings.
#[derive(Clone)]
pub struct ProxyConfig {
    /// Where to listen; port 0 picks a free one.
    pub listen: SocketAddr,
    pub policy: Policy,
    /// Largest body buffered (signed `aws-chunked` bodies are decoded whole).
    pub max_buffer: usize,
    /// All the bodies buffered at once, together: a request past it waits
    /// for the ones before it, so concurrent large uploads queue rather than
    /// hold a gigabyte each.
    pub max_buffered_total: usize,
    /// Tags every record (the `job` field), e.g. a run id.
    pub tag: Option<String>,
    /// The keys the application signs with: made for each proxy, so only the
    /// program sonde gave them to can use the endpoint's credentials.
    pub client_key: String,
    pub client_secret: String,
    /// Requests may come from other machines (`--allow-remote`): any Host is
    /// taken. Otherwise only loopback names are (a web page that rebinds a
    /// name of its own to 127.0.0.1 is turned away).
    pub allow_remote: bool,
    /// The faults this proxy answers with (a trial run's scenario).
    pub faults: Option<Arc<fault::Faults>>,
    /// TLS as well as plain HTTP, on the same port (a connection that opens
    /// with a TLS handshake is answered in TLS).
    pub tls: Option<Arc<tls::Tls>>,
    /// What the recording made, which no-delete lets it remove.
    pub made: Arc<Made>,
    /// The write its program is to be ended at (a trial's).
    pub crash: Option<Arc<crash::Crash>>,
    /// Each request held this long, once its body is in: a store in memory
    /// answering as far away as one in a region.
    pub latency: Option<std::time::Duration>,
}

/// A fresh client key and secret: the key names the proxy, the secret is 32
/// random bytes in hex.
pub fn client_keys() -> (String, String) {
    let k: [u8; 8] = rand::random();
    let s: [u8; 32] = rand::random();
    (format!("SONDE{}", hex_upper(&k)), hex_lower(&s))
}

fn hex_upper(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn hex_lower(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Default for ProxyConfig {
    fn default() -> Self {
        let (key, secret) = client_keys();
        ProxyConfig {
            listen: SocketAddr::from(([127, 0, 0, 1], 0)),
            policy: Policy::Allow,
            max_buffer: 1 << 30,
            max_buffered_total: 2 << 30,
            tag: None,
            client_key: key,
            client_secret: secret,
            allow_remote: false,
            faults: None,
            tls: None,
            made: Arc::default(),
            crash: None,
            latency: None,
        }
    }
}

struct Shared {
    client: S3Client,
    log: RequestLog,
    cfg: ProxyConfig,
    /// The buffering budget, in MiB (`max_buffered_total`).
    buffered: Arc<tokio::sync::Semaphore>,
    /// The region each bucket the store said is elsewhere is in
    /// (`x-amz-bucket-region`): its requests are signed for it, as an SDK's.
    regions: parking_lot::Mutex<std::collections::HashMap<String, String>>,
    /// The objects read last, for the keys they name.
    answers: named::Answers,
    /// The objects the run's listings have named.
    told: parking_lot::Mutex<reqlog::Told>,
}

const MIB: usize = 1 << 20;

/// The most a control document sent with its length is read whole for:
/// a batch of 1,000 deletes of keys near S3's 1,024 bytes, escaped, is
/// over 1 MiB (refused under no-delete, its keys unread, in 34.4.1).
const CONTROL_MAX: usize = 4 << 20;

/// What a body about to be buffered takes from the budget: its declared
/// size (at most `max_buffer`), or `max_buffer` when it declares none.
/// The key a RenameObject's `x-amz-rename-source` names in `bucket`
/// (`/bucket/key`, or the key alone: a rename stays in its bucket).
fn rename_source(value: &str, bucket: Option<&str>) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let src = percent_encoding::percent_decode_str(value)
        .decode_utf8_lossy()
        .into_owned();
    let src = src.strip_prefix('/').unwrap_or(&src);
    let key = match (src.split_once('/'), bucket) {
        (Some((b, k)), Some(bucket)) if b == bucket => k,
        _ => src,
    };
    Some(key.to_string())
}

/// The most of a body read whole that is read, and taken from the
/// buffering budget: its length on the wire when one is said; else the
/// payload it said it has, with room for its aws-chunked framing (a few
/// dozen bytes a chunk of 8 KiB or more); else the most one body may take.
/// What a body says of itself sizes no read past it: one that says 1 byte
/// and sends 1 GiB is cut where its share ends.
fn reserve(cfg: &ProxyConfig, length: Option<u64>, declared: Option<u64>) -> usize {
    let at_most = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    match (length, declared) {
        (Some(n), _) => at_most(n),
        (None, Some(d)) => at_most(d)
            .saturating_add(at_most(d) / 16)
            .saturating_add(64 << 10),
        (None, None) => cfg.max_buffer,
    }
    .min(cfg.max_buffer)
}

fn buffer_share(cfg: &ProxyConfig, declared: Option<u64>) -> u32 {
    let bytes = declared.map_or(cfg.max_buffer, |n| (n as usize).min(cfg.max_buffer));
    let total = (cfg.max_buffered_total / MIB).max(1);
    bytes.div_ceil(MIB).clamp(1, total) as u32
}

/// A running proxy. Dropping it stops accepting connections.
pub struct Proxy {
    addr: SocketAddr,
    region: String,
    keys: (String, String),
    tls: Option<Arc<tls::Tls>>,
    task: tokio::task::JoinHandle<()>,
    /// Tells every connection to finish the request it is on and close.
    stop: tokio::sync::watch::Sender<bool>,
    /// Closed once the last connection has gone.
    open: tokio::sync::mpsc::Receiver<()>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Proxy {
    /// Listens and forwards to `client`'s endpoint, recording into `log`.
    pub async fn start(
        client: S3Client,
        log: RequestLog,
        cfg: ProxyConfig,
    ) -> std::io::Result<Proxy> {
        raise_open_files();
        let listener = TcpListener::bind(cfg.listen).await?;
        let addr = listener.local_addr()?;
        let region = client.config().region.clone();
        let keys = (cfg.client_key.clone(), cfg.client_secret.clone());
        let tls = cfg.tls.clone();
        let acceptor = tls
            .as_ref()
            .map(|t| tokio_rustls::TlsAcceptor::from(t.config.clone()));
        let buffered = Arc::new(tokio::sync::Semaphore::new(
            (cfg.max_buffered_total / MIB).max(1),
        ));
        let shared = Arc::new(Shared {
            client,
            log,
            cfg,
            buffered,
            regions: Default::default(),
            answers: Default::default(),
            told: Default::default(),
        });
        let (stop, stopping) = tokio::sync::watch::channel(false);
        let (alive, open) = tokio::sync::mpsc::channel::<()>(1);
        let task = tokio::spawn(async move {
            loop {
                let stream = match listener.accept().await {
                    Ok((stream, _)) => {
                        // an answer's last piece goes at once: Nagle's wait for
                        // the program's delayed ACK is ~40 ms a request
                        let _ = stream.set_nodelay(true);
                        stream
                    }
                    // out of file descriptors, most likely: wait for some
                    // to close rather than spin
                    Err(_) => {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let shared = shared.clone();
                let stopping = stopping.clone();
                let alive = alive.clone();
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    // a TLS connection opens with a handshake record (22),
                    // and, from another machine (`--allow-remote`), is
                    // through it in a while: a peer that opens one and says
                    // nothing holds no descriptor for good. This machine's
                    // own programs wait as long as they like.
                    let within = handshake_within(&shared.cfg);
                    let mut first = [0u8; 1];
                    let handshake = acceptor.is_some()
                        && matches!(
                            tokio::time::timeout(within, stream.peek(&mut first)).await,
                            Ok(Ok(1)) if first[0] == 0x16
                        );
                    match acceptor.filter(|_| handshake) {
                        Some(a) => {
                            if let Ok(Ok(tls)) =
                                tokio::time::timeout(within, a.accept(stream)).await
                            {
                                serve(shared, tls, stopping).await;
                            }
                        }
                        None => serve(shared, stream, stopping).await,
                    }
                    drop(alive);
                });
            }
        });
        Ok(Proxy {
            addr,
            region,
            keys,
            tls,
            task,
            stop,
            open,
        })
    }

    /// Stops accepting, and waits (`grace` at most) for the requests in
    /// flight to be answered and recorded: what reads the log afterwards
    /// reads all of it. Whether every connection had gone by then.
    pub async fn shutdown(&mut self, grace: std::time::Duration) -> bool {
        self.task.abort();
        // the accepting task holds a sender of its own: gone with it
        let _ = (&mut self.task).await;
        let _ = self.stop.send(true);
        tokio::time::timeout(grace, self.open.recv()).await.is_ok()
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The key and secret the application signs with.
    pub fn client_keys(&self) -> (&str, &str) {
        (&self.keys.0, &self.keys.1)
    }

    /// The endpoint's URL: https when it serves TLS.
    pub fn url(&self) -> String {
        match self.tls {
            Some(_) => format!("https://{}", self.addr),
            None => self.plain_url(),
        }
    }

    /// The endpoint in plain HTTP, which it always serves (the JVM engines
    /// take it: they trust no bundle a variable names).
    pub fn plain_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Environment for an application to use the proxy: variables to set and
    /// variables to remove (they would point the SDK elsewhere).
    pub fn env(&self) -> (Vec<(String, String)>, Vec<String>) {
        let url = self.url();
        let region = if self.region.is_empty() || self.region == "auto" {
            "us-east-1".to_string()
        } else {
            self.region.clone()
        };
        let set = [
            ("AWS_ENDPOINT_URL", url.as_str()),
            ("AWS_ENDPOINT_URL_S3", url.as_str()),
            // s5cmd reads this one, not AWS_ENDPOINT_URL
            ("S3_ENDPOINT_URL", url.as_str()),
            ("AWS_ACCESS_KEY_ID", self.keys.0.as_str()),
            ("AWS_SECRET_ACCESS_KEY", self.keys.1.as_str()),
            ("AWS_REGION", region.as_str()),
            ("AWS_DEFAULT_REGION", region.as_str()),
            // object_store and others refuse plain HTTP without these
            ("AWS_ALLOW_HTTP", "true"),
            ("AWS_S3_FORCE_PATH_STYLE", "true"),
            ("AWS_VIRTUAL_HOSTED_STYLE_REQUEST", "false"),
            ("AWS_EC2_METADATA_DISABLED", "true"),
            // a proxy in the environment (`HTTP_PROXY`) is not asked for
            // sonde's own address: it would answer for itself, and nothing
            // be recorded
            ("NO_PROXY", no_proxy("NO_PROXY").as_str()),
            ("no_proxy", no_proxy("no_proxy").as_str()),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Vec<_>>();
        let mut set = set;
        // rclone reads its own variables, not AWS_ENDPOINT_URL
        set.extend(clients::rclone_env(
            &url,
            &region,
            &self.keys.0,
            &self.keys.1,
        ));
        if let Some(t) = &self.tls {
            set.extend(t.env());
        }
        let unset = [
            "AWS_SESSION_TOKEN",
            "AWS_SECURITY_TOKEN",
            "AWS_PROFILE",
            "AWS_DEFAULT_PROFILE",
            "AWS_ROLE_ARN",
            "AWS_WEB_IDENTITY_TOKEN_FILE",
            "AWS_CONTAINER_CREDENTIALS_FULL_URI",
            "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
            "AWS_CONTAINER_AUTHORIZATION_TOKEN",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        (set, unset)
    }
}

/// The region a store's answer says a bucket is in, when it is not the one
/// the request was signed for: AWS's redirect (301, 307) or refusal of the
/// signature's region (400), each with `x-amz-bucket-region`.
fn bucket_region(status: u16, headers: &http::HeaderMap, signed: &str) -> Option<String> {
    if !matches!(status, 301 | 307 | 400) {
        return None;
    }
    let region = headers.get("x-amz-bucket-region")?.to_str().ok()?.trim();
    // a region's name, nothing else: it reaches a URL and a copied command
    let named = (1..=40).contains(&region.len())
        && region
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    (named && region != signed).then(|| region.to_string())
}

/// The endpoint for `region` when the store is AWS's (`s3.amazonaws.com`,
/// `s3.<region>.amazonaws.com`, its dual-stack name): the same host in that
/// region. Any other store's endpoint is its own, whatever the region.
fn in_region(endpoint: &reqwest::Url, configured: &str, region: &str) -> reqwest::Url {
    if region == configured {
        return endpoint.clone();
    }
    let Some(host) = endpoint.host_str() else {
        return endpoint.clone();
    };
    let moved = if host == "s3.amazonaws.com" || host == "s3-external-1.amazonaws.com" {
        Some(format!("s3.{region}.amazonaws.com"))
    } else {
        [
            ("s3.", ".amazonaws.com"),
            ("s3.dualstack.", ".amazonaws.com"),
            ("s3.", ".amazonaws.com.cn"),
        ]
        .iter()
        .find_map(|(pre, post)| {
            let mid = host.strip_prefix(pre)?.strip_suffix(post)?;
            (mid == configured || !mid.contains('.')).then(|| format!("{pre}{region}{post}"))
        })
    };
    let mut url = endpoint.clone();
    if let Some(h) = moved {
        let _ = url.set_host(Some(&h));
    }
    url
}

/// Raises the soft limit on open files to the hard one: each connection is
/// one, and a busy program opens many (macOS's soft limit is 256).
pub fn raise_open_files() {
    #[cfg(unix)]
    {
        use rustix::process::{Resource, getrlimit, setrlimit};
        let mut lim = getrlimit(Resource::Nofile);
        let Some(current) = lim.current else { return };
        // (macOS refuses more than its kern.maxfilesperproc: 10240 it takes)
        for to in [
            lim.maximum,
            lim.maximum.map(|m| m.min(10240)).or(Some(10240)),
        ] {
            if to.is_some_and(|t| t > current) {
                lim.current = to;
                if setrlimit(Resource::Nofile, lim).is_ok() {
                    return;
                }
            }
        }
    }
}

/// How long a connection from another machine (`--allow-remote`) may take
/// to say it is TLS and get through its handshake.
const HANDSHAKE: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a connection may take to get through its handshake: from this
/// machine alone, as long as it likes (as before 34.5.0).
fn handshake_within(cfg: &ProxyConfig) -> std::time::Duration {
    if cfg.allow_remote {
        HANDSHAKE
    } else {
        std::time::Duration::MAX
    }
}

/// How long a request's head may take to come, from another machine.
const HEADER_READ: std::time::Duration = std::time::Duration::from_secs(30);

/// The last answer of a connection, until all of it was handed to the
/// system to send (47.0): a program that hangs with an answer sonde has
/// recorded is told apart from one whose answer never left.
struct Sending {
    /// Its record, and when it was done with.
    waits: parking_lot::Mutex<Option<(reqlog::Unheard, Instant)>>,
    log: RequestLog,
    /// Its request asked for a `100 Continue` and has no body, so hyper
    /// sends none: [`Told`] does, before the answer. A boto3 of 2024 that
    /// gets a 200 with none before it reads the connection's next answer
    /// wrong, and waits its whole 60 s for a body that is not coming.
    continues: std::sync::atomic::AtomicBool,
}

impl Sending {
    const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";
    /// The largest answer watched: a larger one waits on a program that
    /// reads it as it goes, which is no fault.
    const SMALL: u64 = 16 << 10;
    /// How long an answer may wait before it is said.
    const LONG: std::time::Duration = std::time::Duration::from_secs(1);

    /// All that was to be sent was: late or not, the answer went.
    fn sent(&self) {
        *self.waits.lock() = None;
    }

    /// The connection is closed: what still waited never went.
    fn closed(&self) {
        let waited = self.waits.lock().take();
        if let Some((mut what, since)) = waited
            && since.elapsed() >= Self::LONG
        {
            what.ms = since.elapsed().as_secs_f64() * 1000.0;
            self.log.unheard(what);
        }
    }
}

/// A connection that tells [`Sending`] when what was written to it went.
struct Told<I> {
    io: I,
    sending: Arc<Sending>,
    /// All that was written was sent: what comes next begins an answer.
    flushed: bool,
    /// What is left to write of [`Sending::CONTINUE`].
    first: &'static [u8],
}

impl<I: tokio::io::AsyncWrite + Unpin> Told<I> {
    /// Writes the `100 Continue` an answer owes, whole, before it.
    fn poll_continue(&mut self, cx: &mut std::task::Context<'_>) -> Poll<()> {
        use std::sync::atomic::Ordering::Relaxed;
        // (never in the middle of an answer)
        if self.sending.continues.swap(false, Relaxed) && self.flushed {
            self.first = Sending::CONTINUE;
        }
        self.flushed = false;
        while !self.first.is_empty() {
            let n = std::task::ready!(std::pin::Pin::new(&mut self.io).poll_write(cx, self.first))?;
            if n == 0 {
                return std::task::Poll::Ready(Err(std::io::ErrorKind::WriteZero.into()));
            }
            self.first = &self.first[n..];
        }
        std::task::Poll::Ready(Ok(()))
    }
}

impl<I> Drop for Told<I> {
    fn drop(&mut self) {
        self.sending.closed();
    }
}

type Poll<T> = std::task::Poll<std::io::Result<T>>;

impl<I: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Told<I> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<()> {
        std::pin::Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl<I: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Told<I> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> Poll<usize> {
        std::task::ready!(self.poll_continue(cx))?;
        std::pin::Pin::new(&mut self.io).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> Poll<usize> {
        std::task::ready!(self.poll_continue(cx))?;
        std::pin::Pin::new(&mut self.io).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }

    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<()> {
        // (hyper flushes once its own buffer is written: all of the answer)
        let flushed = std::pin::Pin::new(&mut self.io).poll_flush(cx);
        if let std::task::Poll::Ready(Ok(())) = flushed {
            self.flushed = true;
            self.sending.sent();
        }
        flushed
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<()> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

/// Serves one connection until it closes, or until the proxy stops: then
/// the request it is on is answered and recorded first.
async fn serve<I>(shared: Arc<Shared>, io: I, mut stopping: tokio::sync::watch::Receiver<bool>)
where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let remote = shared.cfg.allow_remote;
    let sending = Arc::new(Sending {
        waits: parking_lot::Mutex::new(None),
        log: shared.log.clone(),
        continues: Default::default(),
    });
    let io = Told {
        io,
        sending: sending.clone(),
        flushed: true,
        first: &[],
    };
    // the requests this connection has carried: its first is marked
    // ([`reqlog::CONN_HEADER`]), so a program that opens one a request is seen
    let carried = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let svc = service_fn(move |req| {
        let first = carried.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0;
        handle(shared.clone(), req, first, sending.clone())
    });
    let mut builder = hyper::server::conn::http1::Builder::new();
    // taking other machines' requests (`--allow-remote`), a request's head
    // comes in a while or its connection is closed: a peer that opens many
    // and sends nothing does not take every descriptor. (A connection idle
    // that long between requests is closed too, the program's own: SDKs
    // open another. Without the flag, every connection waits.)
    if remote {
        builder
            .timer(hyper_util::rt::TokioTimer::new())
            .header_read_timeout(HEADER_READ);
    }
    let conn = builder.serve_connection(TokioIo::new(io), svc);
    tokio::pin!(conn);
    tokio::select! {
        _ = conn.as_mut() => {}
        // (a proxy dropped without a shutdown leaves them be)
        Ok(()) = stopping.changed() => {
            conn.as_mut().graceful_shutdown();
            let _ = conn.await;
        }
    }
}

/// Whether a request may use the proxy: a loopback Host (unless remote
/// requests are allowed), and a SigV4 signature, in its Authorization header
/// or its query (a presigned URL), made with this proxy's client secret.
/// The body's hash is the client's to declare: the signature proves the key.
pub fn admit(cfg: &ProxyConfig, parts: &http::request::Parts, host: &str) -> Result<(), String> {
    if !cfg.allow_remote {
        let name = host
            .rsplit_once(':')
            .filter(|(h, p)| !h.ends_with(']') || p.chars().all(|c| c.is_ascii_digit()))
            .map_or(host, |(h, p)| {
                if p.chars().all(|c| c.is_ascii_digit()) {
                    h
                } else {
                    host
                }
            })
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        // a fully qualified name may end with a dot
        let name = name.strip_suffix('.').unwrap_or(&name);
        let loopback = name == "localhost"
            || name.ends_with(".localhost")
            || name
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        if !loopback {
            return Err(format!(
                "Host {host:?} is not this machine's (start with --allow-remote to take other hosts)"
            ));
        }
    }
    // a value is signed and forwarded as its bytes: UTF-8 text (`café` in
    // x-amz-meta-*) is; other bytes could not be forwarded as sent
    if let Some((name, _)) = parts
        .headers
        .iter()
        .find(|(_, v)| std::str::from_utf8(v.as_bytes()).is_err())
    {
        return Err(format!(
            "its header {name} is not UTF-8 text, so sonde cannot forward it as sent"
        ));
    }
    let query = parse_query(parts.uri.query());
    let q = |k: &str| query.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let header = |k: &str| parts.headers.get(k).map_or("", text);
    // the legacy form some SDKs still presign with (boto3's default for S3)
    if q("AWSAccessKeyId").is_some() || header("authorization").starts_with("AWS ") {
        return admit_v2(cfg, parts, host, &query);
    }
    let (credential, signed, signature, amz_date, payload, presigned) = if let Some(sig) =
        q("X-Amz-Signature")
    {
        (
            q("X-Amz-Credential").unwrap_or("").to_string(),
            q("X-Amz-SignedHeaders").unwrap_or("").to_string(),
            sig.to_string(),
            q("X-Amz-Date").unwrap_or("").to_string(),
            sigv4::UNSIGNED_PAYLOAD.to_string(),
            true,
        )
    } else {
        let auth = header("authorization");
        if auth.is_empty() {
            return Err("it is not signed: give the program the keys sonde set (AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY)".into());
        }
        if !auth.starts_with("AWS4-HMAC-SHA256") {
            return Err("it is not signed with SigV4".into());
        }
        let field = |name: &str| {
            auth.split([',', ' '])
                .find_map(|p| p.trim().strip_prefix(name))
                .unwrap_or("")
                .to_string()
        };
        let payload = match header("x-amz-content-sha256") {
            "" => sigv4::UNSIGNED_PAYLOAD.to_string(),
            v => v.to_string(),
        };
        (
            field("Credential="),
            field("SignedHeaders="),
            field("Signature="),
            header("x-amz-date").to_string(),
            payload,
            false,
        )
    };
    let mut scope = credential.split('/');
    let key = scope.next().unwrap_or("");
    if key != cfg.client_key {
        // (the id masked, as everywhere sonde says one: it may be a real key's)
        return Err(format!(
            "it is signed with the key {:?}, not the one sonde gave the program",
            reqlog::redact::mask_key_id(key)
        ));
    }
    let _day = scope.next();
    let region = scope.next().unwrap_or("").to_string();
    let service = scope.next().unwrap_or("s3").to_string();
    let time = chrono::NaiveDateTime::parse_from_str(&amz_date, "%Y%m%dT%H%M%SZ")
        .map(|t| t.and_utc())
        .map_err(|_| "its signature has no date".to_string())?;
    let now = chrono::Utc::now();
    if presigned {
        // a presigned URL lasts what it says (at most a week, as S3 has it)
        let expires: i64 = q("X-Amz-Expires").and_then(|v| v.parse().ok()).unwrap_or(0);
        if !(1..=604_800).contains(&expires) {
            return Err("its X-Amz-Expires is missing or out of range".into());
        }
        if now > time + chrono::Duration::seconds(expires) || time > now + SKEW {
            return Err("its presigned URL has expired".into());
        }
    } else if (now - time).abs() > SKEW {
        return Err(
            "its signature's time is more than 15 minutes from this machine's clock".into(),
        );
    }
    let headers: Vec<(String, String)> = signed
        .split(';')
        .filter(|h| !h.is_empty())
        .map(|h| {
            let v = parts
                .headers
                .get_all(h)
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join(",");
            (h.to_string(), v)
        })
        .collect();
    let mut unsigned_query = query.clone();
    if presigned {
        unsigned_query.retain(|(k, _)| k != "X-Amz-Signature");
    }
    let creds = s3raw::Credentials::new(&cfg.client_key, &cfg.client_secret, None);
    let canonical_uri = if parts.uri.path().is_empty() {
        "/"
    } else {
        parts.uri.path()
    };
    let expected = sigv4::sign(
        &sigv4::SignInput {
            method: parts.method.as_str(),
            canonical_uri,
            query: &unsigned_query,
            headers: &headers,
            payload_hash: &payload,
            region: &region,
            service: &service,
            time,
        },
        &creds,
    );
    if constant_eq(expected.signature.as_bytes(), signature.as_bytes()) {
        Ok(())
    } else {
        Err("its signature does not match the secret sonde gave the program".into())
    }
}

/// Whether a request is S3 Express One Zone's, which sonde does not record:
/// a directory bucket (`name--azid--x-s3`), its CreateSession, or a request
/// signed with a session's credentials (`x-amz-s3session-token`). The
/// session's credentials are the store's, made for the keys that asked, and
/// a zonal endpoint takes nothing else; sonde would have to hold a session
/// of its own for each bucket and sign with it.
pub fn express(bucket: Option<&str>, operation: &str, headers: &http::HeaderMap) -> Option<String> {
    let directory = bucket.is_some_and(is_directory_bucket);
    if !directory && operation != "CreateSession" && !headers.contains_key("x-amz-s3session-token")
    {
        return None;
    }
    Some(format!(
        "{} is S3 Express One Zone (a directory bucket), which sonde does not record yet: its CreateSession credentials cannot be re-signed. Record against a general purpose bucket",
        bucket.unwrap_or("the bucket")
    ))
}

/// A directory bucket's name: `<name>--<zone id>--x-s3`.
pub fn is_directory_bucket(bucket: &str) -> bool {
    bucket
        .strip_suffix("--x-s3")
        .and_then(|rest| rest.rsplit_once("--"))
        .is_some_and(|(name, zone)| !name.is_empty() && !zone.is_empty())
}

/// How far a signature's time may be from the clock, as S3 allows.
const SKEW: chrono::Duration = chrono::Duration::minutes(15);

/// Subresources a SigV2 signature covers, as S3 lists them.
const V2_SUBRESOURCES: &[&str] = &[
    "accelerate",
    "acl",
    "analytics",
    "cors",
    "defaultObjectAcl",
    "delete",
    "inventory",
    "lifecycle",
    "location",
    "logging",
    "metrics",
    "notification",
    "object-lock",
    "partNumber",
    "policy",
    "replication",
    "requestPayment",
    "response-cache-control",
    "response-content-disposition",
    "response-content-encoding",
    "response-content-language",
    "response-content-type",
    "response-expires",
    "restore",
    "select",
    "select-type",
    "storageClass",
    "tagging",
    "torrent",
    "uploadId",
    "uploads",
    "versionId",
    "versioning",
    "versions",
    "website",
];

/// A SigV2 request (`Authorization: AWS key:signature`, or a presigned URL
/// with `AWSAccessKeyId`, `Signature` and `Expires`) signed with this
/// recording's keys.
fn admit_v2(
    cfg: &ProxyConfig,
    parts: &http::request::Parts,
    host: &str,
    query: &[(String, String)],
) -> Result<(), String> {
    use base64::Engine;
    use hmac::{Hmac, KeyInit, Mac};
    let q = |k: &str| query.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let header = |k: &str| parts.headers.get(k).map_or("", text).trim().to_string();
    let (key, signature, date) = match q("AWSAccessKeyId") {
        Some(k) => (
            k.to_string(),
            q("Signature").unwrap_or("").to_string(),
            q("Expires").unwrap_or("").to_string(),
        ),
        None => {
            let auth = header("authorization");
            let (k, s) = auth
                .strip_prefix("AWS ")
                .and_then(|x| x.split_once(':'))
                .ok_or("its SigV2 signature is malformed")?;
            // x-amz-date stands in for Date and is signed among the amz headers
            let date = if parts.headers.contains_key("x-amz-date") {
                String::new()
            } else {
                header("date")
            };
            (k.to_string(), s.to_string(), date)
        }
    };
    if key != cfg.client_key {
        // (the id masked, as everywhere sonde says one: it may be a real key's)
        return Err(format!(
            "it is signed with the key {:?}, not the one sonde gave the program",
            reqlog::redact::mask_key_id(&key)
        ));
    }
    // SigV2 signs only V2_SUBRESOURCES; newer S3 subresources would be
    // unsigned on entry yet re-signed under SigV4 on the way to the store
    const UNSIGNED_V2_SUBRESOURCES: &[&str] = &[
        "renameObject",
        "legal-hold",
        "retention",
        "attributes",
        "publicAccessBlock",
        "ownershipControls",
        "encryption",
        "intelligent-tiering",
        "x-id",
    ];
    if let Some((bad, _)) = query
        .iter()
        .find(|(k, _)| UNSIGNED_V2_SUBRESOURCES.contains(&k.as_str()))
    {
        return Err(format!(
            "its SigV2 signature does not cover the {bad:?} subresource"
        ));
    }
    let now = chrono::Utc::now();
    match q("Expires") {
        Some(e) if q("AWSAccessKeyId").is_some() => {
            let at: i64 = e.parse().map_err(|_| "its Expires is not a time")?;
            if now.timestamp() > at {
                return Err("its presigned URL has expired".into());
            }
            // as SigV4's: a week at most, so a URL handed out does not last forever
            if at - now.timestamp() > 604_800 {
                return Err("its presigned URL lasts more than a week".into());
            }
        }
        _ => {
            let date = header("x-amz-date");
            let date = if date.is_empty() {
                header("date")
            } else {
                date
            };
            let t = chrono::DateTime::parse_from_rfc2822(&date)
                .map(|t| t.with_timezone(&chrono::Utc))
                .or_else(|_| {
                    chrono::NaiveDateTime::parse_from_str(&date, "%Y%m%dT%H%M%SZ")
                        .map(|t| t.and_utc())
                })
                .map_err(|_| "its signature has no date")?;
            if (now - t).abs() > SKEW {
                return Err(
                    "its signature's time is more than 15 minutes from this machine's clock".into(),
                );
            }
        }
    }
    let mut amz: Vec<(String, String)> = parts
        .headers
        .iter()
        .filter(|(n, _)| n.as_str().starts_with("x-amz-"))
        .map(|(n, v)| (n.as_str().to_string(), text(v).trim().to_string()))
        .collect();
    amz.sort();
    let mut merged: Vec<(String, String)> = Vec::new();
    for (n, v) in amz {
        match merged.last_mut() {
            Some((ln, lv)) if *ln == n => {
                lv.push(',');
                lv.push_str(&v);
            }
            _ => merged.push((n, v)),
        }
    }
    // a virtual-hosted request names its bucket in the Host
    let mut resource = match host_bucket(host) {
        Some(bucket) => format!("/{bucket}{}", parts.uri.path()),
        None => parts.uri.path().to_string(),
    };
    let mut subs: Vec<&(String, String)> = query
        .iter()
        .filter(|(k, _)| V2_SUBRESOURCES.contains(&k.as_str()))
        .collect();
    subs.sort_by(|a, b| a.0.cmp(&b.0));
    for (i, (k, v)) in subs.iter().enumerate() {
        resource.push(if i == 0 { '?' } else { '&' });
        resource.push_str(k);
        if !v.is_empty() {
            resource.push('=');
            resource.push_str(v);
        }
    }
    let mut to_sign = format!(
        "{}\n{}\n{}\n{}\n",
        parts.method.as_str(),
        header("content-md5"),
        header("content-type"),
        date
    );
    for (n, v) in &merged {
        to_sign.push_str(&format!("{n}:{v}\n"));
    }
    to_sign.push_str(&resource);
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(cfg.client_secret.as_bytes())
        .map_err(|e| e.to_string())?;
    mac.update(to_sign.as_bytes());
    let expected = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    if constant_eq(expected.as_bytes(), signature.as_bytes()) {
        Ok(())
    } else {
        Err("its signature does not match the secret sonde gave the program".into())
    }
}

/// A header's value as text: [`admit`] has refused one that is not UTF-8.
fn text(v: &http::HeaderValue) -> &str {
    std::str::from_utf8(v.as_bytes()).unwrap_or("")
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Headers not forwarded: hop-by-hop ones, and the client's signature.
const DROP_REQUEST: &[&str] = &[
    // where in the program a request came from: sonde's to read, not the store's
    callers::CALLER_HEADER,
    callers::PATH_HEADER,
    callers::PID_HEADER,
    // sonde's own name for a control body: one a program sends is not it
    fault::BODY_HASH_HEADER,
    // nor how a body was framed
    reqlog::CHUNK_HEADER,
    reqlog::SENT_HEADER,
    "host",
    "authorization",
    "x-amz-date",
    "x-amz-security-token",
    "x-amz-content-sha256",
    "content-length",
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "expect",
    // replaced by `identity` ([`IDENTITY`]): sonde reads the answer's body
    "accept-encoding",
];

/// What the store is asked to encode its answer in: nothing. A gzip or br
/// answer would hide its listing's keys, its `<Error>` and its body's
/// error from sonde (it decodes none); the program gets the same answer,
/// uncompressed. Sonde signs what it sends, so the header is its own. A
/// GetObject keeps the program's (an object's bytes are not read, and a
/// store may decode one stored gzipped for a client that did not ask).
const IDENTITY: (&str, &str) = ("accept-encoding", "identity");

const DROP_RESPONSE: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Query parameters of a presigned URL's own signature (SigV4 and SigV2).
pub const PRESIGN_PARAMS: &[&str] = &[
    "X-Amz-Algorithm",
    "X-Amz-Credential",
    "X-Amz-Date",
    "X-Amz-Expires",
    "X-Amz-SignedHeaders",
    "X-Amz-Signature",
    "X-Amz-Security-Token",
    "AWSAccessKeyId",
    "Signature",
    "Expires",
];

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

/// A key as the path names it: each `%XX` its byte, and nothing else
/// changed (`+` is a plus, `%2F` a slash of the key). Bytes that are not
/// UTF-8 text stay as written (`%FF`): no other key is named in their place.
fn decode_key(s: &str) -> String {
    let bytes: Vec<u8> = percent_encoding::percent_decode_str(s).collect();
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        for b in chunk.invalid() {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Whether a key as the path writes it decodes to UTF-8 text: one that
/// does not has a record ([`decode_key`]'s `%FF`) that a key of text
/// (`%25FF`) has too.
fn text_key(raw: &str) -> bool {
    std::str::from_utf8(&percent_encoding::percent_decode_str(raw).collect::<Vec<u8>>()).is_ok()
}

/// The path of a record's URL as it was sent (`/b/%25FF`), without its
/// query: its bucket and base are ASCII, so it is text where its key is.
fn url_path(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    // (a URL with no path has none, whatever its query holds)
    let rest = rest.split(['?', '#']).next()?;
    Some(&rest[rest.find('/')?..])
}

/// Whether a key as a record has it could be one that is not text: it
/// holds a `%XX` of a byte past ASCII, as [`decode_key`] writes one.
fn may_be_bytes(key: &str) -> bool {
    key.as_bytes().windows(3).any(|w| {
        w[0] == b'%'
            && matches!(w[1], b'8'..=b'9' | b'A'..=b'F')
            && matches!(w[2], b'0'..=b'9' | b'A'..=b'F')
    })
}

/// Bucket and key from the Host header and the path. `<bucket>.localhost`
/// hosts are virtual-hosted style; anything else is path style.
pub fn parse_target(host: &str, path: &str) -> (Option<String>, Option<String>) {
    let (bucket, key) = split_target(host, path);
    (
        bucket.map(|b| match b {
            Ok(host) => host,
            Err(segment) => decode(segment),
        }),
        key.map(decode_key),
    )
}

/// The key of a request as its path has it, undecoded: what is sent on to
/// the store, byte for byte ([`s3raw::S3Client::address_raw`]).
pub fn raw_key<'a>(host: &str, path: &'a str) -> Option<&'a str> {
    split_target(host, path).1
}

/// Where a path names the bucket and the key: the bucket the Host names
/// (`Ok`) or the path's first segment as written (`Err`), and the rest as
/// written.
#[allow(clippy::type_complexity)]
fn split_target<'a>(
    host: &str,
    path: &'a str,
) -> (Option<Result<String, &'a str>>, Option<&'a str>) {
    let rest = path.strip_prefix('/').unwrap_or(path);
    let non_empty = |s: &'a str| (!s.is_empty()).then_some(s);
    if let Some(bucket) = host_bucket(host) {
        return (Some(Ok(bucket)), non_empty(rest));
    }
    match rest.split_once('/') {
        Some((b, k)) => (non_empty(b).map(Err), non_empty(k)),
        None => (non_empty(rest).map(Err), None),
    }
}

/// Whether a path-style path starts with an empty segment (`//bucket/key`):
/// it names no bucket here, but the store may fold the slashes and find one.
pub fn empty_first_segment(host: &str, path: &str) -> bool {
    host_bucket(host).is_none() && path.starts_with("//")
}

/// The bucket a virtual-hosted Host names (`<bucket>.localhost`), read as
/// [`admit`] reads a host: in any case, with or without a port or the
/// final dot of a fully qualified name.
fn host_bucket(host: &str) -> Option<String> {
    let name = host
        .rsplit_once(':')
        .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
        .map_or(host, |(h, _)| h)
        .to_ascii_lowercase();
    let name = name.strip_suffix('.').unwrap_or(&name);
    name.strip_suffix(".localhost")
        .filter(|b| !b.is_empty())
        .map(str::to_string)
}

/// Whether a request's bucket is `.` or `..`: no bucket is, and a store
/// would fold it (`/../demo` read as a listing of `demo`). A key's own `.`
/// and `..` segments are forwarded as sent ([`asis`]).
pub fn dot_bucket(bucket: Option<&str>) -> bool {
    bucket.is_some_and(|b| b == "." || b == "..")
}

/// Query pairs, decoded (`+` stays a plus: S3 clients encode spaces as %20).
pub fn parse_query(raw: Option<&str>) -> Vec<(String, String)> {
    raw.unwrap_or("")
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (decode(k), decode(v)),
            None => (decode(p), String::new()),
        })
        .collect()
}

/// What the `proxy_admit` fuzz target (fuzz/) and its seeds' test feed a
/// request's checks with: a first byte (remote requests taken when odd),
/// then lines: the Host, the method, the path with its query, and headers
/// (`name: value`). Every check a request meets before it is signed again
/// ([`admit`], [`parse_target`], [`parse_query`], a rename's source): never
/// a panic, whatever the bytes. Not for anything else.
#[doc(hidden)]
pub fn check_request_bytes(data: &[u8]) {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    let input = String::from_utf8_lossy(rest);
    let mut lines = input.split('\n');
    let host = lines.next().unwrap_or("");
    let method = lines.next().unwrap_or("GET");
    let target = lines.next().unwrap_or("/");
    let mut req = http::Request::builder()
        .method(http::Method::from_bytes(method.as_bytes()).unwrap_or(http::Method::GET))
        .uri(http::Uri::try_from(target).unwrap_or_else(|_| http::Uri::from_static("/")));
    for line in lines.take(32) {
        if let Some((n, v)) = line.split_once(':')
            && let (Ok(n), Ok(v)) = (
                http::HeaderName::from_bytes(n.trim().as_bytes()),
                http::HeaderValue::from_bytes(v.trim().as_bytes()),
            )
        {
            req = req.header(n, v);
        }
    }
    let Ok(req) = req.body(()) else {
        return;
    };
    let (parts, ()) = req.into_parts();
    let cfg = ProxyConfig {
        allow_remote: first % 2 == 1,
        client_key: "SONDE0123456789ABCDEF".into(),
        client_secret: "0".repeat(64),
        ..Default::default()
    };
    let _ = admit(&cfg, &parts, host);
    let (bucket, _) = parse_target(host, parts.uri.path());
    let _ = parse_query(parts.uri.query());
    if let Some(v) = parts.headers.get("x-amz-rename-source") {
        let _ = rename_source(text(v), bucket.as_deref());
    }
}

/// Text for an XML element: `&`, `<`, `>` escaped.
fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What a recorded program is told, and its run keeps, when sonde has no
/// credentials for the store: that, and how a `credential_process` ended.
/// Never the source's own words: a process's output, a token file's path
/// or an STS answer is not the program's to read.
fn credentials_failure(endpoint_id: &str, error: &str) -> String {
    let ended = error
        .split("credential_process exited with ")
        .nth(1)
        .and_then(|rest| {
            ["exit status: ", "exit code: ", "signal: "]
                .iter()
                .find_map(|kind| {
                    let code: String = rest
                        .strip_prefix(kind)?
                        .chars()
                        .take_while(|c| c.is_ascii_hexdigit() || *c == 'x')
                        .take(12)
                        .collect();
                    (!code.is_empty()).then(|| format!(" (credential_process: {kind}{code})"))
                })
        })
        .unwrap_or_default();
    format!(
        "sonde has no credentials for {endpoint_id}{ended}: `sonde endpoints test {endpoint_id}` says why"
    )
}

fn xml_error(status: u16, code: &str, message: &str) -> Response<Out> {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>{}</Code><Message>{}</Message><RequestId>sonde-proxy</RequestId></Error>",
        xml_text(code),
        xml_text(message)
    );
    Response::builder()
        .status(status)
        .header("content-type", "application/xml")
        .header("x-sonde-proxy", "refused")
        .body(full(Bytes::from(body)))
        .expect("static response")
}

/// An injected fault's answer: S3's error document, marked as sonde's, and
/// a throttling one with the wait it asks for ([`fault::retry_after`]).
fn fault_error(status: u16, code: &str, message: &str, scenario: &str) -> Response<Out> {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>{}</Code><Message>{}</Message><RequestId>sonde-fault</RequestId></Error>",
        xml_text(code),
        xml_text(message)
    );
    let mut b = Response::builder()
        .status(status)
        .header("content-type", "application/xml")
        .header("x-sonde-fault", scenario);
    if let Some(ms) = fault::retry_after(status, code) {
        b = b.header("x-amz-retry-after", ms.to_string());
    }
    b.body(full(Bytes::from(body))).expect("static response")
}

fn full(b: Bytes) -> Out {
    Full::new(b).map_err(|never| match never {}).boxed()
}

/// A request the policy refuses: recorded as refused, answered 403.
/// The hosts no proxy is asked for, as the environment says them (either
/// spelling), and this machine's own beside them.
fn no_proxy(name: &str) -> String {
    let other = if name == "NO_PROXY" {
        "no_proxy"
    } else {
        "NO_PROXY"
    };
    let set = [name, other]
        .into_iter()
        .find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()));
    with_loopback(set.as_deref())
}

fn with_loopback(set: Option<&str>) -> String {
    let mut hosts: Vec<&str> = set
        .into_iter()
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .collect();
    for own in ["127.0.0.1", "localhost", "::1"] {
        if !hosts.contains(&own) && !hosts.contains(&"*") {
            hosts.push(own);
        }
    }
    hosts.join(",")
}

/// Reads what is left of a refused request's body, and lets it go: a client
/// still sending when the 403 comes and the connection closes sees a reset,
/// not the refusal. Up to 64 MiB, and while it moves. None of one that asked
/// first (`Expect: 100-continue`): the refusal is its answer.
async fn take_in(headers: &http::HeaderMap, mut body: Incoming, idle: std::time::Duration) {
    if headers.contains_key("expect") {
        return;
    }
    let mut left = 64usize << 20;
    while let Ok(Some(Ok(frame))) = tokio::time::timeout(idle, body.frame()).await {
        let n = frame.data_ref().map_or(0, |d| d.len());
        let Some(rest) = left.checked_sub(n) else {
            break;
        };
        left = rest;
    }
}

/// A request that came after the write its program is ended at: read, not
/// sent on and not answered. It waits for its program to go; read to its
/// end, or its connection's closing is not seen and the proxy waits for it.
async fn unanswered(mut body: Incoming) -> Response<Out> {
    while let Some(frame) = body.frame().await {
        if frame.is_err() {
            // (its program went: this goes to nobody)
            return xml_error(503, "ServiceUnavailable", "the program was ended");
        }
    }
    std::future::pending().await
}

fn refuse(shared: &Shared, mut record: Record, msg: String) -> Response<Out> {
    record.status = Some(403);
    record.rare_mut().error_body = Some(msg.clone());
    record
        .lists_mut()
        .response_headers
        .push(Header::new("x-sonde-proxy", "refused"));
    record
        .lists_mut()
        .response_headers
        .push(Header::new("x-sonde-policy", shared.cfg.policy.name()));
    shared.log.push(record);
    xml_error(403, "AccessDenied", &msg)
}

/// Whether the recording policy refused `r` (not the store, not a fault).
pub fn refused_by_policy(r: &Record) -> bool {
    r.response_headers()
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("x-sonde-policy"))
}

/// Every value of the list header `name`, joined by commas as one: a
/// second `Transfer-Encoding` or `x-amz-trailer` is read, not passed over
/// while it is forwarded.
fn header_list(headers: &http::HeaderMap, name: &str) -> String {
    headers
        .get_all(name)
        .iter()
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .collect::<Vec<_>>()
        .join(",")
}

fn header_value(headers: &http::HeaderMap, name: &str) -> String {
    headers
        .get(name)
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .unwrap_or_default()
}

async fn handle(
    shared: Arc<Shared>,
    req: Request<Incoming>,
    first: bool,
    sending: Arc<Sending>,
) -> Result<Response<Out>, Infallible> {
    let (parts, body) = req.into_parts();
    let expects = |v: &http::HeaderValue| v.as_bytes().eq_ignore_ascii_case(b"100-continue");
    if parts.version == http::Version::HTTP_11
        && parts.headers.get("expect").is_some_and(expects)
        && hyper::body::Body::is_end_stream(&body)
    {
        (sending.continues).store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let busy = match &shared.cfg.crash {
        Some(c) => match c.enter() {
            None => return Ok(unanswered(body).await),
            busy => busy,
        },
        None => None,
    };
    let method = parts.method.as_str().to_string();
    let host = parts
        .headers
        .get("host")
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .or_else(|| parts.uri.authority().map(|a| a.to_string()))
        .unwrap_or_default();
    let (bucket, key) = parse_target(&host, parts.uri.path());
    let mut query = parse_query(parts.uri.query());
    let presigned = query
        .iter()
        .any(|(k, _)| k == "X-Amz-Signature" || k == "Signature");
    if presigned {
        query.retain(|(k, _)| !PRESIGN_PARAMS.contains(&k.as_str()));
    }
    let app_headers = s3raw::header_pairs(&parts.headers);
    let operation = op::classify(
        &method,
        bucket.as_deref(),
        key.as_deref(),
        &query,
        &app_headers,
    );

    let client = &shared.client;
    let cfg = client.config();
    // a bucket the store said is in another region is signed for it
    let region = bucket
        .as_deref()
        .and_then(|b| shared.regions.lock().get(b).cloned())
        .unwrap_or_else(|| cfg.region.clone());
    let endpoint = in_region(&cfg.endpoint, &cfg.region, &region);
    // the key goes on as the program wrote it, byte for byte (`a%2Fb`,
    // `%FF`, `a//b`): decoded and encoded again it could name another key.
    // It is signed as the store reads it.
    let raw_key = raw_key(&host, parts.uri.path());
    // the key no-delete knows what was made by: a key that is not text has
    // a record (`%FF`) another key's has too (`%25FF`), so it is not one
    let made_key = key.as_deref().filter(|_| raw_key.is_none_or(text_key));
    let (origin, path, upstream_host) = client.address_raw(&endpoint, bucket.as_deref(), raw_key);
    let canonical = sigv4::canonical_uri(&path);
    let qs = sigv4::canonical_query(&query);
    let url = if qs.is_empty() {
        format!("{origin}{path}")
    } else {
        format!("{origin}{path}?{qs}")
    };

    // the request as the application saw it: from its arrival (a buffered
    // body's upload included) to the answer
    let received = Instant::now();
    let mut record = Record {
        id: 0,
        time: Utc::now(),
        kind: operation.as_str().into(),
        method: method.as_str().into(),
        bucket: bucket.as_deref().map(Into::into),
        key: key.as_deref().map(Into::into),
        status: None,
        latency_ms: 0.0,
        retries: 0,
        request_bytes: None.into(),
        response_bytes: None.into(),
        first_byte_ms: None.into(),
        waited: Default::default(),
        rare: reqlog::Rare {
            endpoint: cfg.endpoint_id.as_str().into(),
            url: url.clone(),
            region: Some(region.as_str().into()),
            job: shared.cfg.tag.clone(),
            ..Default::default()
        }
        .into(),
        lists: reqlog::Lists {
            query: query.iter().map(|(k, v)| (k.into(), v.into())).collect(),
            request_headers: app_headers
                .iter()
                // (a control body's hash and a body's framing are sonde's to
                // say: see below)
                .filter(|(k, _)| {
                    ![
                        fault::BODY_HASH_HEADER,
                        reqlog::CHUNK_HEADER,
                        reqlog::SENT_HEADER,
                    ]
                    .iter()
                    .any(|own| k.eq_ignore_ascii_case(own))
                })
                .map(|(k, v)| Header::new(k, v))
                .collect(),
            // (one value for all: such records share their header lists)
            response_headers: first
                .then(|| Header::new(reqlog::CONN_HEADER, reqlog::CONN_NEW))
                .into_iter()
                .collect(),
            requester: None,
        }
        .into(),
    };
    if presigned {
        record.lists_mut().request_headers.push(Header::new(
            "x-sonde-note",
            "presigned URL, re-signed by sonde",
        ));
    }

    // S3 Express One Zone is not recorded: said plainly, before its session
    // credentials would be refused as a key sonde did not give
    if let Some(why) = express(bucket.as_deref(), &operation, &parts.headers) {
        let msg = format!("sonde refused the request: {why}");
        record.status = Some(501);
        record.rare_mut().error_body = Some(msg.clone());
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-proxy", "refused"));
        shared.log.push(record);
        return Ok(xml_error(501, "NotImplemented", &msg));
    }

    // only the program sonde gave its keys to, from this machine
    if let Err(why) = admit(&shared.cfg, &parts, &host) {
        let msg = format!("sonde refused the request: {why}");
        record.status = Some(403);
        record.rare_mut().error_body = Some(msg.clone());
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-proxy", "refused"));
        shared.log.push(record);
        return Ok(xml_error(403, "SignatureDoesNotMatch", &msg));
    }

    // under every policy: what the proxy read as no bucket must not reach a
    // store that reads it as one
    if empty_first_segment(&host, parts.uri.path()) {
        let msg = "sonde refused the request: its path starts with an empty segment (//), so it names no bucket";
        record.status = Some(400);
        record.rare_mut().error_body = Some(msg.into());
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-proxy", "refused"));
        shared.log.push(record);
        return Ok(xml_error(400, "InvalidURI", msg));
    }

    // `.` or `..` (or authority/path-breaking chars) in the bucket's place names no bucket
    let bad_bucket = bucket.as_deref().is_some_and(|b| {
        dot_bucket(Some(b))
            || b.bytes().any(|c| {
                c.is_ascii_control()
                    || c.is_ascii_whitespace()
                    || matches!(c, b'/' | b'\\' | b'?' | b'#' | b'@' | b':')
            })
    });
    if bad_bucket {
        let msg = if dot_bucket(bucket.as_deref()) {
            "sonde refused the request: its bucket is . or .."
        } else {
            "sonde refused the request: its bucket name contains invalid characters"
        };
        record.status = Some(400);
        record.rare_mut().error_body = Some(msg.into());
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-proxy", "refused"));
        shared.log.push(record);
        return Ok(xml_error(400, "InvalidURI", msg));
    }

    // no-delete lets a program remove what it made in this recording (its
    // own upload, an object it wrote, a bucket it created); a batch of
    // deletes is judged once its document is read
    let mut judge_batch = false;
    if let Some(mode) = shared.cfg.policy.refuses(&method, &operation, &query) {
        let own = mode == "no-delete"
            && shared
                .cfg
                .made
                .may_remove(&operation, bucket.as_deref(), made_key, &query, None);
        judge_batch = mode == "no-delete" && operation == "DeleteObjects" && !own;
        if !own && !judge_batch {
            let msg = format!("sonde refused {operation}: the proxy runs in {mode} mode");
            take_in(&parts.headers, body, cfg.timeout).await;
            return Ok(refuse(&shared, record, msg));
        }
    }
    if let Some(header) = shared.cfg.policy.refuses_headers(&app_headers) {
        let why = match header {
            "x-minio-force-delete" => "it deletes all there is under what it names",
            _ => "it sets a governance retention aside",
        };
        let msg = format!(
            "sonde refused {operation}: {why} ({header}), and the proxy runs in {} mode",
            shared.cfg.policy.name()
        );
        take_in(&parts.headers, body, cfg.timeout).await;
        return Ok(refuse(&shared, record, msg));
    }

    let content_sha = header_value(&parts.headers, "x-amz-content-sha256");
    let length: Option<u64> = header_value(&parts.headers, "content-length").parse().ok();
    let chunked_te = header_list(&parts.headers, "transfer-encoding")
        .to_ascii_lowercase()
        .contains("chunked");
    let has_body = length.is_some_and(|l| l > 0) || chunked_te;
    let streaming_sig = chunked::is_signed_streaming(&content_sha);
    // what an aws-chunked body says its payload comes to: held to it
    let declared: Option<u64> = header_value(&parts.headers, "x-amz-decoded-content-length")
        .parse()
        .ok();
    let unsigned_chunks = content_sha == sigv4::STREAMING_UNSIGNED_TRAILER;
    // no time for the whole exchange (a large body takes what it takes), only
    // for one that has stopped moving
    let idle = cfg.timeout;
    // a signed aws-chunked body is decoded as it arrives, unless it is a
    // control document (read whole, kept) or its length cannot be told the
    // store before it ends
    let streamed = (streaming_sig && !reqlog::is_control_operation(&operation))
        .then(|| Streamed::of(&parts.headers))
        .flatten();
    // a body read whole waits its turn in the buffering budget, held until
    // the request is answered
    let reserved = reserve(&shared.cfg, length, declared);
    let _budget = if (streaming_sig && streamed.is_none()) || (has_body && length.is_none()) {
        shared
            .buffered
            .clone()
            .acquire_many_owned(buffer_share(&shared.cfg, Some(reserved as u64)))
            .await
            .ok()
    } else {
        None
    };

    // a control document (DeleteObjects, a lifecycle rule) is read now: it
    // is small, it is kept on the record, and it tells one request without a
    // key from the next (two batches of deletes are two requests to fail)
    let mut body = Some(body);
    let mut early: Option<Bytes> = None;
    // what becomes of the program's body on its way: a body that is not the
    // one its headers said fails the request as the program's own mistake
    let upload = Upload::default();
    let mut body_hash: Option<String> = None;
    // the payload of an unsigned aws-chunked body read whole, when it said
    // none (`x-amz-decoded-content-length`): the record's size, not its framing
    let mut decoded: Option<u64> = None;
    // a control document, however it is framed, is read to 4 MiB of payload
    // and its framing, never to the most one body may take: an aws-chunked
    // one that says its payload is held to that, its framing given room
    // past it (a 4 MiB batch of deletes, framed, is over 4 MiB)
    let control_limit = match declared {
        Some(d) if streaming_sig || unsigned_chunks => reserve(&shared.cfg, None, Some(d)),
        _ => CONTROL_MAX,
    };
    if has_body
        && reqlog::is_control_operation(&operation)
        && length.is_none_or(|n| n <= control_limit as u64)
        && declared.is_none_or(|d| d <= CONTROL_MAX as u64)
    {
        let limit = match length {
            Some(_) => control_limit,
            None => reserve(
                &shared.cfg,
                None,
                Some(declared.unwrap_or(CONTROL_MAX as u64)),
            ),
        };
        // the document read once, here, however it came (a length or HTTP
        // chunked): an unsigned aws-chunked one is held to its framing and to
        // the payload it said it had now, before any policy reads it
        let asked = Instant::now();
        let read = whole(None, body.take(), limit, idle).await;
        upload.waited_also(asked.elapsed());
        let read = read.and_then(|raw| {
            if unsigned_chunks {
                let d = chunked::decode(&raw).map_err(BodyError::framing)?;
                BodyError::length(declared, d.payload.len() as u64)?;
                decoded = Some(d.payload.len() as u64);
            }
            Ok(raw)
        });
        match read {
            Ok(raw) => {
                // the document itself, not its transfer framing
                // (kept now: a request sonde answers itself has it too)
                // (an unsigned aws-chunked one too: the store reads the
                // document inside it, so no-delete and the record must)
                let hash = match (streaming_sig || unsigned_chunks).then(|| chunked::decode(&raw)) {
                    Some(Ok(d)) => {
                        record.rare_mut().request_body =
                            Some(String::from_utf8_lossy(&d.payload).into_owned());
                        fault::body_hash(&d.payload)
                    }
                    _ => {
                        record.rare_mut().request_body =
                            Some(String::from_utf8_lossy(&raw).into_owned());
                        fault::body_hash(&raw)
                    }
                };
                record
                    .lists_mut()
                    .request_headers
                    .push(Header::new(fault::BODY_HASH_HEADER, &hash));
                body_hash = Some(hash);
                early = Some(raw);
            }
            Err(e) => {
                let msg = e.message();
                record.rare_mut().transport_error = Some(msg.clone());
                shared.log.push(record);
                return Ok(xml_error(400, e.code, &msg));
            }
        }
    }
    if judge_batch
        && !shared.cfg.made.may_remove(
            &operation,
            bucket.as_deref(),
            made_key,
            &query,
            record.rare().request_body.as_deref(),
        )
    {
        let msg = format!(
            "sonde refused {operation}: it names objects this recording did not write, and the proxy runs in no-delete mode"
        );
        return Ok(refuse(&shared, record, msg));
    }
    if let Some(mode) = shared
        .cfg
        .policy
        .refuses_document(&operation, record.rare().request_body.as_deref())
    {
        let msg = format!("sonde refused {operation}: the proxy runs in {mode} mode");
        return Ok(refuse(&shared, record, msg));
    }
    // a trial's run kept to its own place writes nowhere else: a rename
    // takes its source's key away too, so its source stays there as well
    let source = (operation == "RenameObject")
        .then(|| {
            rename_source(
                &header_value(&parts.headers, "x-amz-rename-source"),
                bucket.as_deref(),
            )
        })
        .flatten();
    if let Some(word) = shared
        .cfg
        .made
        .strays(
            &method,
            &operation,
            bucket.as_deref(),
            key.as_deref(),
            record.rare().request_body.as_deref(),
        )
        .or_else(|| {
            source.as_deref().and_then(|k| {
                shared
                    .cfg
                    .made
                    .strays(&method, &operation, bucket.as_deref(), Some(k), None)
            })
        })
    {
        let msg = format!(
            "sonde refused {operation}: this run of the trial writes only where its name ({word}) is, and this is elsewhere"
        );
        if let Some(body) = body.take() {
            take_in(&parts.headers, body, idle).await;
        }
        return Ok(refuse(&shared, record, msg));
    }

    // (a far store takes as long after it has the body as with none: one
    // still to come is held once it is in, not while it comes)
    let (held_now, held_after) = match has_body && early.is_none() {
        true => (None, shared.cfg.latency),
        false => (shared.cfg.latency, None),
    };
    if let Some(d) = held_now {
        tokio::time::sleep(d).await;
    }

    // a trial's faults: answered here, delayed, or sent on with the answer
    // to be lost. The record says so, so that no reader blames the store.
    let mut after = After::Forward;
    let fault = shared.cfg.faults.as_ref().and_then(|f| {
        f.decide(&fault::Asked {
            method: &method,
            op: &operation,
            bucket: bucket.as_deref(),
            key: key.as_deref(),
            query: &query,
            body_hash: body_hash.as_deref(),
            headers: &app_headers,
        })
        .map(|v| (f.name.clone(), v))
    });
    match fault {
        Some((name, fault::Verdict::Answer { status, code })) => {
            // the body is taken first, as a store that answers an error does
            if let Some(mut body) = body.take() {
                while let Some(Ok(_)) = body.frame().await {}
            }
            let msg = format!("sonde answered in the store's place (scenario {name})");
            record.rare_mut().injected = Some(name.clone());
            record.status = Some(status);
            record.rare_mut().error_body = Some(format!("{code}: {msg}"));
            record.latency_ms = received.elapsed().as_secs_f64() * 1000.0;
            record
                .lists_mut()
                .response_headers
                .push(Header::new("x-sonde-fault", &name));
            if let Some(ms) = fault::retry_after(status, &code) {
                record
                    .lists_mut()
                    .response_headers
                    .push(Header::new("x-amz-retry-after", ms.to_string()));
            }
            shared.log.push(record);
            return Ok(fault_error(status, &code, &msg, &name));
        }
        Some((name, fault::Verdict::DeleteNone { code })) => {
            if let Some(mut body) = body.take() {
                while let Some(Ok(_)) = body.frame().await {}
            }
            let msg = format!("sonde answered in the store's place (scenario {name})");
            let rare = record.rare();
            let keys: Vec<String> = (rare.request_body.as_deref())
                .map(reqlog::deleted_objects)
                .unwrap_or_default()
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            let answer = fault::none_deleted(&keys, &code, &msg);
            record.rare_mut().injected = Some(name.clone());
            record.status = Some(200);
            record.latency_ms = received.elapsed().as_secs_f64() * 1000.0;
            record
                .lists_mut()
                .response_headers
                .push(Header::new("x-sonde-fault", &name));
            let mut scan = reqlog::AnswerScan::of("DeleteObjects");
            scan.feed(answer.as_bytes());
            scan.finish().mark(&mut record);
            shared.log.push(record);
            return Ok(Response::builder()
                .status(200)
                .header("content-type", "application/xml")
                .header("x-sonde-fault", name)
                .body(full(Bytes::from(answer)))
                .expect("static response"));
        }
        Some((name, fault::Verdict::Wait(d))) => {
            record.rare_mut().injected = Some(name);
            // a program that stops waiting closes its connection, and this
            // is dropped mid-wait: the record is kept all the same, as an
            // attempt it gave up on, so that a trial reads what followed
            let held = GivenUp {
                record: Some(record.clone()),
                log: shared.clone(),
                received,
            };
            tokio::time::sleep(d).await;
            held.waited();
        }
        Some((name, fault::Verdict::LoseAnswer)) => {
            record.rare_mut().injected = Some(name);
            after = After::LoseAnswer;
        }
        Some((name, fault::Verdict::CutBody { met })) => {
            record.rare_mut().injected = Some(name);
            after = After::CutBody(met);
        }
        Some((name, fault::Verdict::Hide)) => {
            record.rare_mut().injected = Some(name);
            after = After::Hide;
        }
        Some((_, fault::Verdict::Other { key })) => {
            let b = bucket.as_deref().unwrap_or("");
            if other::store_again(&shared.client, b, &key).await {
                record
                    .lists_mut()
                    .request_headers
                    .push(Header::new(fault::OTHER_HEADER, &key));
            }
        }
        None => {}
    }
    // from here a program that stops waiting (its connection goes, and this
    // handler with it) still leaves its record, as far as it got
    let mut held = Unanswered {
        record: Some(record.clone()),
        log: shared.clone(),
        received,
        upload: None,
    };

    // headers to forward, and the payload
    let mut out: Vec<(String, String)> = app_headers
        .iter()
        .filter(|(k, _)| !DROP_REQUEST.contains(&k.to_ascii_lowercase().as_str()))
        .cloned()
        .collect();
    // an object's (or a part's) own bytes as the program asked them (a store may decode
    // one stored gzipped when not asked for it): sonde reads no object's
    // body; any other answer plain
    let asked = app_headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(IDENTITY.0))
        .filter(|_| matches!(record.kind.as_str(), "GetObject" | "GetPart"));
    match asked {
        Some(h) => out.push(h.clone()),
        None => out.push((IDENTITY.0.into(), IDENTITY.1.into())),
    }
    let moved = Moved::default();
    // the payload's bytes, when the body sent is framed otherwise
    let mut payload_len = None;
    let (payload_hash, upstream_body, sent_len): (String, reqwest::Body, Option<u64>) =
        if let (Some(plan), None) = (&streamed, &early) {
            let incoming = body.take().expect("a body not read early is still here");
            payload_len = Some(plan.decoded);
            plan.forward(&mut out);
            held.upload = Some(upload.clone());
            (
                plan.payload_hash().to_string(),
                plan.body(incoming, moved.clone(), upload.clone()),
                Some(plan.sent_len()),
            )
        } else if streaming_sig {
            // a body that says it carries nothing is framing alone: a few
            // lines, read whole and held to them before the store has any
            let empty = declared == Some(0);
            let limit = if empty { EMPTY_FRAMING_MAX } else { reserved };
            let asked = Instant::now();
            let read = whole(early.take(), body.take(), limit, idle).await;
            upload.waited_also(asked.elapsed());
            let read = read
                .map_err(|e| {
                    if empty && e.over_limit() {
                        BodyError::longer(0)
                    } else {
                        e
                    }
                })
                .and_then(|raw| decode_whole(&raw))
                .and_then(|d| {
                    // the payload it said it had, no less and no more
                    BodyError::length(declared, d.payload.len() as u64)?;
                    upload.framed(d.chunk);
                    let trailers = named_checksums(&parts.headers, d.trailers)?;
                    Ok((d.payload, trailers))
                });
            let (payload, trailers) = match read {
                Ok(read) => read,
                Err(e) => {
                    let msg = e.message();
                    record.rare_mut().transport_error = Some(msg.clone());
                    held.push(record);
                    return Ok(xml_error(400, e.code, &msg));
                }
            };
            out.retain(|(k, _)| {
                let k = k.to_ascii_lowercase();
                k != "x-amz-decoded-content-length" && k != "x-amz-trailer"
            });
            for (k, v) in out.iter_mut() {
                if k.eq_ignore_ascii_case("content-encoding") {
                    *v = v
                        .split(',')
                        .map(str::trim)
                        .filter(|e| !e.eq_ignore_ascii_case("aws-chunked"))
                        .collect::<Vec<_>>()
                        .join(",");
                }
            }
            out.retain(|(k, v)| !(k.eq_ignore_ascii_case("content-encoding") && v.is_empty()));
            for (k, v) in trailers {
                if !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&k)) {
                    out.push((k, v));
                }
            }
            let hash = sigv4::sha256_hex(&payload);
            let n = payload.len() as u64;
            // kept as one read early is: a document past 4 MiB goes unkept
            if reqlog::is_control_operation(&operation) && payload.len() <= CONTROL_MAX {
                record.rare_mut().request_body =
                    Some(String::from_utf8_lossy(&payload).into_owned());
            }
            (hash, moved.body(payload.into()), Some(n))
        } else if !has_body {
            let hash = if content_sha.is_empty() {
                sigv4::EMPTY_SHA256.to_string()
            } else {
                content_sha.clone()
            };
            (hash, reqwest::Body::from(Bytes::new()), Some(0))
        } else {
            let hash = if content_sha.is_empty() {
                sigv4::UNSIGNED_PAYLOAD.to_string()
            } else {
                content_sha.clone()
            };
            match length {
                // a control document (DeleteObjects, a lifecycle rule), read
                // whole above and kept on the record: sent as it came
                _ if early.is_some() => {
                    let raw = early.take().expect("read whole above");
                    let n = raw.len() as u64;
                    (hash, moved.body(raw), Some(n))
                }
                Some(n) => {
                    // as sent; an unsigned aws-chunked body's payload is
                    // measured as it goes, against what it said (where it
                    // said nothing, its framing is held to and its payload
                    // counted all the same)
                    let framing = if unsigned_chunks {
                        Framing::Measured {
                            decoder: chunked::Decoder::default(),
                            declared,
                        }
                    } else {
                        Framing::Plain
                    };
                    let incoming = body.take().expect("a body not read early is still here");
                    held.upload = Some(upload.clone());
                    (
                        hash,
                        client_body(incoming, moved.clone(), upload.clone(), framing),
                        Some(n),
                    )
                }
                None => {
                    // chunked transfer without a length: S3 wants one
                    let asked = Instant::now();
                    let read = whole(early.take(), body.take(), reserved, idle).await;
                    upload.waited_also(asked.elapsed());
                    let raw = match read {
                        Ok(raw) => raw,
                        Err(e) => {
                            let msg = e.message();
                            record.rare_mut().transport_error = Some(msg.clone());
                            held.push(record);
                            return Ok(xml_error(400, e.code, &msg));
                        }
                    };
                    // an unsigned aws-chunked body, whole in hand: held to its
                    // framing and its payload as one sent with a length is
                    if unsigned_chunks {
                        let got = chunked::decode(&raw)
                            .map_err(BodyError::framing)
                            .and_then(|d| {
                                let got = d.payload.len() as u64;
                                upload.framed(d.chunk);
                                BodyError::length(declared, got).map(|()| got)
                            });
                        match got {
                            Ok(got) => decoded = Some(got),
                            Err(e) => {
                                let msg = e.message();
                                record.rare_mut().transport_error = Some(msg.clone());
                                held.push(record);
                                return Ok(xml_error(400, e.code, &msg));
                            }
                        }
                    }
                    let n = raw.len() as u64;
                    (hash, moved.body(raw), Some(n))
                }
            }
        };
    // an unsigned aws-chunked body goes as sent: its payload is what it
    // says, or what was counted of it when it said nothing and was read whole
    if unsigned_chunks {
        payload_len = declared.or(decoded);
    }
    record.request_bytes = payload_len.or(sent_len).into();
    held.keep(&record);

    out.push(("host".into(), upstream_host));
    let reframed = has_body
        && !content_sha.is_empty()
        && framing_word(&payload_hash) != framing_word(&content_sha);
    let sent_framing = framing_word(&payload_hash).to_string();
    // as sent before it is signed: signed again for another region
    let unsigned = out.clone();
    // signing's credentials may be fetched now (STS, IMDS): not the store's time
    let fetching = Instant::now();
    let credentials = client.credentials().await;
    let fetched = fetching.elapsed();
    let mut signed_with = None;
    match credentials {
        Ok(Some(creds)) => {
            sigv4::sign_headers(
                &mut out,
                &method,
                &canonical,
                &query,
                &payload_hash,
                &region,
                "s3",
                Utc::now(),
                &creds,
            );
            signed_with = Some(creds);
        }
        // not signed (an anonymous endpoint): a body still framed says so
        Ok(None) => {
            if payload_hash.starts_with("STREAMING-") {
                out.push(("x-amz-content-sha256".into(), payload_hash.clone()));
            }
        }
        Err(e) => {
            let msg = credentials_failure(&cfg.endpoint_id, &e.message);
            record.rare_mut().transport_error = Some(msg.clone());
            held.push(record);
            return Ok(xml_error(500, "SondeCredentials", &msg));
        }
    }

    if let Some(n) = sent_len
        && (n > 0 || method == "PUT" || method == "POST")
    {
        out.push(("content-length".into(), n.to_string()));
    }
    // a path the HTTP client's URL library would write otherwise (a `.` or
    // `..` segment folded into another key, a `\` or `|` encoded) goes as
    // written, on a connection of its own
    let as_is = reqwest::Url::parse(&url).map_or(true, |u| u.path() != path);
    let send = async {
        if as_is {
            return asis::send(
                &parts.method,
                &url,
                &out,
                upstream_body,
                cfg.ca_pem.as_deref(),
            )
            .await;
        }
        let mut rb = client.http_streaming().request(parts.method.clone(), &url);
        for (k, v) in &out {
            if !k.eq_ignore_ascii_case("host") {
                rb = rb.header(k.as_str(), v.as_bytes());
            }
        }
        rb.body(upstream_body).send().await.map_err(|e| said(&e))
    };
    moved.touch();
    let sent = tokio::select! {
        r = send => r,
        _ = moved.quiet_for(idle) => {
            // the store waits for a body the program has stopped sending
            if upload.waiting() {
                upload.fail(BodyError::quiet(idle));
            }
            Err(stalled(idle))
        }
    };
    if let (Some(d), true) = (held_after, sent.is_ok()) {
        tokio::time::sleep(d).await;
    }
    let mut sent = sent;
    // the bucket is in another region (AWS says which): kept for the
    // bucket's next requests, and a request with no body is sent again,
    // signed for it, as an SDK would
    if let Ok(r) = &sent
        && let Some(b) = bucket.as_deref()
        && let Some(moved_to) = bucket_region(r.status().as_u16(), r.headers(), &region)
    {
        shared
            .regions
            .lock()
            .insert(b.to_string(), moved_to.clone());
        if sent_len == Some(0)
            && !as_is
            && let Some(creds) = &signed_with
        {
            let endpoint = in_region(&cfg.endpoint, &cfg.region, &moved_to);
            let (origin, path, host) = client.address_raw(&endpoint, Some(b), raw_key);
            let url = if qs.is_empty() {
                format!("{origin}{path}")
            } else {
                format!("{origin}{path}?{qs}")
            };
            let mut again: Vec<(String, String)> = unsigned
                .iter()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("host"))
                .cloned()
                .collect();
            again.push(("host".into(), host));
            sigv4::sign_headers(
                &mut again,
                &method,
                &sigv4::canonical_uri(&path),
                &query,
                &payload_hash,
                &moved_to,
                "s3",
                Utc::now(),
                creds,
            );
            if method == "PUT" || method == "POST" {
                again.push(("content-length".into(), "0".into()));
            }
            let mut rb = client.http_streaming().request(parts.method.clone(), &url);
            for (k, v) in &again {
                if !k.eq_ignore_ascii_case("host") {
                    rb = rb.header(k.as_str(), v.as_bytes());
                }
            }
            record.rare_mut().url = url;
            record.rare_mut().region = Some(moved_to.as_str().into());
            sent = match tokio::time::timeout(idle, rb.body(Bytes::new()).send()).await {
                Ok(Ok(r)) => Ok(r),
                Ok(Err(e)) => Err(said(&e)),
                Err(_) => Err(stalled(idle)),
            };
        }
    }
    record.latency_ms = received.elapsed().saturating_sub(fetched).as_secs_f64() * 1000.0;
    record.waited.sending = upload.waited_ms();
    let resp = match sent {
        Ok(r) => r,
        Err(msg) => {
            // the program's own body failed the request (cut, stalled, not
            // the length it said): its mistake, answered as S3 answers it.
            // The store saw the request stop before its end, and kept nothing.
            if let Some(e) = upload.failed() {
                let msg = e.message();
                record.rare_mut().transport_error = Some(msg.clone());
                // what arrived of it, not the length it said
                record.request_bytes = Some(upload.so_far()).into();
                held.push(record);
                return Ok(xml_error(400, e.code, &msg));
            }
            // (a body that stopped with no error said yet: what arrived)
            held.arrived(&mut record);
            record.rare_mut().transport_error = Some(msg.clone());
            held.push(record);
            return Ok(xml_error(502, "SondeUpstreamError", &msg));
        }
    };

    // an unsigned aws-chunked body that said no payload length, sent on as
    // it came: its payload, counted on its way, not its framing
    if payload_len.is_none()
        && let Some(n) = upload.payload()
    {
        record.request_bytes = Some(n).into();
    }
    // how its body was framed, and how the store was sent it, where sonde
    // could not send it so (a replay sends it as the program did)
    let mut said = Vec::new();
    if let Some(n) = upload.chunk() {
        said.push(Header::new(reqlog::CHUNK_HEADER, n.to_string()));
    }
    if reframed {
        said.push(Header::new(reqlog::SENT_HEADER, sent_framing));
    }
    if !said.is_empty() {
        record.lists_mut().request_headers.extend(said);
    }
    let status = resp.status();
    // (a store's own `x-sonde-*`, another sonde's before this one: sonde's
    // words in a record are this sonde's alone)
    let headers: Vec<(String, String)> = s3raw::header_pairs(resp.headers())
        .into_iter()
        .filter(|(k, _)| !sondes_header(k))
        .collect();
    record.status = Some(status.as_u16());
    s3raw::fill_ids(&mut record, &headers);
    record.lists_mut().response_headers = headers.iter().map(|(k, v)| Header::new(k, v)).collect();
    if first {
        record
            .lists_mut()
            .response_headers
            .push(Header::new(reqlog::CONN_HEADER, reqlog::CONN_NEW));
    }
    held.keep(&record);
    let created = fault::condition(app_headers.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        == Some(fault::Condition::Create);
    // an object made: a write whose 2xx may yet say it failed in its body
    // (a completion, a copy) is made once that body has gone through clean
    let mut made_on_answer: Option<MadeOnAnswer> = None;
    if status.is_success()
        && matches!(method.as_str(), "PUT" | "POST")
        && writes_object(&operation)
        && let (Some(b), Some(k)) = (bucket.as_deref(), made_key)
    {
        let version = headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("x-amz-version-id"))
            .map(|(_, v)| v.as_str());
        if reqlog::may_answer_error(&operation) {
            made_on_answer = Some(MadeOnAnswer {
                bucket: b.to_string(),
                key: k.to_string(),
                version: version.map(str::to_string),
                created,
            });
        } else {
            shared.cfg.made.object(b, k, version, created);
        }
    }
    if status.as_u16() == 404
        && reads_object(&operation)
        && !query.iter().any(|(k, _)| k == "versionId")
        && let (Some(b), Some(k)) = (bucket.as_deref(), made_key)
    {
        shared.cfg.made.missing(b, k);
    }
    if status.is_success()
        && operation == "CreateBucket"
        && let (Some(b), None) = (bucket.as_deref(), key.as_deref())
    {
        shared.cfg.made.bucket(b);
    }
    // an object read: which one read before named its key, and what it
    // names itself, seen as it goes by
    let object = (operation == "GetObject" && status.is_success())
        .then(|| bucket.as_deref().zip(key.as_deref()))
        .flatten();
    let named_by = object.and_then(|(b, k)| shared.answers.naming(b, k));
    // the write a trial ends its program at: made, recorded, never answered
    if let Some(c) = &shared.cfg.crash
        && status.is_success()
        && matches!(method.as_str(), "PUT" | "POST" | "DELETE")
        && c.hits(&record)
    {
        // (a completion is made once its answer has come whole)
        let _ = tokio::time::timeout(idle, resp.bytes()).await;
        if let Some(m) = made_on_answer.take() {
            m.made(&shared.cfg.made);
        }
        record.first_byte_ms = Some(record.latency_ms).into();
        record.latency_ms = received.elapsed().saturating_sub(fetched).as_secs_f64() * 1000.0;
        held.push(record);
        c.fire();
        drop(busy);
        return std::future::pending().await;
    }
    // a fault that needed the store's answer first, and cannot be done to
    // this one, was no fault: the answer goes through as the store's own
    let mut cut: Option<(u64, u64)> = None;
    let faults = shared.cfg.faults.as_deref();
    if let Some(f) = faults
        && status.is_success()
    {
        f.wrote(&operation, bucket.as_deref(), key.as_deref());
    }
    // an object the store shows to be there: read or written, or a create
    // it refused itself
    if let Some(f) = faults
        && key.is_some()
        && ((status.is_success() && (reads_object(&operation) || writes_object(&operation)))
            || (status.as_u16() == 412 && created))
    {
        f.stands(bucket.as_deref(), key.as_deref());
    }
    if let Some(f) = faults
        && status.is_success()
        && matches!(operation.as_str(), "GetObject" | "HeadObject")
        && !query.iter().any(|(k, _)| k == "versionId")
    {
        let range = (app_headers.iter()).find(|(k, _)| k.eq_ignore_ascii_case("range"));
        f.looked(
            bucket.as_deref(),
            key.as_deref(),
            range.map(|(_, v)| v.as_str()),
        );
    }
    if let After::CutBody(met) = &after {
        let whole = resp.content_length();
        match whole.and_then(fault::cut_at) {
            Some(at) if status.is_success() => cut = whole.map(|n| (at, n)),
            _ => {
                if let Some(f) = faults {
                    f.unmeet(met);
                }
                record.rare_mut().injected = None;
                after = After::Forward;
            }
        }
    }
    let plain = !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-encoding"));
    if after == After::Hide
        && status.is_success()
        && plain
        && resp.content_length().is_none_or(|n| n <= 16 << 20)
    {
        // the listing is read whole (it is a page, a thousand keys at most),
        // the keys left out, and the rest goes as the store wrote it
        let Ok(Ok(body)) = tokio::time::timeout(idle, resp.bytes()).await else {
            let msg = "the store's listing stopped part way".to_string();
            record.rare_mut().injected = None;
            record.rare_mut().transport_error = Some(msg.clone());
            held.push(record);
            return Ok(xml_error(502, "SondeUpstreamError", &msg));
        };
        {
            let url = query
                .iter()
                .any(|(k, v)| k == "encoding-type" && v.eq_ignore_ascii_case("url"));
            let stale = faults
                .zip(std::str::from_utf8(&body).ok())
                .and_then(|(f, text)| f.hide(bucket.as_deref().unwrap_or(""), &query, text, url));
            let name = record.rare().injected.clone().unwrap_or_default();
            let sent: Bytes = match stale {
                Some((text, hidden)) => {
                    record
                        .lists_mut()
                        .response_headers
                        .push(Header::new("x-sonde-fault", &name));
                    for k in &hidden {
                        record
                            .lists_mut()
                            .response_headers
                            .push(Header::new(fault::HIDDEN_HEADER, k));
                    }
                    Bytes::from(text)
                }
                None => {
                    // nothing of this run's in it: the store's own answer
                    record.rare_mut().injected = None;
                    body
                }
            };
            let mut builder = Response::builder().status(status);
            for (k, v) in resp_headers_kept(&headers) {
                builder = builder.header(k, v);
            }
            if record.rare().injected.is_some() {
                builder = builder.header("x-sonde-fault", name.as_str());
            }
            // the keys the program was shown, as any listing's record says
            if reqlog::is_listing(&record.kind) {
                let mut keys = reqlog::KeyCounter::default();
                keys.feed(&sent);
                let mut names = reqlog::NameScan::new(url);
                names.feed(&sent);
                let told =
                    (shared.told.lock()).headers(bucket.as_deref().unwrap_or(""), &names.finish());
                let l = record.lists_mut();
                l.response_headers.extend(keys.headers());
                l.response_headers.extend(told);
            }
            record.response_bytes = Some(sent.len() as u64).into();
            record.first_byte_ms = Some(record.latency_ms).into();
            record.latency_ms = received.elapsed().saturating_sub(fetched).as_secs_f64() * 1000.0;
            held.push(record);
            return Ok(builder
                .header("content-length", sent.len().to_string())
                .body(full(sent))
                .expect("valid response"));
        }
    }
    if after == After::Hide {
        // an error, or a listing too large or compressed: the store's own
        record.rare_mut().injected = None;
        after = After::Forward;
    }
    if after == After::LoseAnswer {
        // the store acted; the program is told it failed
        // (its body read and let go piece by piece: a lost GET of a large
        // object is not held in memory to be thrown away)
        drain(resp, idle).await;
        // (its body unread: made, as its status says)
        if let Some(m) = made_on_answer.take() {
            m.made(&shared.cfg.made);
        }
        let name = record.rare().injected.clone().unwrap_or_default();
        let (told, code, msg) = (
            500,
            "InternalError",
            format!(
                "sonde lost the store's answer ({}) on purpose (scenario {name})",
                status.as_u16()
            ),
        );
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-store-status", status.as_str()));
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-fault", &name));
        record.status = Some(told);
        record.rare_mut().error_body = Some(format!("{code}: {msg}"));
        record.latency_ms = received.elapsed().saturating_sub(fetched).as_secs_f64() * 1000.0;
        held.push(record);
        return Ok(fault_error(told, code, &msg, &name));
    }
    let mut builder = Response::builder().status(status);
    for (k, v) in resp.headers() {
        if !DROP_RESPONSE.contains(&k.as_str()) && !sondes_header(k.as_str()) {
            builder = builder.header(k, v);
        }
    }
    // a body to be cut: the status and the whole length go out as the
    // store gave them, and the record says where the body will stop
    let cutting = cut.map(|(at, whole)| {
        let name = record.rare().injected.clone().unwrap_or_default();
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-store-status", status.as_str()));
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-fault", &name));
        record
            .lists_mut()
            .response_headers
            .push(Header::new(CUT_HEADER, at.to_string()));
        builder = std::mem::replace(&mut builder, Response::builder())
            .header("x-sonde-fault", name.as_str());
        Cutting { at, whole, name }
    });

    // an upload the program starts is its own to abort: its id is read from
    // the answer (a few hundred bytes), which goes on whole
    if operation == "CreateMultipartUpload"
        && status.is_success()
        && plain
        && cutting.is_none()
        && let (Some(b), Some(k)) = (bucket.as_deref(), key.as_deref())
        && resp.content_length().is_none_or(|n| n <= 1 << 16)
    {
        let Ok(Ok(body)) = tokio::time::timeout(idle, resp.bytes()).await else {
            let msg = "the store's answer stopped part way".to_string();
            record.rare_mut().transport_error = Some(msg.clone());
            held.push(record);
            return Ok(xml_error(502, "SondeUpstreamError", &msg));
        };
        if let Ok(started) = s3raw::xml::initiate_multipart_upload(&String::from_utf8_lossy(&body))
        {
            shared.cfg.made.upload(b, k, &started.upload_id);
        }
        record.response_bytes = Some(body.len() as u64).into();
        record.first_byte_ms = Some(record.latency_ms).into();
        record.latency_ms = received.elapsed().saturating_sub(fetched).as_secs_f64() * 1000.0;
        held.push(record);
        return Ok(builder.body(full(body)).expect("valid response"));
    }
    record.response_bytes = resp.content_length().into();
    let mut upstream = Box::pin(quiet_limited(resp.bytes_stream(), idle));
    let mut start = Vec::new();
    // an error's body is kept on the record, as much as a record keeps: one
    // that short goes on whole, a longer one as it comes
    if status.as_u16() >= 400 && method != "HEAD" {
        while start.len() <= reqlog::MAX_ERROR_BODY {
            match upstream.next().await {
                Some(Ok(piece)) => start.extend_from_slice(&piece),
                Some(Err(e)) => {
                    let msg = format!("the store's answer stopped part way: {e}");
                    record.rare_mut().transport_error = Some(msg.clone());
                    held.push(record);
                    return Ok(xml_error(502, "SondeUpstreamError", &msg));
                }
                None => {
                    record.response_bytes = Some(start.len() as u64).into();
                    if !start.is_empty() {
                        record.rare_mut().error_body =
                            Some(without_token(&start, signed_with.as_ref()));
                    }
                    held.push(record);
                    // the endpoint's key id, which a SignatureDoesNotMatch
                    // echoes, is not the program's to read: it is told the
                    // one it signs with (41.0)
                    let told = match &signed_with {
                        Some(c) => as_the_programs(start, c, &shared.cfg.client_key),
                        None => start,
                    };
                    if let Some(h) = builder.headers_mut() {
                        h.insert(http::header::CONTENT_LENGTH, told.len().into());
                    }
                    return Ok(builder.body(full(told.into())).expect("valid response"));
                }
            }
        }
        record.rare_mut().error_body = Some(without_token(&start, signed_with.as_ref()));
        // (its length went out with the headers: each byte masked, none taken)
        if let Some(c) = &signed_with {
            for secret in secrets_of(c) {
                start = replaced(start, secret.as_bytes(), &vec![b'*'; secret.len()]);
            }
        }
    }
    let upstream =
        futures::stream::iter((!start.is_empty()).then(|| Ok(Bytes::from(start)))).chain(upstream);
    // the headers are the first byte; the record is logged once the body has
    // gone through (or the program stopped reading it), its time the whole
    // exchange's
    record.first_byte_ms = Some(record.latency_ms).into();
    let listing = reqlog::is_listing(&record.kind) && status.is_success();
    let keys = listing.then(|| {
        let url =
            (query.iter()).any(|(k, v)| k == "encoding-type" && v.eq_ignore_ascii_case("url"));
        (reqlog::KeyCounter::default(), reqlog::NameScan::new(url))
    });
    // a 2xx that may say it failed in its body, read as it goes past
    let answer =
        (status.is_success() && method != "HEAD" && reqlog::may_answer_error(&record.kind))
            .then(|| reqlog::AnswerScan::of(&record.kind));
    // the body's record is its own to log
    held.record = None;
    let mut pending = Pending {
        keys,
        answer,
        made: made_on_answer,
        record: Some(record),
        log: shared.clone(),
        sending,
        received,
        fetched,
        read: 0,
        cut: None,
        cutting: cutting.clone(),
        named_by,
        names: object.map(|(b, k)| shared.answers.begin(b, k)),
        given: None,
        taking: std::time::Duration::ZERO,
    };
    let body = match cutting {
        Some(c) => cut_short(upstream, c.at).left_stream(),
        None => upstream.right_stream(),
    };
    let mut body = Box::pin(body);
    // the closure owns the whole of `pending` (a method, not a field): it
    // goes, and the record is logged, when the body does
    let stream = futures::stream::poll_fn(move |cx| {
        // asked for the next piece: the last one is taken
        pending.taken();
        body.poll_next_unpin(cx).map(|piece| match piece? {
            Ok(chunk) => {
                pending.count(&chunk);
                Some(Ok(Frame::data(chunk)))
            }
            // the status went out already: the record is what says the
            // program did not get the whole of it
            Err(e) => {
                pending.cut(&e);
                Some(Err(e))
            }
        })
    });
    Ok(builder
        .body(BodyExt::boxed(StreamBody::new(stream)))
        .expect("valid response"))
}

/// An error and what caused it, in a line.
fn said(e: &dyn std::error::Error) -> String {
    let mut msg = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        src = s.source();
    }
    msg
}

/// What a store's error body may echo of what sonde signed with, and nobody
/// but sonde is to read: the session token (`<Token-0>` of an ExpiredToken or
/// InvalidToken, a signed header in `<CanonicalRequest>`), as it is and as
/// XML writes it, and the access key id.
fn secrets_of(c: &s3raw::Credentials) -> Vec<String> {
    let mut out = tokens_of(c);
    out.push(c.access_key_id.clone());
    out
}

fn tokens_of(c: &s3raw::Credentials) -> Vec<String> {
    let Some(token) = &c.session_token else {
        return Vec::new();
    };
    let token = token.expose();
    let escaped = token
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let quoted = escaped.replace('"', "&quot;").replace('\'', "&apos;");
    let mut out = vec![token.to_string(), escaped, quoted];
    out.dedup();
    out
}

/// A store's error body as a record keeps it: without the session token
/// sonde signed with, wherever it is (the log's redaction knows it by the
/// element it is in; this by itself).
fn without_token(body: &[u8], c: Option<&s3raw::Credentials>) -> String {
    let mut body = body.to_vec();
    for token in c.map(tokens_of).unwrap_or_default() {
        body = replaced(body, token.as_bytes(), "…".as_bytes());
    }
    String::from_utf8_lossy(&body).into_owned()
}

/// A store's error body as the program is given it: the access key id
/// sonde signed with, wherever the body echoes it (`<AWSAccessKeyId>`, a
/// credential in `<StringToSign>` or `<CanonicalRequest>`), written as the
/// program's own (`own`), and no session token: the program has none.
fn as_the_programs(mut body: Vec<u8>, c: &s3raw::Credentials, own: &str) -> Vec<u8> {
    for token in tokens_of(c) {
        body = replaced(body, token.as_bytes(), "…".as_bytes());
    }
    replaced(body, c.access_key_id.as_bytes(), own.as_bytes())
}

/// `body` with `own` in the place of each `real` (four bytes at least).
fn replaced(body: Vec<u8>, real: &[u8], own: &[u8]) -> Vec<u8> {
    if real.len() < 4 || !body.windows(real.len()).any(|w| w == real) {
        return body;
    }
    let mut out = Vec::with_capacity(body.len());
    let mut rest = &body[..];
    while let Some(at) = rest.windows(real.len()).position(|w| w == real) {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(own);
        rest = &rest[at + real.len()..];
    }
    out.extend_from_slice(rest);
    out
}

/// What is done with a request once it has been sent on.
#[derive(Debug, PartialEq)]
enum After {
    /// The store's answer goes back as it is.
    Forward,
    /// The answer is replaced by a 500.
    LoseAnswer,
    /// The answer's body stops part way.
    CutBody(fault::Met),
    /// The listing leaves out keys this run wrote, or its first.
    Hide,
}

/// A header sonde says its own words in (`x-sonde-…`): a store's answer
/// with one is not passed on as sonde's.
fn sondes_header(name: &str) -> bool {
    name.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("x-sonde-"))
}

/// The response headers that go back to the program as the store sent
/// them: not the connection's own, nor a length a changed body no longer has.
fn resp_headers_kept(headers: &[(String, String)]) -> impl Iterator<Item = (&str, &str)> {
    headers
        .iter()
        .filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            !DROP_RESPONSE.contains(&k.as_str()) && k != "content-length"
        })
        .map(|(k, v)| (k.as_str(), v.as_str()))
}

/// A request a fault holds (a delay): if the program stops waiting and its
/// connection goes, the handler is dropped mid-wait, and this keeps its
/// record, as an attempt the program gave up on.
struct GivenUp {
    record: Option<Record>,
    log: Arc<Shared>,
    received: Instant,
}

impl GivenUp {
    /// The wait was sat out: the request goes on, and is recorded as usual.
    fn waited(mut self) {
        self.record = None;
    }
}

impl Drop for GivenUp {
    fn drop(&mut self) {
        let Some(mut record) = self.record.take() else {
            return;
        };
        let name = record.rare().injected.clone().unwrap_or_default();
        record.latency_ms = self.received.elapsed().as_secs_f64() * 1000.0;
        record.rare_mut().transport_error = Some(format!(
            "the program stopped waiting while sonde held the request (scenario {name})"
        ));
        record
            .lists_mut()
            .response_headers
            .push(Header::new("x-sonde-fault", &name));
        record
            .lists_mut()
            .response_headers
            .push(Header::new(fault::GIVEN_UP_HEADER, "1"));
        self.log.log.push(record);
    }
}

/// A request sent on to the store: if the program stops waiting for the
/// answer, the handler is dropped, and this keeps its record as it was last
/// kept, as an attempt the program gave up on.
struct Unanswered {
    record: Option<Record>,
    log: Arc<Shared>,
    received: Instant,
    /// The program's body, sent on as it arrives: a request it stopped
    /// before the body's end is recorded with what arrived, not the length
    /// it said.
    upload: Option<Upload>,
}

impl Unanswered {
    /// Of a body sent on as it arrived and stopped short: the bytes that
    /// arrived, not those its headers said.
    fn arrived(&self, record: &mut Record) {
        if let Some(u) = &self.upload {
            let got = u.so_far();
            record.waited.sending = u.waited_ms();
            if record.request_bytes.get().is_some_and(|n| got < n) {
                record.request_bytes = Some(got).into();
            }
        }
    }

    /// The record as it is now, kept if the program goes.
    fn keep(&mut self, record: &Record) {
        self.record = Some(record.clone());
    }

    /// The request ended here: its record is logged as it is.
    fn push(mut self, record: Record) {
        self.record = None;
        self.log.log.push(record);
    }
}

impl Drop for Unanswered {
    fn drop(&mut self) {
        let Some(mut record) = self.record.take() else {
            return;
        };
        record.latency_ms = self.received.elapsed().as_secs_f64() * 1000.0;
        self.arrived(&mut record);
        record.rare_mut().transport_error = Some(STOPPED_WAITING.into());
        self.log.log.push(record);
    }
}

/// What a record says of a request the program stopped waiting for.
const STOPPED_WAITING: &str = "the program stopped waiting for the store's answer";

/// The response header a record keeps the place of an injected cut in: the
/// bytes of the body that went out.
pub const CUT_HEADER: &str = "x-sonde-cut-at";

/// How long a cut body's last bytes are given to leave before the
/// connection is dropped.
const CUT_PAUSE: std::time::Duration = std::time::Duration::from_millis(50);

/// A body sonde stops on purpose: after `at` of `whole` bytes.
#[derive(Clone)]
struct Cutting {
    at: u64,
    whole: u64,
    name: String,
}

/// `body` up to `at` bytes, then an error: the connection drops with the
/// rest unsent, as a store's does when it dies in the middle of an answer.
fn cut_short(
    body: impl futures::Stream<Item = std::io::Result<Bytes>> + Send + 'static,
    at: u64,
) -> impl futures::Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    futures::stream::unfold(
        (Box::pin(body), 0u64, false),
        move |(mut body, sent, done)| async move {
            if done {
                return None;
            }
            let stop = || std::io::Error::other("cut by sonde");
            if sent >= at {
                // what went out is on its way before the connection drops:
                // an error at once would take the bytes not yet written
                // with it
                tokio::time::sleep(CUT_PAUSE).await;
                return Some((Err(stop()), (body, sent, true)));
            }
            match body.next().await {
                Some(Ok(chunk)) => {
                    let take = ((at - sent) as usize).min(chunk.len());
                    Some((Ok(chunk.slice(..take)), (body, sent + take as u64, false)))
                }
                Some(Err(e)) => Some((Err(e), (body, sent, true))),
                None => Some((Err(stop()), (body, sent, true))),
            }
        },
    )
}

/// A request body whole: the one read early, or the one still to read
/// (`limit` bytes at most, and never `idle` without a byte: a program that
/// stops sending is answered, not waited for).
async fn whole(
    early: Option<Bytes>,
    body: Option<Incoming>,
    limit: usize,
    idle: std::time::Duration,
) -> Result<Bytes, BodyError> {
    let mut body = match (early, body) {
        (Some(raw), _) => return Ok(raw),
        (None, Some(body)) => body,
        (None, None) => return Ok(Bytes::new()),
    };
    let mut raw = bytes::BytesMut::new();
    loop {
        match tokio::time::timeout(idle, body.frame()).await {
            Err(_) => return Err(BodyError::quiet(idle)),
            Ok(None) => return Ok(raw.freeze()),
            Ok(Some(Err(e))) => return Err(BodyError::cut(&e)),
            Ok(Some(Ok(frame))) => {
                let Ok(data) = frame.into_data() else {
                    continue;
                };
                if raw.len() + data.len() > limit {
                    return Err(BodyError {
                        code: "IncompleteBody",
                        why: OVER_LIMIT.into(),
                    });
                }
                raw.extend_from_slice(&data);
            }
        }
    }
}

/// Why [`whole`] stopped reading a body past its limit.
const OVER_LIMIT: &str = "length limit exceeded";

/// The most an `aws-chunked` body of no payload is read to: its last chunk
/// and a trailer or two, signed.
const EMPTY_FRAMING_MAX: usize = 64 << 10;

/// An `aws-chunked` body held whole, decoded: framing that does not read is
/// `InvalidRequest`, framing that stops before its end `IncompleteBody`, as
/// a body decoded as it arrives ([`Framing::end`]).
fn decode_whole(raw: &[u8]) -> Result<chunked::Decoded, BodyError> {
    let mut d = chunked::Decoder::default();
    let mut payload = Vec::with_capacity(raw.len());
    d.feed(raw, &mut payload).map_err(BodyError::framing)?;
    d.finish().map_err(BodyError::unfinished)?;
    Ok(chunked::Decoded {
        payload,
        chunk: d.chunk(),
        trailers: d.trailers,
    })
}

/// The trailers of a signed `aws-chunked` body read whole that go on as
/// headers: the checksums `x-amz-trailer` names, each of which must be
/// there. No other trailer goes on: it was never judged as a header is
/// (a `x-amz-bypass-governance-retention` there would reach the store
/// signed), nor can it stand for one sonde sets (`host`, `content-length`).
fn named_checksums(
    headers: &http::HeaderMap,
    trailers: Vec<(String, String)>,
) -> Result<Vec<(String, String)>, BodyError> {
    let mut out = Vec::new();
    for name in header_list(headers, "x-amz-trailer")
        .split(',')
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| chunked::checksum_len(t).is_some())
    {
        if out.iter().any(|(k, _)| *k == name) {
            continue;
        }
        match trailers.iter().find(|(k, _)| *k == name) {
            Some((_, v)) => out.push((name, v.clone())),
            None => {
                return Err(BodyError::framing(format!(
                    "aws-chunked: no trailer {name}"
                )));
            }
        }
    }
    Ok(out)
}

/// Why a request's body is not the one its headers said: S3's error code
/// for it, and the reason.
#[derive(Debug, Clone)]
struct BodyError {
    code: &'static str,
    why: String,
}

impl BodyError {
    /// It was longer than [`whole`] reads.
    fn over_limit(&self) -> bool {
        self.why == OVER_LIMIT
    }

    /// What the program is answered, and its record says.
    fn message(&self) -> String {
        format!("sonde could not read the request body: {}", self.why)
    }

    /// The connection gave no more of it (the program went, or closed it).
    fn cut(e: &dyn std::error::Error) -> BodyError {
        let mut why = e.to_string();
        let mut src = e.source();
        while let Some(s) = src {
            why.push_str(": ");
            why.push_str(&s.to_string());
            src = s.source();
        }
        BodyError {
            code: "IncompleteBody",
            why,
        }
    }

    /// The program sent none of it for the idle limit.
    fn quiet(idle: std::time::Duration) -> BodyError {
        BodyError {
            code: "RequestTimeout",
            why: format!(
                "the program sent no more of it for {} s",
                idle.as_secs_f64()
            ),
        }
    }

    /// Its `aws-chunked` framing does not read.
    fn framing(why: String) -> BodyError {
        BodyError {
            code: "InvalidRequest",
            why,
        }
    }

    /// Its `aws-chunked` framing stops before its end.
    fn unfinished(why: String) -> BodyError {
        BodyError {
            code: "IncompleteBody",
            why,
        }
    }

    /// A payload of `got` bytes that was said to be `declared`
    /// (`x-amz-decoded-content-length`): fewer is a body cut short, more is
    /// not the request that was signed.
    fn length(declared: Option<u64>, got: u64) -> Result<(), BodyError> {
        match declared {
            Some(d) if got < d => Err(BodyError {
                code: "IncompleteBody",
                why: format!(
                    "its payload is {got} bytes, fewer than the {d} x-amz-decoded-content-length said"
                ),
            }),
            Some(d) if got > d => Err(BodyError::longer(d)),
            _ => Ok(()),
        }
    }

    fn longer(declared: u64) -> BodyError {
        BodyError {
            code: "InvalidRequest",
            why: format!(
                "its payload is more than the {declared} bytes x-amz-decoded-content-length said"
            ),
        }
    }
}

/// How `x-amz-content-sha256` says a body is framed: its own word, or
/// `SHA256` for the hash of a body sent whole.
fn framing_word(content_sha: &str) -> &str {
    if content_sha == sigv4::UNSIGNED_PAYLOAD || content_sha.starts_with("STREAMING-") {
        content_sha
    } else {
        "SHA256"
    }
}

/// What becomes of a request's body while it is sent on: whether the
/// program is being waited for, and how the body failed, if it did. The
/// handler reads it when the exchange with the store fails, to tell the
/// program's mistake from the store's.
#[derive(Clone, Default)]
/// Since when the next piece is waited for, why the body failed, the payload
/// of a body that ended as it should, the payload that arrived so far, and
/// how much of it each `aws-chunked` chunk held.
struct Upload(
    Arc<parking_lot::Mutex<UploadState>>,
    /// How long the program was waited for, in ns.
    Arc<std::sync::atomic::AtomicU64>,
);
type UploadState = (
    Option<Instant>,
    Option<BodyError>,
    Option<u64>,
    u64,
    Option<usize>,
);

impl Upload {
    fn wait(&self, waiting: bool) {
        let since = std::mem::replace(&mut self.0.lock().0, waiting.then(Instant::now));
        if let Some(t) = since {
            self.waited_also(t.elapsed());
        }
    }

    /// Whether the next piece of the body is being waited for.
    fn waiting(&self) -> bool {
        self.0.lock().0.is_some()
    }

    /// The program was waited for that long besides (a body read whole).
    fn waited_also(&self, d: std::time::Duration) {
        let ns = u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
        self.1.fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    }

    /// How long the program was waited for, so far, in ms: its body's
    /// pieces to come. The store's time is what is left.
    fn waited_ms(&self) -> f32 {
        let now = self.0.lock().0.map_or(0.0, |t| t.elapsed().as_secs_f64());
        let was = self.1.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6;
        (was + now * 1000.0) as f32
    }

    fn fail(&self, e: BodyError) {
        self.0.lock().1.get_or_insert(e);
    }

    fn failed(&self) -> Option<BodyError> {
        self.0.lock().1.clone()
    }

    /// An aws-chunked body has ended as it should, its payload `n` bytes.
    fn ended(&self, n: u64) {
        self.0.lock().2 = Some(n);
    }

    /// The payload of an aws-chunked body sent on that has ended.
    fn payload(&self) -> Option<u64> {
        self.0.lock().2
    }

    /// The payload each chunk holds, once the first has come.
    fn framed(&self, chunk: Option<usize>) {
        self.0.lock().4 = chunk;
    }

    fn chunk(&self) -> Option<usize> {
        self.0.lock().4
    }

    /// The payload that has arrived so far is `n` bytes.
    fn arrived(&self, n: u64) {
        self.0.lock().3 = n;
    }

    /// The payload that arrived: of a body cut short, what its record says
    /// was sent (39.0: the length it declared).
    fn so_far(&self) -> u64 {
        self.0.lock().3
    }
}

/// How a body sent on as it arrives is read on its way.
enum Framing {
    /// As sent: its `Content-Length` is all it says of itself.
    Plain,
    /// An unsigned `aws-chunked` body, sent as it is: its payload is
    /// measured against the length it said, if it said one.
    Measured {
        decoder: chunked::Decoder,
        declared: Option<u64>,
    },
    /// A signed `aws-chunked` body, decoded ([`Streamed`]): its payload
    /// sent as it is, or framed again with the trailers `named`.
    Decoded {
        decoder: chunked::Decoder,
        declared: u64,
        encoder: Option<chunked::Encoder>,
        named: Vec<(String, usize)>,
    },
}

impl Framing {
    /// The payload read so far, `raw` the bytes that arrived.
    fn payload(&self, raw: u64) -> u64 {
        match self {
            Framing::Plain => raw,
            Framing::Measured { decoder, .. } | Framing::Decoded { decoder, .. } => decoder.decoded,
        }
    }

    /// The payload each chunk holds, of an `aws-chunked` body.
    fn chunk(&self) -> Option<usize> {
        match self {
            Framing::Plain => None,
            Framing::Measured { decoder, .. } | Framing::Decoded { decoder, .. } => decoder.chunk(),
        }
    }

    /// What of `piece` goes on, once it has been read.
    fn take(&mut self, piece: Bytes) -> Result<Bytes, BodyError> {
        match self {
            Framing::Plain => Ok(piece),
            Framing::Measured { decoder, declared } => {
                decoder.measure(&piece).map_err(BodyError::framing)?;
                if let Some(d) = *declared
                    && decoder.decoded > d
                {
                    return Err(BodyError::longer(d));
                }
                Ok(piece)
            }
            Framing::Decoded {
                decoder,
                declared,
                encoder,
                ..
            } => {
                let mut out = Vec::new();
                decoder.feed(&piece, &mut out).map_err(BodyError::framing)?;
                if decoder.decoded > *declared {
                    return Err(BodyError::longer(*declared));
                }
                if let Some(e) = encoder {
                    out = e.push(&out);
                }
                Ok(Bytes::from(out))
            }
        }
    }

    /// The body has ended: whether it ended where it said it would, and
    /// what is still to send (a body framed again: its last chunk and
    /// trailers).
    fn end(&mut self) -> Result<Vec<u8>, BodyError> {
        match self {
            Framing::Plain => Ok(Vec::new()),
            Framing::Measured { decoder, declared } => {
                decoder.finish().map_err(BodyError::unfinished)?;
                BodyError::length(*declared, decoder.decoded)?;
                Ok(Vec::new())
            }
            Framing::Decoded {
                decoder,
                declared,
                encoder,
                named,
            } => {
                decoder.finish().map_err(BodyError::unfinished)?;
                BodyError::length(Some(*declared), decoder.decoded)?;
                let Some(e) = encoder else {
                    return Ok(Vec::new());
                };
                // the trailers named, in their order, each as long as said
                let mut trailers = Vec::new();
                for (name, len) in named.iter() {
                    match decoder.trailers.iter().find(|(k, _)| k == name) {
                        Some((_, v)) if v.len() == *len => trailers.push((name.clone(), v.clone())),
                        _ => {
                            return Err(BodyError::framing(format!(
                                "aws-chunked: no trailer {name} of its length"
                            )));
                        }
                    }
                }
                Ok(e.finish(&trailers))
            }
        }
    }
}

/// The program's body, sent on to the store a piece at a time as it
/// arrives. An `aws-chunked` body is held to the payload length it said:
/// its last piece is kept back until the body has ended as it should, so a
/// body cut short, never ended, or longer than said fails the request
/// before the store has all of it, and no object is made of it. Why it
/// failed is left in `upload`.
fn client_body(
    incoming: Incoming,
    moved: Moved,
    upload: Upload,
    framing: Framing,
) -> reqwest::Body {
    struct At {
        from: http_body_util::BodyDataStream<Incoming>,
        framing: Framing,
        /// The last piece read, not sent yet.
        held: Option<Bytes>,
        done: bool,
        /// The bytes that arrived.
        raw: u64,
    }
    let at = At {
        from: incoming.into_data_stream(),
        framing,
        held: None,
        done: false,
        raw: 0,
    };
    let pieces = futures::stream::unfold(at, move |mut at| {
        let (moved, upload) = (moved.clone(), upload.clone());
        async move {
            if at.done {
                return None;
            }
            let failed = |mut at: At, e: BodyError| {
                at.done = true;
                let io = std::io::Error::new(std::io::ErrorKind::InvalidData, e.why.clone());
                upload.fail(e);
                Some((Err(io), at))
            };
            loop {
                upload.wait(true);
                let next = at.from.next().await;
                upload.wait(false);
                match next {
                    Some(Ok(piece)) => {
                        moved.touch();
                        at.raw += piece.len() as u64;
                        let out = at.framing.take(piece);
                        upload.arrived(at.framing.payload(at.raw));
                        upload.framed(at.framing.chunk());
                        let out = match out {
                            Ok(out) => out,
                            Err(e) => return failed(at, e),
                        };
                        if matches!(at.framing, Framing::Plain) {
                            return Some((Ok(out), at));
                        }
                        if !out.is_empty()
                            && let Some(before) = at.held.replace(out)
                        {
                            return Some((Ok(before), at));
                        }
                    }
                    Some(Err(e)) => return failed(at, BodyError::cut(&e)),
                    None => {
                        let tail = match at.framing.end() {
                            Ok(tail) => tail,
                            Err(e) => return failed(at, e),
                        };
                        if let Framing::Measured { decoder, .. } = &at.framing {
                            upload.ended(decoder.decoded);
                        }
                        at.done = true;
                        let mut last = bytes::BytesMut::from(at.held.take().unwrap_or_default());
                        last.extend_from_slice(&tail);
                        return (!last.is_empty()).then(|| (Ok(last.freeze()), at));
                    }
                }
            }
        }
    });
    reqwest::Body::wrap_stream(pieces)
}

/// A signed `aws-chunked` body sent on as it arrives: its chunks'
/// signatures cannot be made again, so the payload goes unsigned, as it is
/// or, with a trailing checksum, framed again as an unsigned `aws-chunked`
/// body that carries it to the store. Either way the store is told the
/// length first, which the request's headers give.
struct Streamed {
    /// The payload's bytes (`x-amz-decoded-content-length`).
    decoded: u64,
    /// The trailing headers it names (`x-amz-trailer`), with how long each
    /// value is; none: the payload goes as it is.
    trailers: Vec<(String, usize)>,
}

/// The chunks a payload with a trailer is framed in again.
const RECHUNK: usize = 64 << 10;

impl Streamed {
    /// How a request's body is streamed, when it can be: its payload's
    /// length said and not 0 (or a trailer to send), and each trailer one
    /// whose length is known.
    fn of(headers: &http::HeaderMap) -> Option<Streamed> {
        let decoded = header_value(headers, "x-amz-decoded-content-length")
            .parse()
            .ok()?;
        let mut trailers = Vec::new();
        for raw in header_list(headers, "x-amz-trailer").split(',') {
            let t = raw.trim().to_ascii_lowercase();
            if t.is_empty() || trailers.iter().any(|(seen, _)| *seen == t) {
                continue;
            }
            let n = chunked::checksum_len(&t)?;
            trailers.push((t, n));
        }
        // nothing to send: the store, told a length of 0, would never ask
        // for the body, and its framing would go unread (read whole instead)
        if decoded == 0 && trailers.is_empty() {
            return None;
        }
        if !trailers.is_empty() {
            let names: Vec<(usize, usize)> = trailers.iter().map(|(t, n)| (t.len(), *n)).collect();
            chunked::Encoder::checked_len(decoded, RECHUNK as u64, &names)?;
        }
        Some(Streamed { decoded, trailers })
    }

    fn payload_hash(&self) -> &'static str {
        if self.trailers.is_empty() {
            sigv4::UNSIGNED_PAYLOAD
        } else {
            "STREAMING-UNSIGNED-PAYLOAD-TRAILER"
        }
    }

    fn sent_len(&self) -> u64 {
        if self.trailers.is_empty() {
            return self.decoded;
        }
        let names: Vec<(usize, usize)> = self.trailers.iter().map(|(t, n)| (t.len(), *n)).collect();
        chunked::Encoder::len(self.decoded, RECHUNK as u64, &names)
    }

    /// The headers forwarded: without the framing, when there is none.
    fn forward(&self, out: &mut Vec<(String, String)>) {
        if !self.trailers.is_empty() {
            return;
        }
        out.retain(|(k, _)| {
            let k = k.to_ascii_lowercase();
            k != "x-amz-decoded-content-length" && k != "x-amz-trailer"
        });
        for (k, v) in out.iter_mut() {
            if k.eq_ignore_ascii_case("content-encoding") {
                *v = v
                    .split(',')
                    .map(str::trim)
                    .filter(|e| !e.eq_ignore_ascii_case("aws-chunked"))
                    .collect::<Vec<_>>()
                    .join(",");
            }
        }
        out.retain(|(k, v)| !(k.eq_ignore_ascii_case("content-encoding") && v.is_empty()));
    }

    /// The body sent: decoded (and framed again) a piece at a time. A body
    /// that is not aws-chunked, whose payload is not the length said, or
    /// whose trailers are not the ones named, fails the request (the store
    /// has not been told all of it).
    fn body(&self, incoming: Incoming, moved: Moved, upload: Upload) -> reqwest::Body {
        let framing = Framing::Decoded {
            decoder: chunked::Decoder::default(),
            declared: self.decoded,
            encoder: (!self.trailers.is_empty()).then(|| chunked::Encoder::new(RECHUNK)),
            named: self.trailers.clone(),
        };
        client_body(incoming, moved, upload, framing)
    }
}

/// The most of an answer read to be thrown away: past it the connection is
/// dropped instead (the store has acted by then).
const DRAIN_MAX: u64 = 8 << 20;

/// Reads an answer and keeps none of it: each piece is dropped as it
/// comes, and a body past [`DRAIN_MAX`], or one that stops for `idle`, is
/// left unread.
async fn drain(resp: reqwest::Response, idle: std::time::Duration) -> u64 {
    let mut read = 0u64;
    let mut body = resp.bytes_stream();
    while read < DRAIN_MAX {
        match tokio::time::timeout(idle, body.next()).await {
            Ok(Some(Ok(piece))) => read += piece.len() as u64,
            _ => break,
        }
    }
    read
}

/// When a request's body last moved towards the store.
#[derive(Clone)]
struct Moved(Arc<parking_lot::Mutex<Instant>>);

impl Default for Moved {
    fn default() -> Self {
        Moved(Arc::new(parking_lot::Mutex::new(Instant::now())))
    }
}

impl Moved {
    fn touch(&self) {
        *self.0.lock() = Instant::now();
    }

    /// A body read whole, sent in pieces so that its going is seen.
    fn body(&self, data: Bytes) -> reqwest::Body {
        if data.is_empty() {
            return reqwest::Body::from(data);
        }
        let moved = self.clone();
        let pieces = futures::stream::unfold(data, move |mut rest| {
            moved.touch();
            let piece = rest.split_to(rest.len().min(64 << 10));
            futures::future::ready((!piece.is_empty()).then(|| (Ok::<_, Infallible>(piece), rest)))
        });
        reqwest::Body::wrap_stream(pieces)
    }

    /// Returns once nothing has moved for `limit`.
    async fn quiet_for(&self, limit: std::time::Duration) {
        loop {
            let quiet = self.0.lock().elapsed();
            if quiet >= limit {
                return;
            }
            tokio::time::sleep(limit - quiet).await;
        }
    }
}

fn stalled(limit: std::time::Duration) -> String {
    format!(
        "the exchange with the store stopped moving for {} s",
        limit.as_secs_f64()
    )
}

/// A response body that fails when the store sends nothing for `limit`; the
/// time the program takes to read is not the store's.
fn quiet_limited(
    body: impl futures::Stream<Item = reqwest::Result<Bytes>> + Send + 'static,
    limit: std::time::Duration,
) -> impl futures::Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    futures::stream::try_unfold(Box::pin(body), move |mut body| async move {
        match tokio::time::timeout(limit, body.next()).await {
            Ok(Some(Ok(chunk))) => Ok(Some((chunk, body))),
            Ok(Some(Err(e))) => Err(std::io::Error::other(e)),
            Ok(None) => Ok(None),
            Err(_) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                stalled(limit),
            )),
        }
    })
}

/// A record waiting for its response body to go through: logged when the
/// stream is done with, read to its end or dropped early.
struct Pending {
    record: Option<Record>,
    log: Arc<Shared>,
    /// The connection its answer goes out on.
    sending: Arc<Sending>,
    received: Instant,
    fetched: std::time::Duration,
    read: u64,
    /// Why the body ended before its end: the idle limit, or the store's
    /// connection.
    cut: Option<String>,
    /// The cut sonde makes itself (a trial's scenario).
    cutting: Option<Cutting>,
    /// A listing's keys, as its body goes through.
    keys: Option<(reqlog::KeyCounter, reqlog::NameScan)>,
    /// A 2xx that may be an `<Error>` (or a batch's keys not deleted), read
    /// as its body goes through.
    answer: Option<reqlog::AnswerScan>,
    /// The object the request made, once its answer read clean.
    made: Option<MadeOnAnswer>,
    /// The read that named this one's key, and what this one names.
    named_by: Option<Arc<named::Answer>>,
    names: Option<Arc<named::Answer>>,
    /// When the last piece was handed on, until the next is asked for: the
    /// time the program took to take it, and those before it.
    given: Option<Instant>,
    taking: std::time::Duration,
}

/// An object a write made, if its 2xx answer does not say it failed.
struct MadeOnAnswer {
    bucket: String,
    key: String,
    version: Option<String>,
    created: bool,
}

impl MadeOnAnswer {
    fn made(self, made: &Made) {
        made.object(
            &self.bucket,
            &self.key,
            self.version.as_deref(),
            self.created,
        );
    }
}

impl Pending {
    /// The last piece has been taken: how long that was.
    fn taken(&mut self) {
        if let Some(t) = self.given.take() {
            self.taking += t.elapsed();
        }
    }

    fn count(&mut self, piece: &[u8]) {
        self.given = Some(Instant::now());
        self.read += piece.len() as u64;
        if let Some((k, names)) = &mut self.keys {
            k.feed(piece);
            names.feed(piece);
        }
        if let Some(a) = &mut self.answer {
            a.feed(piece);
        }
        if let Some(n) = &self.names {
            n.feed(piece);
        }
    }

    fn cut(&mut self, why: &std::io::Error) {
        self.cut = Some(why.to_string());
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(mut r) = self.record.take() {
            self.taken();
            r.waited.taking = (self.taking.as_secs_f64() * 1000.0) as f32;
            r.latency_ms = self
                .received
                .elapsed()
                .saturating_sub(self.fetched)
                .as_secs_f64()
                * 1000.0;
            // the bytes that went, not the store's length: a program may
            // stop reading on purpose (a file's header, a range it needed),
            // and that is no error
            r.response_bytes = Some(self.read).into();
            // a 200 with fewer bytes is not a clean 200
            if let Some(c) = self.cutting.take() {
                self.cut = None;
                r.rare_mut().transport_error = Some(format!(
                    "sonde cut the response body after {} of {} bytes on purpose (scenario {})",
                    self.read, c.whole, c.name
                ));
            }
            if let Some(why) = self.cut.take() {
                r.rare_mut().transport_error = Some(format!(
                    "the response body was cut after {} byte{}: {why}",
                    self.read,
                    if self.read == 1 { "" } else { "s" }
                ));
            }
            // (a listing cut short listed no number of keys)
            if let Some((k, names)) = self
                .keys
                .take()
                .filter(|_| r.rare().transport_error.is_none())
            {
                let bucket = r.bucket.clone();
                let told = (self.log.told.lock())
                    .headers(bucket.as_deref().unwrap_or(""), &names.finish());
                let l = r.lists_mut();
                l.response_headers.extend(k.headers());
                l.response_headers.extend(told);
            }
            // what the body said of the request, read whole: an answer cut
            // short says nothing, and made nothing sonde can tell
            if r.rare().transport_error.is_none() {
                let answered = self.answer.take().map(reqlog::AnswerScan::finish);
                let failed = answered.as_ref().is_some_and(|a| a.error.is_some());
                if let Some(a) = answered {
                    a.mark(&mut r);
                }
                if let Some(m) = self.made.take().filter(|_| !failed) {
                    m.made(&self.log.cfg.made);
                }
            }
            if let Some(id) = self.named_by.take().and_then(|a| a.id()) {
                r.lists_mut()
                    .response_headers
                    .push(Header::new(reqlog::NAMED_HEADER, id.to_string()));
            }
            let mut unheard = (self.read <= Sending::SMALL).then(|| reqlog::Unheard::of(&r));
            let id = self.log.log.push(r);
            if let Some(mut u) = unheard.take() {
                u.id = id;
                *self.sending.waits.lock() = Some((u, Instant::now()));
            }
            if let Some(n) = self.names.take() {
                n.logged(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// The `proxy_admit` fuzz target's seeds (fuzz/seeds.sh writes the same),
    /// and every cut and one-byte change of them: never a panic (41.0, D-6;
    /// what cargo-fuzz finds weekly, a few thousand inputs on every test run).
    const ADMIT_SEEDS: &[&str] = &[
        "\u{0}127.0.0.1:9000\nGET\n/lake/t/a?versionId=1\nauthorization: AWS4-HMAC-SHA256 Credential=SONDE0123456789ABCDEF/20310206/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-date, Signature=abc\nx-amz-date: 20310206T000038Z\nx-amz-content-sha256: UNSIGNED-PAYLOAD",
        "\u{0}lake.localhost:9000\nGET\n/t/a?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=SONDE0123456789ABCDEF%2F20310206%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20310206T000038Z&X-Amz-Expires=900&X-Amz-SignedHeaders=host&X-Amz-Signature=abc",
        "\u{1}evil.example\nPUT\n/lake/t/b?AWSAccessKeyId=SONDE0123456789ABCDEF&Expires=1999999999&Signature=abc\nx-amz-rename-source: /lake/t/a",
        "\u{0}[::1]:9000\nPUT\n/lake/t/b\nauthorization: AWS SONDE0123456789ABCDEF:abc\ndate: Thu, 06 Feb 2031 00:00:38 GMT\nx-amz-rename-source: %2Flake%2Ft%2Fa",
    ];

    #[test]
    fn a_requests_checks_never_panic_on_its_seeds_cut_or_changed() {
        for seed in ADMIT_SEEDS {
            let b = seed.as_bytes();
            for i in 0..=b.len() {
                check_request_bytes(&b[..i]);
            }
            for i in 1..b.len() {
                for x in [0u8, b'\n', b'%', b':', b'/', 0xff] {
                    let mut c = b.to_vec();
                    c[i] = x;
                    check_request_bytes(&c);
                }
            }
        }
    }

    use super::*;

    /// 34.5.0 gave this machine's own programs 10 s to get through TLS's
    /// handshake, too: the limit is for other machines (`--allow-remote`).
    #[test]
    fn only_another_machine_is_held_to_the_handshakes_time() {
        let local = ProxyConfig::default();
        assert_eq!(handshake_within(&local), std::time::Duration::MAX);
        let remote = ProxyConfig {
            allow_remote: true,
            ..Default::default()
        };
        assert_eq!(handshake_within(&remote), HANDSHAKE);
    }

    /// A key that is not text and the key of text its record reads as are
    /// told apart: the path says which it is, and a record that could be
    /// either proves neither made.
    #[test]
    fn a_key_of_bytes_is_not_the_text_its_record_reads_as() {
        assert!(!text_key("%FF") && !text_key("a/caf%E9"));
        assert!(text_key("%25FF") && text_key("%E6%97%A5") && text_key("a+b"));
        assert_eq!(decode_key("%FF"), decode_key("%25FF"));
        assert!(may_be_bytes("%FF") && may_be_bytes("caf%E9"));
        assert!(
            !may_be_bytes("100%")
                && !may_be_bytes("%25")
                && !may_be_bytes("%ff")
                && !may_be_bytes("%7F")
        );
        let mut create = Record {
            method: "PUT".into(),
            kind: "PutObject".into(),
            bucket: Some("data".into()),
            status: Some(200),
            ..Default::default()
        };
        create
            .lists_mut()
            .request_headers
            .push(Header::new("If-None-Match", "*"));
        let of = |key: &str| {
            let mut r = create.clone();
            r.key = Some(key.into());
            Made::of(&[r]).may_remove("DeleteObject", Some("data"), Some(key), &[], None)
        };
        assert!(of("tmp/a") && of("100%"));
        // with no path kept, a record's `%FF` is neither
        assert!(!of("%FF") && !of("caf%E9"));
        // with its path, as live no-delete reads it: `%25FF` is the text
        // `%FF`, made; `%FF` is no text, never made
        let sent = |path: &str, key: &str| {
            let mut r = create.clone();
            r.key = Some(key.into());
            r.rare_mut().url = format!("http://s3.example:9000{path}?x-id=PutObject");
            Made::of(&[r]).may_remove("DeleteObject", Some("data"), Some(key), &[], None)
        };
        assert!(sent("/data/%25FF", "%FF") && sent("/data/caf%25E9", "caf%E9"));
        assert!(!sent("/data/%FF", "%FF") && !sent("/data/caf%E9", "caf%E9"));
        assert!(sent("/data/tmp/a", "tmp/a"));
        assert_eq!(url_path("http://h/b/k?q=1"), Some("/b/k"));
        assert_eq!(url_path(""), None);
        assert_eq!(url_path("http://h?x=/b/k"), None);
        assert_eq!(url_path("http://h#/b"), None);
        assert_eq!(url_path("http://h/b/k#f/g"), Some("/b/k"));
    }
    #[test]
    fn an_injected_error_is_escaped_as_a_refusal_is() {
        use http_body_util::BodyExt;
        let body = |r: Response<Out>| {
            let b = futures::executor::block_on(r.into_body().collect()).unwrap();
            String::from_utf8(b.to_bytes().to_vec()).unwrap()
        };
        let f = body(fault_error(503, "A<b>&", "m</Message><x>", "s"));
        assert!(
            f.contains("<Code>A&lt;b&gt;&amp;</Code><Message>m&lt;/Message&gt;&lt;x&gt;</Message>"),
            "{f}"
        );
    }

    #[test]
    fn a_bucket_elsewhere_is_reached_in_its_region() {
        let url = |u: &str| reqwest::Url::parse(u).unwrap();
        let moved = |u: &str, to: &str| in_region(&url(u), "us-east-1", to).to_string();
        assert_eq!(
            moved("https://s3.us-east-1.amazonaws.com/", "eu-west-1"),
            "https://s3.eu-west-1.amazonaws.com/"
        );
        assert_eq!(
            moved("https://s3.amazonaws.com", "ap-south-1"),
            "https://s3.ap-south-1.amazonaws.com/"
        );
        assert_eq!(
            moved("https://s3.dualstack.us-east-1.amazonaws.com", "eu-west-1"),
            "https://s3.dualstack.eu-west-1.amazonaws.com/"
        );
        // another store is its own endpoint, whatever the region
        assert_eq!(
            moved("http://127.0.0.1:9000", "eu-west-1"),
            "http://127.0.0.1:9000/"
        );
        assert_eq!(
            moved("https://s3.us-east-1.amazonaws.com", "us-east-1"),
            "https://s3.us-east-1.amazonaws.com/"
        );
        let mut h = http::HeaderMap::new();
        h.insert("x-amz-bucket-region", "eu-west-1".parse().unwrap());
        assert_eq!(
            bucket_region(301, &h, "us-east-1").as_deref(),
            Some("eu-west-1")
        );
        assert_eq!(
            bucket_region(400, &h, "us-east-1").as_deref(),
            Some("eu-west-1")
        );
        // the region it was signed for, or an answer that is no redirect
        assert_eq!(bucket_region(301, &h, "eu-west-1"), None);
        assert_eq!(bucket_region(200, &h, "us-east-1"), None);
        assert_eq!(
            bucket_region(301, &http::HeaderMap::new(), "us-east-1"),
            None
        );
        // anything but a region's name is not taken
        for bad in ["eu-west-1;id", "EU-WEST-1", "eu west", "", &"a".repeat(41)] {
            h.insert("x-amz-bucket-region", bad.parse().unwrap());
            assert_eq!(bucket_region(301, &h, "us-east-1"), None, "{bad}");
        }
    }

    #[test]
    fn targets() {
        assert_eq!(parse_target("127.0.0.1:9000", "/"), (None, None));
        assert_eq!(
            parse_target("127.0.0.1:9000", "/b/"),
            (Some("b".into()), None)
        );
        assert_eq!(
            parse_target("127.0.0.1:9000", "/b/a%20b/c+d"),
            (Some("b".into()), Some("a b/c+d".into()))
        );
        assert_eq!(
            parse_target("data.localhost:9000", "/x/y"),
            (Some("data".into()), Some("x/y".into()))
        );
        assert_eq!(
            parse_target("data.localhost:9000", "/"),
            (Some("data".into()), None)
        );
        // as admit reads a host: any case, a final dot
        for host in ["mybucket.LOCALHOST:9000", "mybucket.localhost.:9000"] {
            assert_eq!(
                parse_target(host, "/key"),
                (Some("mybucket".into()), Some("key".into())),
                "{host}"
            );
            assert!(!empty_first_segment(host, "//key"), "{host}");
        }
    }

    /// The key a path names, and the key as it goes on: `%2F` is a slash of
    /// the key and stays `%2F` on the wire; bytes that are no UTF-8 name no
    /// other key (33.0: `%FF` was read as U+FFFD, and sent on as that).
    #[test]
    fn a_key_is_read_from_its_path_and_kept_as_written() {
        for (host, path, key, raw) in [
            ("127.0.0.1:9000", "/b/a%2Fb", "a/b", "a%2Fb"),
            ("127.0.0.1:9000", "/b/%FF%fe", "%FF%FE", "%FF%fe"),
            (
                "127.0.0.1:9000",
                "/b/caf%C3%A9%E9",
                "café%E9",
                "caf%C3%A9%E9",
            ),
            ("127.0.0.1:9000", "/b/100%25+x", "100%+x", "100%25+x"),
            ("127.0.0.1:9000", "/b//a//", "/a//", "/a//"),
            ("data.localhost:9000", "//a/../b", "/a/../b", "/a/../b"),
        ] {
            let (_, k) = parse_target(host, path);
            assert_eq!(k.as_deref(), Some(key), "{path}");
            assert_eq!(raw_key(host, path), Some(raw), "{path}");
        }
        assert_eq!(raw_key("127.0.0.1:9000", "/b/"), None);
        assert_eq!(raw_key("127.0.0.1:9000", "/b"), None);
        assert_eq!(raw_key("data.localhost", "/"), None);
    }

    #[test]
    fn queries() {
        assert_eq!(
            parse_query(Some("list-type=2&prefix=a%2Fb+c&uploads")),
            vec![
                ("list-type".into(), "2".into()),
                ("prefix".into(), "a/b+c".into()),
                ("uploads".into(), String::new()),
            ]
        );
        assert!(parse_query(None).is_empty());
    }

    #[test]
    fn policies() {
        assert_eq!(Policy::Allow.refuses("DELETE", "DeleteObject", &[]), None);
        assert_eq!(
            Policy::NoDelete.refuses("DELETE", "DeleteObject", &[]),
            Some("no-delete")
        );
        assert_eq!(Policy::NoDelete.refuses("PUT", "PutObject", &[]), None);
        assert_eq!(
            Policy::ReadOnly.refuses("PUT", "PutObject", &[]),
            Some("read-only")
        );
        assert_eq!(Policy::ReadOnly.refuses("GET", "GetObject", &[]), None);
        // a rename takes its source away; re-encrypting keeps every byte
        assert_eq!(
            Policy::NoDelete.refuses("PUT", "RenameObject", &[]),
            Some("no-delete")
        );
        assert!(!Made::default().may_remove("RenameObject", Some("b"), Some("k"), &[], None));
        assert_eq!(
            Policy::NoDelete.refuses("PUT", "UpdateObjectEncryption", &[]),
            None
        );
        assert_eq!(
            Policy::ReadOnly.refuses("PUT", "UpdateObjectEncryption", &[]),
            Some("read-only")
        );
    }

    #[test]
    fn no_delete_goes_by_the_method_whatever_the_request_is_named() {
        let q = |k: &str| vec![(k.to_string(), String::new())];
        let no = Policy::NoDelete;
        assert_eq!(no.refuses("DELETE", "Unknown", &[]), Some("no-delete"));
        assert_eq!(
            no.refuses("POST", "Unknown", &q("delete")),
            Some("no-delete")
        );
        assert_eq!(
            no.refuses("PUT", "Unknown", &q("lifecycle")),
            Some("no-delete")
        );
        // a write the proxy cannot name may be anything
        assert_eq!(no.refuses("POST", "Unknown", &[]), Some("no-delete"));
        assert_eq!(no.refuses("GET", "Unknown", &[]), None);
        assert_eq!(no.refuses("HEAD", "Unknown", &[]), None);
        assert_eq!(no.refuses("POST", "CreateMultipartUpload", &[]), None);
        assert_eq!(Policy::Allow.refuses("DELETE", "Unknown", &[]), None);
    }

    #[test]
    fn a_path_that_starts_with_an_empty_segment_names_no_bucket() {
        assert!(empty_first_segment("127.0.0.1:9000", "//bucket/key"));
        assert!(empty_first_segment("localhost", "//"));
        assert!(!empty_first_segment("127.0.0.1:9000", "/bucket//key"));
        assert!(!empty_first_segment("127.0.0.1:9000", "/"));
        // virtual-hosted: the key itself starts with a slash
        assert!(!empty_first_segment("data.localhost:9000", "//key"));
    }

    #[test]
    fn a_dot_segment_in_the_buckets_place_is_refused_and_in_a_key_is_a_key() {
        let at = |path: &str| {
            let (b, _) = parse_target("127.0.0.1:9000", path);
            dot_bucket(b.as_deref())
        };
        // the bucket's place: the store would be asked for a listing of `demo`
        assert!(at("/%2e%2e/demo") && at("/../demo") && at("/./demo/k"));
        assert!(at("/..") && at("/%2E"));
        // a key's own: forwarded as sent
        assert!(!at("/b/a/../k") && !at("/b/./k") && !at("/b/k/%2e%2e"));
        assert!(!at("/b/k") && !at("/b/.hidden") && !at("/.b/k"));
        let (b, k) = parse_target("127.0.0.1:9000", "/b/a/%2E%2E/k");
        assert_eq!((b.as_deref(), k.as_deref()), (Some("b"), Some("a/../k")));
        // virtual-hosted: the path is all key
        let (b, k) = parse_target("data.localhost:9000", "/../k");
        assert!(!dot_bucket(b.as_deref()));
        assert_eq!(k.as_deref(), Some("../k"));
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    /// An answer that waited for room and then went did reach the program
    /// (Windows makes a connection's room larger as it goes); one still
    /// waiting as its connection closes did not.
    #[tokio::test]
    async fn an_answer_that_went_late_is_not_said_lost() {
        use tokio::io::AsyncWriteExt;
        let log = RequestLog::default();
        let id = log.push(Record::default());
        let sending = Arc::new(Sending {
            waits: Default::default(),
            log: log.clone(),
            continues: Default::default(),
        });
        let wait = || {
            let mut what = reqlog::Unheard::of(&log.get(id).unwrap());
            what.id = id;
            let long_ago = Instant::now() - 2 * Sending::LONG;
            *sending.waits.lock() = Some((what, long_ago));
        };
        let said = || log.get(id).unwrap().rare().transport_error.is_some();
        let mut told = Told {
            io: tokio::io::sink(),
            sending: sending.clone(),
            flushed: true,
            first: &[],
        };
        wait();
        told.flush().await.unwrap();
        assert!(!said(), "it went");
        drop(told);
        assert!(!said(), "and nothing waits as the connection closes");
        let told = Told {
            io: tokio::io::sink(),
            sending: sending.clone(),
            flushed: true,
            first: &[],
        };
        wait();
        drop(told);
        assert!(said());
    }

    #[test]
    fn a_body_takes_its_size_from_the_budget_and_an_unsized_one_the_most() {
        let cfg = ProxyConfig::default();
        assert_eq!(buffer_share(&cfg, Some(10)), 1);
        assert_eq!(buffer_share(&cfg, Some(5 << 20)), 5);
        assert_eq!(buffer_share(&cfg, None), 1024);
        // never more than one body may take, nor than the whole budget
        assert_eq!(buffer_share(&cfg, Some(8 << 30)), 1024);
        let small = ProxyConfig {
            max_buffered_total: 100 << 20,
            ..ProxyConfig::default()
        };
        assert_eq!(buffer_share(&small, None), 100);
    }

    /// A rename's source in its bucket, as `/bucket/key` or the key alone.
    #[test]
    fn a_renames_source_is_its_key_in_its_bucket() {
        assert_eq!(
            rename_source("/b/etl/x", Some("b")).as_deref(),
            Some("etl/x")
        );
        assert_eq!(rename_source("etl/x", Some("b")).as_deref(), Some("etl/x"));
        assert_eq!(rename_source("/b/a%20b", Some("b")).as_deref(), Some("a b"));
        assert_eq!(rename_source("", Some("b")), None);
    }

    /// A body read whole is read no further than its share: by its length
    /// on the wire, else by what it said its payload is with room for its
    /// framing, never past the most (34.4.1 took 1 MiB of the budget for a
    /// body that said 1 byte, and read up to 1 GiB of it).
    #[test]
    fn a_body_is_read_no_further_than_its_share() {
        let cfg = ProxyConfig::default();
        assert_eq!(reserve(&cfg, Some(300), Some(1)), 300);
        assert_eq!(reserve(&cfg, None, Some(1)), 1 + (64 << 10));
        assert_eq!(reserve(&cfg, None, Some(16 << 20)), (17 << 20) + (64 << 10));
        assert_eq!(reserve(&cfg, None, None), cfg.max_buffer);
        assert_eq!(reserve(&cfg, Some(u64::MAX), None), cfg.max_buffer);
        assert_eq!(
            buffer_share(&cfg, Some(reserve(&cfg, None, Some(1)) as u64)),
            1
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_proxy_may_hold_as_many_files_as_the_system_lets_it() {
        use rustix::process::{Resource, getrlimit, setrlimit};
        let mut lim = getrlimit(Resource::Nofile);
        let Some(max) = lim.maximum.filter(|m| *m > 512) else {
            return;
        };
        lim.current = Some(512);
        setrlimit(Resource::Nofile, lim).unwrap();
        raise_open_files();
        assert_eq!(getrlimit(Resource::Nofile).current, Some(max));
    }

    /// `?acl&renameObject` on an object the run made is named PutObjectAcl,
    /// but the store may rename it: never excused as the run's own write.
    #[test]
    fn several_subresources_are_never_the_runs_own() {
        let m = Made::default();
        m.object("b", "k", None, true);
        let q = |names: &[&str]| -> Vec<(String, String)> {
            names
                .iter()
                .map(|n| (n.to_string(), String::new()))
                .collect()
        };
        assert!(m.may_remove("PutObjectAcl", Some("b"), Some("k"), &q(&["acl"]), None));
        assert_eq!(
            Policy::NoDelete.refuses("PUT", "PutObjectAcl", &q(&["acl", "renameObject"])),
            Some("no-delete")
        );
        assert!(!m.may_remove(
            "PutObjectAcl",
            Some("b"),
            Some("k"),
            &q(&["acl", "renameObject"]),
            None
        ));
        assert!(!m.may_remove(
            "DeleteObject",
            Some("b"),
            Some("k"),
            &q(&["tagging", "legal-hold"]),
            None
        ));
    }

    #[test]
    fn a_trials_place_is_its_own_to_a_words_end() {
        let m = Made::default();
        m.own_place("tclean");
        m.own_place("b/etl-slowdown");
        let removes = |b: &str, k: &str| m.may_remove("DeleteObject", Some(b), Some(k), &[], None);
        assert!(removes("data", "tclean/x") && removes("data", "tclean"));
        assert!(!removes("data", "tcleanup/x"));
        assert!(removes("b", "etl-slowdown/k") && !removes("c", "etl-slowdown/k"));
        m.object("data", "tmp/part", None, true);
        assert!(removes("data", "tmp/part") && !removes("data", "tmp/other"));
    }

    /// A batch of deletes the store reads one way and the guard another
    /// is not the recording's: it is refused, never forwarded.
    #[test]
    fn a_batch_is_the_recordings_only_as_an_xml_reader_reads_it() {
        let m = Made::default();
        m.object("b", "mine", None, true);
        m.object("b", "a&b", None, true);
        let removes = |doc: &str| m.may_remove("DeleteObjects", Some("b"), None, &[], Some(doc));
        let ns = r#"xmlns="http://s3.amazonaws.com/doc/2006-03-01/""#;
        // what clients send
        assert!(removes("<Delete><Object><Key>mine</Key></Object></Delete>"));
        assert!(removes(&format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Delete {ns}>\n  \
             <Object>\n    <Key>mine</Key>\n  </Object>\n  <Object><Key>a&amp;b</Key>\
             <ETag>\"x\"</ETag></Object>\n  <Quiet>true</Quiet>\n</Delete>\n"
        )));
        assert!(removes(
            "<Delete><Object><Key>&#109;ine</Key></Object></Delete>"
        ));
        // an object the old reader did not see, or a second key in one
        for doc in [
            "<Delete><Object><Key>mine</Key></Object><Object ><Key>victim</Key></Object></Delete>",
            "<Delete><Object><Key>mine</Key></Object><Object\n><Key>victim</Key></Object></Delete>",
            "<Delete><Object><Key>mine</Key><Key>victim</Key></Object></Delete>",
            "<Delete><Object><Key>mine</Key></Object><s3:Object xmlns:s3=\"http://s3.amazonaws.com/doc/2006-03-01/\"><s3:Key>victim</s3:Key></s3:Object></Delete>",
            "<s3:Delete xmlns:s3=\"http://s3.amazonaws.com/doc/2006-03-01/\"><s3:Object><s3:Key>mine</s3:Key></s3:Object></s3:Delete>",
            "<Delete><Object><Key><![CDATA[mine]]></Key></Object></Delete>",
            "<Delete><Object><Key>mi<!-- -->ne</Key></Object></Delete>",
            "<Delete><!-- <Object><Key>mine</Key></Object> --><Object><Key>victim</Key></Object></Delete>",
            "<!DOCTYPE d [<!ENTITY m \"mine\">]><Delete><Object><Key>&m;</Key></Object></Delete>",
            "<Delete><Object><Key>mine</Key><Extra>victim</Extra></Object></Delete>",
            "<Delete><Object><Key>mine</Key></Object><Key>victim</Key></Delete>",
            "<Delete><Object><Key>mine</Key></Object>victim</Delete>",
            "<Delete><Object a=\"1\"><Key>mine</Key></Object></Delete>",
            "<Delete xmlns=\"urn:other\"><Object><Key>mine</Key></Object></Delete>",
            "<Delete><Object><Key>mine</Key></Object></Delete><Delete><Object><Key>victim</Key></Object></Delete>",
            "<Delete><Object><Key>mine</Key></Object>",
            "<Delete><Object><Key>mine</Key></Object></Delete><Object><Key>victim</Key></Object>",
            "<Delete><Object><Key>mine</Key></Objet></Delete>",
            "<Delete><Object><VersionId>1</VersionId></Object></Delete>",
            "<Delete></Delete>",
            "",
        ] {
            assert!(!removes(doc), "{doc}");
        }
    }
}
