//! What failed and was never said (56.0), and what changed in a log and
//! when: each beside what looks like it and is right.

use chrono::DateTime;
use reqlog::{Header, Record};
use sonde_analysis::episode::{Observation, episodes, observations};

const T0: i64 = 1_790_000_000_000;

/// A request `at` ms from the start, answered in 50 ms.
fn sent(at: i64, op: &str, key: &str, status: u16) -> Record {
    let code = match status {
        200..300 => None,
        403 => Some("AccessDenied"),
        404 => Some("NoSuchKey"),
        412 => Some("PreconditionFailed"),
        _ => Some("InternalError"),
    };
    let mut r = Record {
        time: DateTime::from_timestamp_millis(T0 + at).unwrap(),
        method: match op {
            "GetObject" | "ListObjectsV2" => "GET",
            "HeadObject" => "HEAD",
            "DeleteObject" => "DELETE",
            "DeleteObjects" => "POST",
            _ => "PUT",
        }
        .into(),
        kind: op.into(),
        bucket: Some("b".into()),
        key: Some(key.into()),
        status: Some(status),
        latency_ms: 50.0,
        request_bytes: Some(if op == "PutObject" { 900 } else { 0 }).into(),
        response_bytes: Some(if op == "GetObject" { 900 } else { 0 }).into(),
        ..Default::default()
    };
    r.rare_mut().error_body = code.map(|c| format!("<Error><Code>{c}</Code></Error>"));
    r
}

fn of(mut records: Vec<Record>, key: &str) -> Option<Observation> {
    records.sort_by_key(|r| r.time);
    for (i, r) in records.iter_mut().enumerate() {
        r.id = i as u64 + 1;
    }
    (observations(&records, &episodes(&records)).into_iter()).find(|o| o.phrases[0].key == key)
}

fn arg(o: &Observation, name: &str) -> String {
    o.phrases[0].args[name].to_string()
}

/// Twenty writes, those of `bad` refused.
fn writes(bad: std::ops::Range<i64>) -> Vec<Record> {
    (0..20)
        .map(|i| {
            let status = if bad.contains(&i) { 403 } else { 200 };
            sent(i * 100, "PutObject", &format!("out/{i:02}.json"), status)
        })
        .collect()
}

#[test]
fn a_write_refused_for_good_is_found_and_one_made_in_the_end_is_not() {
    let o = of(writes(12..20), "obs.failed").unwrap();
    assert_eq!(o.level, "warn");
    assert_eq!((arg(&o, "n"), arg(&o, "of")), ("8".into(), "20".into()));
    assert!(o.phrases.iter().any(|p| p.key == "obs.failed.since"));
    assert!(of(writes(0..0), "obs.failed").is_none());
    // sent again and answered; or under another name; or in another bucket
    let mut again = writes(12..20);
    again.extend((12..20).map(|i| sent(5000 + i, "PutObject", &format!("out/{i:02}.json"), 200)));
    assert!(of(again, "obs.failed").is_none());
    let mut aside = writes(12..20);
    aside.extend((12..20).map(|i| sent(5000 + i, "PutObject", &format!("spare/{i:02}.json"), 200)));
    assert!(of(aside, "obs.failed").is_none());
}

#[test]
fn an_answer_the_program_asked_for_is_no_failure() {
    // a lock lost, an object that was there, one already deleted, one not there to read
    let lost = |i: i64| {
        let mut r = sent(i * 100, "PutObject", "lock", 412);
        let on = Header::new("if-none-match", "*");
        r.lists_mut().request_headers.push(on);
        r
    };
    assert!(of((0..5).map(lost).collect(), "obs.failed").is_none());
    let gone = (0..5).map(|i| sent(i * 100, "DeleteObject", &format!("t/{i}"), 404));
    assert!(of(gone.collect(), "obs.failed").is_none());
    let looked = (0..5).map(|i| sent(i * 100, "HeadObject", &format!("t/{i}"), 404));
    assert!(of(looked.collect(), "obs.failed").is_none());
}

#[test]
fn the_same_stale_etag_sent_again_and_again_is_a_failure() {
    let put = |at: i64, etag: &str| {
        let mut r = sent(at, "PutObject", "state.json", 412);
        let on = Header::new("if-match", format!("\"{etag}\""));
        r.lists_mut().request_headers.push(on);
        r
    };
    let stale = (0..4).map(|i| put(i * 100, "old")).collect();
    assert!(of(stale, "obs.failed").is_some());
    // read again each time: a race lost, and tried as it should be
    let fresh = (0..4).map(|i| put(i * 100, &format!("v{i}"))).collect();
    assert!(of(fresh, "obs.failed").is_none());
}

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;

/// A day of a log: a request a minute of `who`, each as `of(minute)` makes
/// it: its key, status and how long it took.
fn day(who: &str, of: impl Fn(i64) -> (String, u16, f64)) -> Vec<Record> {
    let role = format!("arn:aws:sts::123456789012:assumed-role/{who}/i-1");
    (0..24 * 60)
        .map(|m| {
            let (key, status, ms) = of(m);
            let op = if key.starts_with("out/") {
                "PutObject"
            } else {
                "GetObject"
            };
            let mut r = sent(m * MIN, op, &key, status);
            r.latency_ms = ms;
            r.lists_mut().requester = Some(role.as_str().into());
            r
        })
        .collect()
}

#[test]
fn a_log_says_who_was_refused_and_from_when() {
    let refused = |from: i64, to: i64| {
        day("writer", move |m| {
            let bad = (from..to).contains(&m);
            (format!("out/{m}.json"), if bad { 403 } else { 200 }, 20.0)
        })
    };
    let o = of(refused(600, 1440), "obs.failed").unwrap();
    assert_eq!(arg(&o, "n"), "840");
    let since = (o.phrases.iter()).find(|p| p.key == "obs.failed.since");
    let began = DateTime::from_timestamp_millis(T0 + 600 * MIN).unwrap();
    assert_eq!(
        since.unwrap().args["from"],
        began.format("%Y-%m-%d %H:%M UTC").to_string()
    );
    let o = of(refused(600, 700), "obs.failed").unwrap();
    assert!(o.phrases.iter().any(|p| p.key == "obs.failed.until"));
    // three in a day are what every log has
    let few = day("writer", |m| {
        let bad = m % 400 == 7;
        (format!("out/{m}.json"), if bad { 403 } else { 200 }, 20.0)
    });
    assert!(of(few, "obs.failed").is_none());
}

#[test]
fn a_log_says_which_folder_got_slower_and_when() {
    let of_day = |slow: std::ops::Range<i64>| {
        day("player", move |m| {
            let folder = if m % 2 == 0 { "dash" } else { "hls" };
            let slow = folder == "dash" && slow.contains(&m);
            let ms = 20.0 + (m % 7) as f64;
            (
                format!("{folder}/{m}.seg"),
                200,
                if slow { ms * 4.0 } else { ms },
            )
        })
    };
    let o = of(of_day(700..1440), "obs.slower").unwrap();
    assert_eq!(arg(&o, "prefix"), "b/dash/");
    assert!(o.phrases.iter().any(|p| p.key == "obs.slower.still"));
    let o = of(of_day(700..900), "obs.slower").unwrap();
    assert!(o.phrases.iter().any(|p| p.key == "obs.slower.until"));
    assert!(of(of_day(0..0), "obs.slower").is_none());
    // larger objects at night are no slower store
    let night = day("player", |m| {
        let big = m > 900;
        (
            format!("dash/{m}.seg"),
            200,
            if big { 90.0 } else { 20.0 } + (m % 7) as f64,
        )
    });
    let sized = (night.into_iter().enumerate())
        .map(|(m, mut r)| {
            r.response_bytes = Some(if m > 900 { 4 << 20 } else { 900 }).into();
            r
        })
        .collect();
    assert!(of(sized, "obs.slower").is_none());
}

#[test]
fn two_days_are_compared_by_who_sent_what_where() {
    let header = {
        let v = serde_json::json!({
            "format": "sonde", "version": 1, "created": "2026-11-14T10:00:00Z",
            "endpoint": "aws", "url": "https://s3.amazonaws.com", "region": "us-east-1",
            "command": "imported from S3 server access log",
        });
        serde_json::from_value::<sonde_analysis::run::RunHeader>(v).unwrap()
    };
    let of_log = |rs: Vec<Record>| {
        sonde_analysis::senders::Senders::of(&header, &rs, 24.0 * HOUR as f64).unwrap()
    };
    let whole = |rs: [Vec<Record>; 2]| rs.into_iter().flatten().collect::<Vec<_>>();
    let steady = || day("reader", |m| (format!("in/{m}"), 200, 20.0));
    let a = of_log(whole([
        steady(),
        day("writer", |m| (format!("out/{m}"), 200, 20.0)),
    ]));
    assert!(a.against(&a).is_empty());
    let said = |b: Vec<Record>| {
        a.against(&of_log(b))
            .iter()
            .map(|s| s.what)
            .collect::<Vec<_>>()
    };
    assert_eq!(said(steady()), ["stopped"]);
    let bad = day("writer", |m| (format!("out/{m}"), 403, 20.0));
    assert_eq!(said(whole([steady(), bad])), ["failing"]);
    let slow = day("writer", |m| (format!("out/{m}"), 200, 60.0));
    assert_eq!(said(whole([steady(), slow])), ["slower"]);
    // half a day has half the requests, and is no fewer
    let half = whole([steady(), day("writer", |m| (format!("out/{m}"), 200, 20.0))]);
    let half: Vec<Record> = (half.into_iter())
        .filter(|r| r.time.timestamp_millis() < T0 + 12 * HOUR)
        .collect();
    let half = sonde_analysis::senders::Senders::of(&header, &half, 12.0 * HOUR as f64).unwrap();
    assert!(a.against(&half).is_empty());
}
