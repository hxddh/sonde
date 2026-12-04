//! The moment sonde calls now where it says a time against it: a day called
//! today or this year, an age, the times the built-in demo store gives its
//! objects and uploads. The system's clock, unless `SONDE_NOW` (RFC 3339) is
//! set: then that moment, still, so a screenshot tour draws the same text on
//! every run (`scripts/shots.sh`; a test's hook, not a setting). What sonde
//! measures and records (a request's time, a run's, a job's) is never read
//! from it.

use chrono::{DateTime, Utc};
use std::sync::OnceLock;

/// `SONDE_NOW`, read once: `None` when it is unset or not a moment.
fn fixed() -> Option<DateTime<Utc>> {
    static FIXED: OnceLock<Option<DateTime<Utc>>> = OnceLock::new();
    *FIXED.get_or_init(|| {
        std::env::var("SONDE_NOW")
            .ok()
            .and_then(|v| DateTime::parse_from_rfc3339(v.trim()).ok())
            .map(|t| t.with_timezone(&Utc))
    })
}

/// Now, as what sonde says against it reads it: `SONDE_NOW` when set.
pub fn now() -> DateTime<Utc> {
    fixed().unwrap_or_else(Utc::now)
}

/// `SONDE_NOW` as it was set (RFC 3339), for the app's side of the same clock.
pub fn fixed_now() -> Option<String> {
    fixed().map(|t| t.to_rfc3339())
}

#[cfg(test)]
mod tests {
    #[test]
    fn now_is_the_systems_without_the_hook() {
        // (the test process sets no SONDE_NOW: the hook is the tour's)
        if std::env::var_os("SONDE_NOW").is_none() {
            let before = chrono::Utc::now();
            let now = super::now();
            assert!(now >= before && now <= chrono::Utc::now());
            assert_eq!(super::fixed_now(), None);
        }
    }
}
