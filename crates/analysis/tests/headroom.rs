//! A busy prefix's headroom and the rate its throttles came at: each
//! throttle against requests of its own kind, a rate said from a few on,
//! the words and the JSON alike (35.0; found by an audit of 34.9.0).

use chrono::DateTime;
use reqlog::Record;

fn rec(id: u64, at_us: i64, method: &str, kind: &str, key: &str, status: u16) -> Record {
    Record {
        id,
        time: DateTime::from_timestamp_micros(1_700_000_000_000_000 + at_us).unwrap(),
        method: method.into(),
        kind: kind.into(),
        bucket: Some("b".into()),
        key: Some(key.into()),
        status: Some(status),
        latency_ms: 5.0,
        response_bytes: Some(10).into(),
        ..Default::default()
    }
}

/// A prefix that ran 2,000 GETs a second for 10 s, throttled once, alone
/// in a quiet second (a retry): 34.9.0 said "throttled at about 1 requests
/// a second: ×0.0 of its busiest second". One throttle says no rate.
#[test]
fn one_throttle_in_a_quiet_second_says_no_rate() {
    let mut rs: Vec<Record> = (0..20_000i64)
        .map(|i| rec(i as u64 + 1, i * 500, "GET", "GetObject", "t/a/b/f", 200))
        .collect();
    rs.push(rec(20_001, 15_000_000, "GET", "GetObject", "t/a/b/f", 503));
    let h = sonde_analysis::depth::headroom(&rs, true);
    let h = &h[0];
    assert_eq!((h.of, h.throttled, h.peak_per_second), ("reads", 1, 2000));
    // the documented rate stands: 11,000 over 2,000
    assert_eq!(h.reference, 11000.0);
    assert_eq!(h.scale.low, 5.5);
    assert!(h.text.contains("×5.5"), "{}", h.text);
    assert!(
        h.text.contains("throttled 1× already, too few times"),
        "{}",
        h.text
    );
    assert!(!h.text.contains("1 requests"), "{}", h.text);
}

/// Writes are the nearer limit, the throttle was a read: 34.9.0 weighed it
/// against the writes in the second before it (none) and said 1 a second.
#[test]
fn a_throttle_is_weighed_against_its_own_kind() {
    let mut rs: Vec<Record> = (0..3000i64)
        .map(|i| rec(i as u64 + 1, i * 1000, "PUT", "PutObject", "t/a/b/f", 200))
        .collect();
    for i in 0..30i64 {
        let status = if i >= 27 { 503 } else { 200 };
        rs.push(rec(
            3001 + i as u64,
            5_000_000 + i * 1000,
            "GET",
            "GetObject",
            "t/a/b/g",
            status,
        ));
    }
    let h = sonde_analysis::depth::headroom(&rs, true);
    let h = &h[0];
    // the reads were throttled: weighed against the reads, 28 to 30 a second
    assert_eq!((h.of, h.throttled, h.peak_per_second), ("reads", 3, 30));
    assert_eq!(h.reference, 29.0);
    assert_eq!((h.scale.low, h.scale.high), (0.97, 1.0));
    // the words say the figure the JSON keeps
    assert!(
        h.text.contains("about 29 requests a second: ×0.97"),
        "{}",
        h.text
    );
}

/// The finding says the rate the store refused, not a number in flight:
/// S3 throttles a prefix's requests a second.
#[test]
fn the_throttled_finding_says_a_rate_with_backoff() {
    let rs: Vec<Record> = (0..300i64)
        .map(|i| {
            let status = if i % 3 == 0 { 503 } else { 200 };
            rec(
                i as u64 + 1,
                i * 10_000,
                "GET",
                "GetObject",
                &format!("p/q/r/{i}"),
                status,
            )
        })
        .collect();
    let h = sonde_analysis::run::RunHeader::new("e", "http://e", "", None);
    let episodes = sonde_analysis::episode::episodes(&rs);
    let obs = sonde_analysis::episode::observations_of(&h, &rs, &episodes);
    let o = obs
        .iter()
        .find(|o| o.phrases[0].key.starts_with("obs.throttled"))
        .expect("a throttling");
    assert_eq!(o.phrases[0].key, "obs.throttled");
    assert!(
        o.text
            .contains("at about 100 requests a second to their prefix"),
        "{}",
        o.text
    );
    assert!(o.text.contains("jitter"), "{}", o.text);
    assert!(!o.text.contains("at once"), "{}", o.text);
}

/// A steady load: its busiest second is its steady rate, so the headroom is
/// one figure, not "×5.5 to ×5.5".
#[test]
fn a_steady_load_says_one_figure() {
    let rs: Vec<Record> = (0..20_000i64)
        .map(|i| rec(i as u64 + 1, i * 500, "GET", "GetObject", "t/a/b/f", 200))
        .collect();
    let h = sonde_analysis::depth::headroom(&rs, true);
    let h = &h[0];
    assert_eq!(h.text.matches('×').count(), 1, "{}", h.text);
    assert!(h.text.contains("×5.5 of its load"), "{}", h.text);
}
