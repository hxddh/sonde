use std::sync::{Arc, OnceLock};

use serde::Serialize;
use serde_json::{Value, json};
use sonde_core::{Paths, S3Error, Sonde};

static SONDE: OnceLock<Arc<Sonde>> = OnceLock::new();

/// The process's sonde: opened from the platform's paths on first use
/// (`SONDE_CONFIG_DIR` / `SONDE_DATA_DIR` override them). A configuration
/// that does not load is not replaced: the sonde starts empty, keeps the
/// error (`Sonde.config_error()` shows it) and saves nothing until the
/// file loads.
pub fn sonde() -> Arc<Sonde> {
    SONDE
        .get_or_init(|| {
            let s = Sonde::open_lenient(paths());
            if let Some(e) = s.config_error() {
                eprintln!("sonde: configuration: {e}; not loaded, and not saved until it is");
            }
            s
        })
        .clone()
}

fn paths() -> Paths {
    // (this crate's own tests: a folder of theirs, never the user's data,
    // whatever ran them; 53.0: 41 baselines of /tmp files were in it)
    #[cfg(test)]
    if std::env::var_os("SONDE_DATA_DIR").is_none() {
        let of = format!("sonde-nsh-tests-{}", std::process::id());
        return Paths::rooted(&std::env::temp_dir().join(of));
    }
    Paths::from_env()
}

/// Uses `s` as the process's sonde (hosts and tests that open it themselves).
pub fn install(s: Arc<Sonde>) -> bool {
    SONDE.set(s).is_ok()
}

/// An error as TSX reads it: JSON in the message.
pub fn err(e: S3Error) -> String {
    json!({
        "sonde": true,
        "kind": e.kind,
        "message": e.to_string(),
        "code": e.code,
        "status": e.status,
        "requestId": e.request_id,
        "recordId": e.record_id,
    })
    .to_string()
}

pub fn err_msg(m: impl std::fmt::Display) -> String {
    json!({ "sonde": true, "kind": "config", "message": m.to_string() }).to_string()
}

/// One thing at work at a time (a program, a trial, a recording): the app says it
/// in its own words, by this kind.
pub fn busy() -> String {
    json!({ "sonde": true, "kind": "busy", "message": "something is at work: stop it first" })
        .to_string()
}

pub fn to_json<T: Serialize>(v: T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// Runs `f` on the runtime's threads; its value as JSON.
pub async fn run<F, T>(f: F) -> Result<Value, String>
where
    F: std::future::Future<Output = Result<T, S3Error>> + Send + 'static,
    T: Serialize + Send + 'static,
{
    match nsh_core::prelude::background(f).await {
        Ok(Ok(v)) => Ok(to_json(v)),
        Ok(Err(e)) => Err(err(e)),
        Err(e) => Err(err_msg(format!("task failed: {e}"))),
    }
}

/// The prices for a run on `endpoint` (see `Sonde::prices_for`).
pub fn request_prices_for(endpoint: &str) -> sonde_analysis::profile::RequestPrices {
    let p = sonde().prices_for(endpoint);
    sonde_analysis::profile::RequestPrices {
        per_1000_writes: p.per_1000_writes,
        per_1000_reads: p.per_1000_reads,
        per_1000_lists: p.per_1000_lists,
        currency: p.currency,
        per_gib_out: p.per_gib_out,
        egress: p.egress,
        per_gib_month: p.per_gib_month,
    }
}
