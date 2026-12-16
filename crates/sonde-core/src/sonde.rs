use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::RwLock;
use reqlog::RequestLog;
use s3raw::{Addressing, ClientConfig, S3Client, S3Error};
use serde::{Deserialize, Serialize};

use crate::config::{Config, CredentialSource, EndpointConfig, Settings};
use crate::credentials::ini::AwsFiles;
use crate::guard::Guard;
use crate::jobs::JobManager;
use crate::paths::Paths;
use crate::vendor::Vendor;

/// What the UI may know about an endpoint: never its credentials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointView {
    pub id: String,
    pub name: String,
    pub url: String,
    pub region: String,
    pub path_style: bool,
    pub vendor: String,
    pub vendor_label: String,
    pub has_ca: bool,
    /// The CA bundle's path (a path, never a secret): an edit keeps it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ca_file: Option<String>,
    /// How credentials are obtained (`profile dev`, `instance role`), not what they are.
    pub credentials: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials_text: Vec<crate::Phrase>,
    pub buckets: Vec<String>,
}

impl From<&EndpointConfig> for EndpointView {
    fn from(e: &EndpointConfig) -> Self {
        EndpointView {
            id: e.id.clone(),
            name: e.name.clone(),
            url: reqlog::redact::redact_url(&e.url),
            region: e.region.clone(),
            path_style: e.path_style,
            vendor: e.vendor.id().into(),
            vendor_label: e.vendor.label().into(),
            has_ca: e.ca_file.is_some(),
            ca_file: e.ca_file.as_ref().map(|p| p.to_string_lossy().into_owned()),
            credentials: e.credentials.describe(),
            credentials_text: vec![e.credentials.describe_text()],
            buckets: e.buckets.clone(),
        }
    }
}

/// The result of a connectivity test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectivityReport {
    pub endpoint: String,
    pub ok: bool,
    pub latency_ms: f64,
    pub credentials_source: Option<String>,
    pub bucket_count: Option<usize>,
    pub owner: Option<String>,
    pub identity: Option<s3raw::xml::CallerIdentity>,
    /// Why there is no identity (not supported by the vendor, or an error).
    pub identity_note: Option<String>,
    pub error: Option<S3Error>,
    pub server: Option<String>,
    /// What failed, when the test did, each with its own next step (39.0):
    /// `credentials` (none found on this machine), `unreachable` (nothing
    /// answered), `keysRefused` (the store refused the keys), `other`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

impl ConnectivityReport {
    /// [`ConnectivityReport::failure`] of a test that failed with `e`:
    /// `unreachable` only when nothing answered (a CA file with no
    /// certificate is the endpoint's setting: `other`).
    pub fn failure_of(e: &S3Error) -> &'static str {
        match e {
            e if e.kind == s3raw::ErrorKind::Credentials => "credentials",
            e if e.kind == s3raw::ErrorKind::Transport => "unreachable",
            e if refuses_keys(e) => "keysRefused",
            _ => "other",
        }
    }
}

/// Whether a store's answer refuses the keys a request was signed with:
/// one of the codes for keys it does not take (as sonde-analysis's
/// `depth::KEYS_REFUSED`). AccessDenied, or a 403 alone, is keys taken and
/// refused this request (a user allowed one bucket, not the list).
pub fn refuses_keys(e: &S3Error) -> bool {
    e.code.as_deref().is_some_and(|c| {
        [
            "InvalidAccessKeyId",
            "SignatureDoesNotMatch",
            "ExpiredToken",
            "InvalidToken",
        ]
        .contains(&c)
    })
}

struct State {
    /// What `config.toml` holds (or will, at the next save).
    base: Config,
    /// The file as last read or written: a save that finds it changed
    /// starts from the file. `None` when it was never read.
    disk: Option<Config>,
    /// Endpoints of this process only. One with a configured id hides the
    /// configured endpoint, which stays in `base` and in every save.
    transient: Vec<EndpointConfig>,
    /// Why the file did not load. Nothing is saved while it stands.
    error: Option<String>,
    /// `base` with the transient endpoints: what runs.
    effective: Config,
}

impl State {
    fn refresh(&mut self) {
        let mut c = self.base.clone();
        for t in &self.transient {
            match c.endpoints.iter_mut().find(|e| e.id == t.id) {
                Some(e) => *e = t.clone(),
                None => c.endpoints.push(t.clone()),
            }
        }
        self.effective = c;
    }
}

pub struct Sonde {
    paths: Paths,
    state: RwLock<State>,
    /// One save at a time in this process (the lock file covers the others).
    saving: parking_lot::Mutex<()>,
    log: RequestLog,
    jobs: JobManager,
    guard: Guard,
    clients: RwLock<HashMap<String, S3Client>>,
    /// Bumped whenever `clients` is cleared or an entry removed so an
    /// in-flight `build_client` never caches a stale client.
    clients_gen: std::sync::atomic::AtomicU64,
}

impl Sonde {
    /// Loads the configuration from `paths` (an empty one if there is none).
    pub fn open(paths: Paths) -> Result<Arc<Sonde>, String> {
        let config = Config::load(&paths.config_file())?;
        Ok(Self::build(paths, config.clone(), Some(config), None))
    }

    /// As [`Self::open`], but a file that does not load is kept: the
    /// sonde starts empty, [`Self::config_error`] says why, and nothing is
    /// saved until [`Self::reload_config`] reads the file.
    pub fn open_lenient(paths: Paths) -> Arc<Sonde> {
        match Config::load(&paths.config_file()) {
            Ok(c) => Self::build(paths, c.clone(), Some(c), None),
            Err(e) => Self::build(paths, Config::default(), None, Some(e)),
        }
    }

    pub fn with_config(paths: Paths, config: Config) -> Arc<Sonde> {
        Self::build(paths, config, None, None)
    }

    fn build(
        paths: Paths,
        config: Config,
        disk: Option<Config>,
        error: Option<String>,
    ) -> Arc<Sonde> {
        let log = RequestLog::new(reqlog::DEFAULT_CAPACITY);
        let guard = Guard::new(paths.audit_log());
        Arc::new(Sonde {
            paths,
            state: RwLock::new(State {
                effective: config.clone(),
                base: config,
                disk,
                transient: Vec::new(),
                error,
            }),
            saving: Default::default(),
            log,
            jobs: JobManager::new(),
            guard,
            clients: RwLock::new(HashMap::new()),
            clients_gen: std::sync::atomic::AtomicU64::new(0),
        })
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }
    pub fn log(&self) -> &RequestLog {
        &self.log
    }
    pub fn jobs(&self) -> &JobManager {
        &self.jobs
    }
    pub fn guard(&self) -> &Guard {
        &self.guard
    }
    pub fn settings(&self) -> Settings {
        self.state.read().effective.settings.clone()
    }
    pub fn config(&self) -> Config {
        self.state.read().effective.clone()
    }

    /// Why `config.toml` did not load, if it did not.
    pub fn config_error(&self) -> Option<String> {
        self.state.read().error.clone()
    }

    /// Reads `config.toml` again: after the file was fixed, or to pick up
    /// edits made outside. An error is kept (and returned).
    pub fn reload_config(&self) -> Result<(), String> {
        let _one = self.saving.lock();
        let loaded = Config::load(&self.paths.config_file());
        {
            let mut st = self.state.write();
            match loaded {
                Ok(c) => {
                    st.base = c.clone();
                    st.disk = Some(c);
                    st.error = None;
                    st.refresh();
                }
                Err(e) => {
                    // a file that loaded before stays in use, unsaved
                    st.error = Some(e.clone());
                    return Err(e);
                }
            }
        }
        self.clear_clients();
        Ok(())
    }

    fn clear_clients(&self) {
        let mut c = self.clients.write();
        c.clear();
        self.clients_gen
            .fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    fn remove_client(&self, id: &str) {
        let mut c = self.clients.write();
        c.remove(id);
        self.clients_gen
            .fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    /// Applies `change` to the configuration and writes it. The file is
    /// read first: one that changed since it was last read is what the
    /// change applies to (edits made outside are kept), and one that does
    /// not load is left as it is.
    fn save_with(
        &self,
        change: impl FnOnce(&mut Config) -> Result<(), String>,
    ) -> Result<(), String> {
        let _one = self.saving.lock();
        if let Some(e) = self.config_error() {
            return Err(not_loaded(&e));
        }
        let file = self.paths.config_file();
        let _lock = crate::config::lock(&file);
        let current = Config::load(&file).map_err(|e| {
            format!("{e}: the file no longer loads, so nothing was saved; fix it and reload")
        })?;
        let (known, mut next) = {
            let st = self.state.read();
            (st.disk.clone(), st.base.clone())
        };
        let outside = known.is_some_and(|k| k != current);
        if outside {
            next = current;
        }
        change(&mut next)?;
        next.validate()?;
        next.save(&file)?;
        {
            let mut st = self.state.write();
            st.base = next.clone();
            st.disk = Some(next);
            st.refresh();
        }
        // an edit made outside may have changed any endpoint: no client
        // made from the old file is kept
        if outside {
            self.clear_clients();
        }
        Ok(())
    }

    /// Saves the settings that differ from the current ones (and only
    /// those: the rest keep what the file says).
    pub fn set_settings(&self, settings: Settings) -> Result<(), String> {
        let old = self.state.read().effective.settings.clone();
        let obj = |s: &Settings| match serde_json::to_value(s) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            _ => Err("settings: not an object".to_string()),
        };
        let (was, now) = (obj(&old)?, obj(&settings)?);
        let changed: Vec<(String, serde_json::Value)> = now
            .into_iter()
            .filter(|(k, v)| was.get(k) != Some(v))
            .collect();
        self.save_with(|c| {
            let mut m = obj(&c.settings)?;
            m.extend(changed);
            c.settings = serde_json::from_value(serde_json::Value::Object(m))
                .map_err(|e| format!("settings: {e}"))?;
            Ok(())
        })
    }

    pub fn endpoints(&self) -> Vec<EndpointView> {
        self.state
            .read()
            .effective
            .endpoints
            .iter()
            .map(EndpointView::from)
            .collect()
    }

    /// The prices of a run on `endpoint`: its requests (writes, reads,
    /// lists when other than a write), its bytes out and the storage it
    /// leaves. The settings', unless they are still S3 Standard's and the
    /// endpoint's vendor charges otherwise (R2, B2, Wasabi, GCS, OSS, a store
    /// of one's own), each of requests and bytes out on its own. Whether
    /// bytes out leave the region is the endpoint's `egress`. Every view
    /// prices this way.
    pub fn prices_for(&self, endpoint: &str) -> crate::config::RunPrices {
        let p = self.settings().prices;
        let standard = crate::config::Prices::default();
        let untouched = p.per_1000_writes == standard.per_1000_writes
            && p.per_1000_reads == standard.per_1000_reads
            && p.currency == standard.currency;
        let e = self.endpoint_config(endpoint);
        let vendor = e.as_ref().map(|e| e.vendor);
        let (w, r, l) = match vendor
            .and_then(|v| v.request_prices())
            .filter(|_| untouched)
        {
            Some(own) => own,
            None => (p.per_1000_writes, p.per_1000_reads, None),
        };
        let per_gib_out = vendor
            .and_then(|v| v.transfer_price())
            .filter(|_| p.per_gib_out == standard.per_gib_out && p.currency == standard.currency)
            .unwrap_or(p.per_gib_out);
        crate::config::RunPrices {
            per_1000_writes: w,
            per_1000_reads: r,
            per_1000_lists: l,
            per_gib_out,
            egress: e.and_then(|e| e.egress),
            per_gib_month: self.storage_price_for(endpoint, Some("STANDARD")),
            currency: p.currency,
        }
    }

    /// What a GB stored a month in storage `class` costs on `endpoint`:
    /// the vendor's own for its plain storage ([`crate::vendor::Vendor::storage_price`]),
    /// and a self-hosted store's (none) for every class, while the
    /// settings' are S3 Standard's; else the settings'. A run's leftovers,
    /// a bucket's use and its unfinished uploads are priced so.
    pub fn storage_price_for(&self, endpoint: &str, class: Option<&str>) -> f64 {
        let p = self.settings().prices;
        let standard = crate::config::Prices::default();
        let plain = class.is_none_or(|c| c.eq_ignore_ascii_case("STANDARD"));
        self.endpoint_config(endpoint)
            .and_then(|e| e.vendor.storage_price())
            .filter(|&v| {
                (plain || v == 0.0)
                    && p.per_gib_month(Some("STANDARD")) == standard.per_gib_month(Some("STANDARD"))
                    && p.currency == standard.currency
            })
            .unwrap_or_else(|| p.per_gib_month(class))
    }

    pub fn endpoint_config(&self, id: &str) -> Option<EndpointConfig> {
        self.state.read().effective.endpoint(id).cloned()
    }

    fn is_transient(&self, id: &str) -> bool {
        self.state.read().transient.iter().any(|t| t.id == id)
    }

    /// Adds or replaces an endpoint (by id) and saves. One that exists for
    /// this process only (the demo, `--url`) changes for this process only.
    pub fn upsert_endpoint(&self, e: EndpointConfig) -> Result<EndpointView, String> {
        e.validate()?;
        if self.is_transient(&e.id) {
            return self.add_transient_endpoint(e);
        }
        self.save_with(|c| {
            match c.endpoints.iter_mut().find(|x| x.id == e.id) {
                Some(x) => *x = e.clone(),
                None => c.endpoints.push(e.clone()),
            }
            Ok(())
        })?;
        self.remove_client(&e.id);
        Ok(EndpointView::from(&e))
    }

    /// Adds an endpoint for this process only (not saved): the demo server,
    /// `--url`. A configured endpoint with the same id is hidden meanwhile,
    /// not replaced: it stays in the file and comes back when this one goes.
    pub fn add_transient_endpoint(&self, e: EndpointConfig) -> Result<EndpointView, String> {
        e.validate()?;
        {
            let mut st = self.state.write();
            st.transient.retain(|x| x.id != e.id);
            st.transient.push(e.clone());
            st.refresh();
        }
        self.remove_client(&e.id);
        Ok(EndpointView::from(&e))
    }

    /// Removes an endpoint. One of this process only just goes (the
    /// configured endpoint it hid is back); a configured one leaves the file.
    pub fn remove_endpoint(&self, id: &str) -> Result<(), String> {
        if self.is_transient(id) {
            let mut st = self.state.write();
            st.transient.retain(|x| x.id != id);
            st.refresh();
        } else {
            self.save_with(|c| {
                c.endpoints.retain(|e| e.id != id);
                Ok(())
            })?;
        }
        self.remove_client(id);
        Ok(())
    }

    /// Endpoints for the profiles of `~/.aws/config` that are not
    /// configured yet (not saved: the caller picks which to add).
    pub fn importable_profiles(&self) -> Vec<EndpointConfig> {
        importable(&AwsFiles::load(), &self.state.read().effective.endpoints)
    }

    /// Adds the endpoints of the named AWS profiles; how many were added.
    /// Never replaces an endpoint: [`importable`] gives each a free id.
    pub fn import_profiles(&self, names: &[String]) -> Result<u32, String> {
        let mut n = 0;
        for e in self.importable_profiles() {
            if let CredentialSource::Profile { name } = &e.credentials
                && names.contains(name)
                && self.endpoint_config(&e.id).is_none()
            {
                self.upsert_endpoint(e)?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// The client of an endpoint, made on first use.
    pub fn client(&self, id: &str) -> Result<S3Client, S3Error> {
        if let Some(c) = self.clients.read().get(id) {
            return Ok(c.clone());
        }
        let epoch = self.clients_gen.load(std::sync::atomic::Ordering::Acquire);
        let e = self
            .endpoint_config(id)
            .ok_or_else(|| S3Error::config(format!("no endpoint {id:?}")))?;
        let c = build_client(&e, self.log.clone())?;
        let mut clients = self.clients.write();
        if self.clients_gen.load(std::sync::atomic::Ordering::Acquire) == epoch {
            clients.insert(id.into(), c.clone());
        }
        Ok(c)
    }

    /// A client for a job: shares the job's throttle, tags its records.
    pub fn job_client(&self, id: &str, ctx: &crate::jobs::JobCtx) -> Result<S3Client, S3Error> {
        Ok(self
            .client(id)?
            .for_job(Some(ctx.id.clone()), Some(ctx.throttle.clone())))
    }

    /// Lists buckets and, where the vendor has it, asks STS who we are.
    pub async fn test_endpoint(&self, id: &str) -> ConnectivityReport {
        let e = match self.endpoint_config(id) {
            Some(e) => e,
            None => {
                return ConnectivityReport {
                    endpoint: id.into(),
                    ok: false,
                    latency_ms: 0.0,
                    credentials_source: None,
                    bucket_count: None,
                    owner: None,
                    identity: None,
                    identity_note: None,
                    error: Some(S3Error::config(format!("no endpoint {id:?}"))),
                    server: None,
                    failure: Some("other".into()),
                };
            }
        };
        let start = std::time::Instant::now();
        let mut report = ConnectivityReport {
            endpoint: id.into(),
            ok: false,
            latency_ms: 0.0,
            credentials_source: None,
            bucket_count: None,
            owner: None,
            identity: None,
            identity_note: None,
            error: None,
            server: None,
            failure: None,
        };
        let client = match self.client(id) {
            Ok(c) => c,
            Err(err) => {
                report.failure = Some(ConnectivityReport::failure_of(&err).into());
                report.error = Some(err);
                return report;
            }
        };
        match client.credentials().await {
            Ok(c) => {
                report.credentials_source =
                    Some(c.map(|c| c.source).unwrap_or_else(|| "anonymous".into()))
            }
            Err(err) => {
                report.failure = Some(ConnectivityReport::failure_of(&err).into());
                report.error = Some(err);
                return report;
            }
        }
        match client.list_buckets().await {
            Ok(r) => {
                report.ok = true;
                report.bucket_count = Some(r.buckets.bucket.len());
                report.owner = r.owner.and_then(|o| o.display_name.or(o.id));
            }
            Err(err) if !e.buckets.is_empty() => {
                // credentials may be scoped to some buckets
                match client.head_bucket(&e.buckets[0]).await {
                    Ok(_) => {
                        report.ok = true;
                        report.bucket_count = Some(e.buckets.len());
                    }
                    Err(_) => report.error = Some(err),
                }
            }
            Err(err) => report.error = Some(err),
        }
        if let Some(rec) = self
            .log
            .list(
                &reqlog::Filter {
                    endpoint: Some(id.into()),
                    ..Default::default()
                },
                1,
            )
            .first()
        {
            report.server = rec.header("server").map(String::from);
        }
        report.latency_ms = start.elapsed().as_secs_f64() * 1000.0;
        if let Some(err) = &report.error {
            // (who the keys are is no question while the store refused them or
            // never answered: 38.0 said "Other has no STS GetCallerIdentity")
            report.failure = Some(ConnectivityReport::failure_of(err).into());
            return report;
        }
        if e.vendor.has_sts_identity() {
            match e.vendor.sts_endpoint(&e.region) {
                Some(sts) => match client.caller_identity(&sts).await {
                    Ok(i) => report.identity = Some(i),
                    Err(err) => {
                        report.identity_note = Some(format!("STS GetCallerIdentity failed: {err}"))
                    }
                },
                None => report.identity_note = Some("no STS endpoint for this region".into()),
            }
        } else {
            report.identity_note = Some(format!(
                "{} has no STS GetCallerIdentity; skipped",
                e.vendor.label()
            ));
        }
        report
    }
}

fn not_loaded(e: &str) -> String {
    format!("{e}: the configuration was not loaded, so nothing is saved; fix the file and reload")
}

/// Builds the client of an endpoint configuration.
pub fn build_client(e: &EndpointConfig, log: RequestLog) -> Result<S3Client, S3Error> {
    let region = if e.region.is_empty() {
        e.vendor.default_region().to_string()
    } else {
        e.region.clone()
    };
    let mut cfg = ClientConfig::new(&e.id, &e.url, &region)?;
    cfg.addressing = if e.path_style {
        Addressing::Path
    } else {
        Addressing::Auto
    };
    cfg.unsigned_payload = !e.sign_payload;
    if let Some(ca) = &e.ca_file {
        cfg.ca_pem = Some(
            std::fs::read(ca)
                .map_err(|err| S3Error::config(format!("CA file {}: {err}", ca.display())))?,
        );
    }
    let creds = crate::credentials::provider(&e.credentials)
        .map_err(|m| S3Error::new(s3raw::ErrorKind::Credentials, m))?;
    S3Client::new(cfg, creds, log)
}

/// AWS's S3 endpoint for `region`.
fn aws_url(region: &str) -> String {
    if region.starts_with("cn-") {
        format!("https://s3.{region}.amazonaws.com.cn")
    } else {
        format!("https://s3.{region}.amazonaws.com")
    }
}

/// The endpoint an AWS SDK uses when nothing is configured, as `id`: the
/// default credential chain, the region (`AWS_REGION`, `AWS_DEFAULT_REGION`,
/// else the profile's that `AWS_PROFILE` names or `default`, else
/// us-east-1) and the S3 endpoint (`AWS_ENDPOINT_URL_S3`, `AWS_ENDPOINT_URL`,
/// else the profile's, else AWS's for the region). With where its region
/// came from, in words.
pub fn aws_default(
    id: &str,
    files: &AwsFiles,
    env: &dyn Fn(&str) -> Option<String>,
) -> (EndpointConfig, String) {
    let env = |k: &str| env(k).filter(|v| !v.trim().is_empty());
    let profile = env("AWS_PROFILE").unwrap_or_else(|| "default".into());
    let of_profile = files
        .profile(&profile)
        .and_then(|p| p.get("region").cloned());
    let (region, from) = match (env("AWS_REGION"), env("AWS_DEFAULT_REGION"), of_profile) {
        (Some(r), ..) => (r, "AWS_REGION".to_string()),
        (None, Some(r), _) => (r, "AWS_DEFAULT_REGION".to_string()),
        (None, None, Some(r)) => (r, format!("profile {profile}")),
        (None, None, None) => ("us-east-1".to_string(), "no region set".to_string()),
    };
    let url = env("AWS_ENDPOINT_URL_S3")
        .or_else(|| env("AWS_ENDPOINT_URL"))
        .or_else(|| files.s3_endpoint(&profile))
        .unwrap_or_else(|| aws_url(&region));
    let vendor = Vendor::guess(&url);
    let mut e = EndpointConfig::new(id, "AWS default", &url, &region, vendor);
    e.credentials = CredentialSource::Default;
    (e, from)
}

fn importable(files: &AwsFiles, existing: &[EndpointConfig]) -> Vec<EndpointConfig> {
    // ids in use: the configured ones, then each one given out here
    let mut taken: std::collections::HashSet<String> =
        existing.iter().map(|e| e.id.clone()).collect();
    files
        .profile_names()
        .into_iter()
        .filter(|p| {
            !existing
                .iter()
                .any(|e| matches!(&e.credentials, CredentialSource::Profile { name } if name == p))
        })
        .filter_map(|name| {
            let stem = format!(
                "profile-{}",
                name.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-")
            );
            // `a.b` and `a_b` give one stem, and an endpoint may hold it already
            let mut id = stem.clone();
            let mut n = 2;
            while !taken.insert(id.clone()) {
                id = format!("{stem}-{n}");
                n += 1;
            }
            profile_endpoint(files, &id, &name, None)
        })
        .collect()
}

/// The endpoint of the AWS profile `name` as an SDK reads it, under `id`:
/// its `endpoint_url` (else AWS in its region), its region (`region`
/// given, else the profile's, else us-east-1), its credentials. None when
/// `~/.aws/config` has no such profile.
pub fn profile_endpoint(
    files: &AwsFiles,
    id: &str,
    name: &str,
    region: Option<&str>,
) -> Option<EndpointConfig> {
    let prof = files.profile(name)?;
    let region = region
        .map(String::from)
        .or_else(|| prof.get("region").cloned())
        .unwrap_or_else(|| "us-east-1".into());
    let url = files.s3_endpoint(name).unwrap_or_else(|| aws_url(&region));
    let vendor = Vendor::guess(&url);
    let mut e = EndpointConfig::new(
        id,
        &format!("{name} ({})", vendor.label()),
        &url,
        &region,
        vendor,
    );
    e.credentials = CredentialSource::Profile { name: name.into() };
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::ini;

    /// What failed, said for what it was (39.0): a CA file with no
    /// certificate is no store out of reach, and a user allowed one bucket
    /// is not told its keys were refused.
    #[test]
    fn a_test_that_failed_says_what_failed() {
        use s3raw::ErrorKind;
        let of = |kind, status: Option<u16>, code: Option<&str>| {
            let mut e = S3Error::new(kind, "x");
            e.status = status;
            e.code = code.map(Into::into);
            ConnectivityReport::failure_of(&e)
        };
        assert_eq!(of(ErrorKind::Transport, None, None), "unreachable");
        assert_eq!(of(ErrorKind::Config, None, None), "other");
        assert_eq!(of(ErrorKind::Credentials, None, None), "credentials");
        assert_eq!(
            of(ErrorKind::Http, Some(403), Some("AccessDenied")),
            "other"
        );
        assert_eq!(of(ErrorKind::Http, Some(403), None), "other");
        assert_eq!(
            of(ErrorKind::Http, Some(403), Some("InvalidAccessKeyId")),
            "keysRefused"
        );
        assert_eq!(
            of(ErrorKind::Http, Some(403), Some("SignatureDoesNotMatch")),
            "keysRefused"
        );
    }

    #[test]
    fn with_nothing_configured_the_aws_default_is_the_sdks() {
        let files = AwsFiles {
            config: ini::parse(
                "[default]\nregion = eu-central-1\n[profile cn]\nregion = cn-north-1\n",
            ),
            credentials: Default::default(),
        };
        let none = |_: &str| None;
        let (e, from) = aws_default("aws", &files, &none);
        assert_eq!(
            (e.url.as_str(), e.region.as_str(), from.as_str()),
            (
                "https://s3.eu-central-1.amazonaws.com",
                "eu-central-1",
                "profile default"
            )
        );
        std::assert_matches!(e.credentials, CredentialSource::Default);
        let cn = |k: &str| (k == "AWS_PROFILE").then(|| "cn".to_string());
        assert_eq!(
            aws_default("aws", &files, &cn).0.url,
            "https://s3.cn-north-1.amazonaws.com.cn"
        );
        let set = |k: &str| match k {
            "AWS_REGION" => Some("us-west-2".to_string()),
            "AWS_ENDPOINT_URL" => Some("http://127.0.0.1:9000".to_string()),
            _ => None,
        };
        let (e, from) = aws_default("aws", &files, &set);
        assert_eq!(
            (e.url.as_str(), e.region.as_str(), from.as_str()),
            ("http://127.0.0.1:9000", "us-west-2", "AWS_REGION")
        );
        let bare = AwsFiles {
            config: Default::default(),
            credentials: Default::default(),
        };
        assert_eq!(aws_default("aws", &bare, &none).1, "no region set");
    }

    #[test]
    fn import_profiles() {
        let files = AwsFiles {
            config: ini::parse(
                "[default]\nregion = eu-central-1\n[profile local]\nendpoint_url = http://localhost:9000\n",
            ),
            credentials: ini::parse("[ci]\naws_access_key_id=a\naws_secret_access_key=b\n"),
        };
        let mut existing = vec![EndpointConfig::new("x", "x", "http://x", "", Vendor::Other)];
        existing[0].credentials = CredentialSource::Profile { name: "ci".into() };
        let got = importable(&files, &existing);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].url, "https://s3.eu-central-1.amazonaws.com");
        assert_eq!(got[0].vendor, Vendor::Aws);
        assert_eq!(got[1].id, "profile-local");
        // a port names no vendor
        assert_eq!(got[1].vendor, Vendor::Other);
    }

    #[test]
    fn views_hide_credentials() {
        let mut e = EndpointConfig::new(
            "m",
            "MinIO",
            "http://127.0.0.1:9000",
            "us-east-1",
            Vendor::Minio,
        );
        e.credentials = CredentialSource::Static {
            access_key_id: "AKIASECRET".into(),
            secret_access_key: "SUPERSECRET".into(),
        };
        let v = serde_json::to_string(&EndpointView::from(&e)).unwrap();
        assert!(
            !v.contains("SUPERSECRET") && !v.contains("AKIASECRET"),
            "{v}"
        );
    }

    #[test]
    fn endpoints_persist() {
        let dir = tempfile::tempdir().unwrap();
        let s = Sonde::open(Paths::rooted(dir.path())).unwrap();
        s.upsert_endpoint(EndpointConfig::new(
            "a",
            "A",
            "http://127.0.0.1:1",
            "us-east-1",
            Vendor::Minio,
        ))
        .unwrap();
        let s2 = Sonde::open(Paths::rooted(dir.path())).unwrap();
        assert_eq!(s2.endpoints().len(), 1);
        s2.remove_endpoint("a").unwrap();
        assert!(
            Sonde::open(Paths::rooted(dir.path()))
                .unwrap()
                .endpoints()
                .is_empty()
        );
        assert!(s.client("missing").is_err());
    }

    /// A run is priced at its vendor's list prices for requests and bytes
    /// out, unless the settings say otherwise; whether bytes out leave the
    /// region is the endpoint's to say, and not known unless it does.
    #[test]
    fn a_run_is_priced_at_its_vendors_requests_and_egress() {
        let dir = tempfile::tempdir().unwrap();
        let s = Sonde::open(Paths::rooted(dir.path())).unwrap();
        let mut gcs = EndpointConfig::new(
            "gcs",
            "G",
            "https://storage.googleapis.com",
            "auto",
            Vendor::GcsXml,
        );
        gcs.egress = Some(true);
        for e in [
            gcs,
            EndpointConfig::new(
                "r2",
                "R",
                "https://a.r2.cloudflarestorage.com",
                "auto",
                Vendor::R2,
            ),
            EndpointConfig::new(
                "aws",
                "A",
                "https://s3.amazonaws.com",
                "us-east-1",
                Vendor::Aws,
            ),
        ] {
            s.upsert_endpoint(e).unwrap();
        }
        let (gcs, r2, aws) = (s.prices_for("gcs"), s.prices_for("r2"), s.prices_for("aws"));
        assert_eq!((gcs.per_gib_out, gcs.egress), (0.12, Some(true)));
        assert_eq!((r2.per_gib_out, r2.per_1000_reads), (0.0, 0.00036));
        assert_eq!((aws.per_gib_out, aws.egress), (0.09, None));
        assert_eq!(aws.per_gib_month, 0.023);
        // what a run leaves stored, at the vendor's price (34.4.1: S3's on R2)
        assert_eq!(r2.per_gib_month, 0.015);
        assert_eq!(gcs.per_gib_month, 0.023);
        // a self-hosted store bills nothing stored, in any class (34.5.0
        // priced MinIO's GLACIER at S3's); a vendor's other classes are S3's
        s.upsert_endpoint(ep("minio")).unwrap();
        for class in [None, Some("STANDARD"), Some("GLACIER"), Some("STANDARD_IA")] {
            assert_eq!(s.storage_price_for("minio", class), 0.0, "{class:?}");
        }
        assert_eq!(
            s.storage_price_for("r2", Some("GLACIER")),
            crate::config::Prices::default().per_gib_month(Some("GLACIER"))
        );
        // a price of one's own wins over the vendor's
        let mut st = s.settings();
        st.prices.per_gib_out = 0.05;
        s.set_settings(st).unwrap();
        assert_eq!(s.prices_for("gcs").per_gib_out, 0.05);
        // and the egress said is kept in config.toml
        let again = Sonde::open(Paths::rooted(dir.path())).unwrap();
        assert_eq!(again.endpoint_config("gcs").unwrap().egress, Some(true));
    }

    fn ep(id: &str) -> EndpointConfig {
        EndpointConfig::new(id, id, "http://127.0.0.1:1", "us-east-1", Vendor::Minio)
    }

    #[test]
    fn a_config_that_did_not_load_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let file = paths.config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let text = "[[endpoint]]\nid = \"prod\"\nname = \"Prod\"\nurl = \"ftp://s3.example.com\"\n";
        std::fs::write(&file, text).unwrap();
        let s = Sonde::open_lenient(paths);
        assert!(s.config_error().unwrap().contains("http or https"));
        assert!(s.endpoints().is_empty());
        let mut st = s.settings();
        st.theme = "dark".into();
        let e = s.set_settings(st).unwrap_err();
        assert!(e.contains("not loaded"), "{e}");
        assert_eq!(
            s.settings().theme,
            "system",
            "a refused save changes nothing"
        );
        assert!(s.upsert_endpoint(ep("a")).is_err());
        assert!(s.remove_endpoint("prod").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        // fixed by hand, then read again
        assert!(s.reload_config().is_err());
        std::fs::write(&file, text.replace("ftp://", "https://")).unwrap();
        s.reload_config().unwrap();
        assert_eq!(s.config_error(), None);
        assert_eq!(s.endpoints().len(), 1);
        s.upsert_endpoint(ep("a")).unwrap();
        assert_eq!(Config::load(&file).unwrap().endpoints.len(), 2);
    }

    #[test]
    fn a_save_that_takes_in_an_outside_edit_sends_to_the_new_address() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let file = paths.config_file();
        let s = Sonde::open(paths).unwrap();
        s.upsert_endpoint(ep("a")).unwrap();
        let url = |s: &Sonde| s.client("a").unwrap().config().endpoint.to_string();
        assert!(url(&s).contains("127.0.0.1:1"));
        // the endpoint's address is edited in the file; then the app saves something else
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("127.0.0.1:1", "127.0.0.1:2")).unwrap();
        s.upsert_endpoint(ep("b")).unwrap();
        assert!(url(&s).contains("127.0.0.1:2"), "{}", url(&s));
    }

    #[test]
    fn a_save_keeps_what_was_edited_in_the_file_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let file = paths.config_file();
        let s = Sonde::open(paths.clone()).unwrap();
        s.upsert_endpoint(ep("a")).unwrap();
        // another process (the CLI, an editor) adds an endpoint and a setting
        let other = Sonde::open(paths).unwrap();
        other.upsert_endpoint(ep("by-hand")).unwrap();
        let mut st = other.settings();
        st.language = "zh".into();
        other.set_settings(st).unwrap();
        // this one changes one setting: only that is applied to the file
        let mut st = s.settings();
        st.theme = "dark".into();
        s.set_settings(st).unwrap();
        let on_disk = Config::load(&file).unwrap();
        assert!(on_disk.endpoint("by-hand").is_some());
        assert_eq!(on_disk.settings.language, "zh");
        assert_eq!(on_disk.settings.theme, "dark");
        assert!(s.endpoint_config("by-hand").is_some(), "and it is in use");
        // a file that no longer loads is left alone
        std::fs::write(&file, "not toml [").unwrap();
        assert!(s.upsert_endpoint(ep("b")).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not toml [");
    }

    #[cfg(unix)]
    #[test]
    fn the_config_is_written_with_mode_0600_through_a_file_of_its_own() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let s = Sonde::open(paths.clone()).unwrap();
        s.upsert_endpoint(ep("a")).unwrap();
        let file = paths.config_file();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let left: Vec<_> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn an_endpoint_of_this_run_hides_a_configured_one_and_never_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let s = Sonde::open(paths.clone()).unwrap();
        let mut mine = ep("demo");
        mine.name = "Mine".into();
        s.upsert_endpoint(mine).unwrap();
        let mut demo = ep("demo");
        demo.name = "Demo (built-in)".into();
        s.add_transient_endpoint(demo).unwrap();
        assert_eq!(s.endpoint_config("demo").unwrap().name, "Demo (built-in)");
        assert_eq!(s.endpoints().len(), 1);
        // any save keeps the configured one in the file
        let mut st = s.settings();
        st.theme = "dark".into();
        s.set_settings(st).unwrap();
        s.upsert_endpoint(ep("other")).unwrap();
        let on_disk = Config::load(&paths.config_file()).unwrap();
        assert_eq!(on_disk.endpoint("demo").unwrap().name, "Mine");
        // removing the demo brings it back
        s.remove_endpoint("demo").unwrap();
        assert_eq!(s.endpoint_config("demo").unwrap().name, "Mine");
        let on_disk = Config::load(&paths.config_file()).unwrap();
        assert_eq!(on_disk.endpoint("demo").unwrap().name, "Mine");
    }

    #[test]
    fn a_profile_is_an_endpoint_with_its_url_and_region() {
        let files = AwsFiles {
            config: ini::parse(
                "[profile r2]\nregion = auto\nendpoint_url = https://acct.r2.cloudflarestorage.com\n[profile eu]\nregion = eu-west-1\n",
            ),
            credentials: Default::default(),
        };
        let r2 = profile_endpoint(&files, "r2", "r2", None).unwrap();
        assert_eq!(r2.url, "https://acct.r2.cloudflarestorage.com");
        assert_eq!(r2.region, "auto");
        assert!(matches!(&r2.credentials, CredentialSource::Profile { name } if name == "r2"));
        let eu = profile_endpoint(&files, "eu", "eu", None).unwrap();
        assert!(eu.url.contains("eu-west-1"), "{}", eu.url);
        let given = profile_endpoint(&files, "eu", "eu", Some("eu-north-1")).unwrap();
        assert_eq!(given.region, "eu-north-1");
        assert!(profile_endpoint(&files, "x", "nosuch", None).is_none());
    }

    #[test]
    fn importing_profiles_never_takes_an_id_in_use() {
        let files = AwsFiles {
            config: ini::parse("[profile dev]\nregion = us-east-1\n[profile a.b]\n[profile a_b]\n"),
            credentials: Default::default(),
        };
        let existing = vec![ep("profile-dev")];
        let got = importable(&files, &existing);
        let mut ids: Vec<&str> = got.iter().map(|e| e.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, vec!["profile-a-b", "profile-a-b-2", "profile-dev-2"]);
    }
}
