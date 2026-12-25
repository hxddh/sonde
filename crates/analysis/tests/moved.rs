//! Bytes moved for nothing, and pages smaller than need be (46.1): the
//! four kinds of finding the blind recordings showed missing, and the
//! programs near them that are right.

use chrono::DateTime;
use reqlog::{Header, Record};
use sonde_analysis::episode::{Observation, episodes, observations};

fn rec(id: u64, op: &str, key: &str, etag: &str, bytes: u64) -> Record {
    let read = op == "GetObject";
    let mut r = Record {
        id,
        time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 51).unwrap(),
        method: if read { "GET" } else { "PUT" }.into(),
        kind: op.into(),
        bucket: Some("b".into()),
        key: Some(key.into()),
        status: Some(200),
        latency_ms: 50.0,
        request_bytes: Some(if read { 0 } else { bytes }).into(),
        response_bytes: Some(if read { bytes } else { 0 }).into(),
        ..Default::default()
    };
    r.lists_mut().response_headers = vec![Header::new("ETag", etag)];
    r
}

fn page(id: u64, keys: u64, later: bool) -> Record {
    let mut r = rec(id, "ListObjectsV2", "", "", 0);
    (r.key, r.method) = (None, "GET".into());
    let q = &mut r.lists_mut().query;
    q.push(("prefix".into(), "in/".into()));
    q.push(("max-keys".into(), keys.to_string().into()));
    if later {
        q.push(("continuation-token".into(), format!("t{id}").into()));
    }
    r
}

fn found(rs: &[Record], key: &str) -> Option<Observation> {
    observations(rs, &episodes(rs))
        .into_iter()
        .find(|o| o.phrases[0].key == key)
}

fn arg(o: &Observation, name: &str) -> String {
    o.phrases[0].args.get(name).unwrap().to_string()
}

#[test]
fn a_listing_in_small_pages_saves_all_but_those_it_needs() {
    // 2,000 keys in 40 pages of 50: 2 are enough
    let rs: Vec<Record> = (0..40).map(|i| page(i + 1, 50, i > 0)).collect();
    let o = found(&rs, "obs.pages").unwrap();
    assert_eq!((arg(&o, "n"), arg(&o, "keys")), ("40".into(), "50".into()));
    assert_eq!(arg(&o, "need"), "2");
    assert_eq!(o.saves_requests, 38);
    // S3's own size of page, and a program that stops at its first
    let whole: Vec<Record> = (0..40).map(|i| page(i + 1, 1000, i > 0)).collect();
    assert!(found(&whole, "obs.pages").is_none());
    let first: Vec<Record> = (0..40).map(|i| page(i + 1, 1, false)).collect();
    assert!(found(&first, "obs.pages").is_none());
}

#[test]
fn objects_written_as_they_were_read_are_copies() {
    let copies = |other: bool| -> Vec<Record> {
        (0..12)
            .flat_map(|i| {
                let (from, to) = (format!("{i:032x}"), format!("{:032x}", i + 100));
                [
                    rec(2 * i + 1, "GetObject", &format!("in/{i}"), &from, 1 << 20),
                    rec(
                        2 * i + 2,
                        "PutObject",
                        &format!("out/{i}"),
                        if other { &to } else { &from },
                        1 << 20,
                    ),
                ]
            })
            .collect()
    };
    let o = found(&copies(false), "obs.copied").unwrap();
    assert_eq!(arg(&o, "n"), "12");
    // each read is saved; its write becomes a CopyObject
    assert_eq!(o.saves_requests, 12);
    // something else written: an ETL, not a copy
    assert!(found(&copies(true), "obs.copied").is_none());
}

#[test]
fn a_write_of_what_the_key_held_is_said_and_one_of_something_new_is_not() {
    let writes = |same: bool| -> Vec<Record> {
        (0..30)
            .map(|i| {
                let etag = format!("{:032x}", if same { 7 } else { i });
                rec(i + 1, "PutObject", "state/a.json", &etag, 4096)
            })
            .collect()
    };
    let o = found(&writes(true), "obs.rewritten").unwrap();
    assert_eq!((arg(&o, "n"), arg(&o, "m")), ("29".into(), "1".into()));
    assert_eq!(o.saves_requests, 29);
    assert!(found(&writes(false), "obs.rewritten").is_none());
}

#[test]
fn answers_left_before_their_end_are_said_with_no_saving() {
    let reads = |sent: u64| -> Vec<Record> {
        (0..20)
            .map(|i| {
                let etag = format!("{i:032x}");
                let mut r = rec(i + 1, "GetObject", &format!("in/{i}"), &etag, sent);
                let h = &mut r.lists_mut().response_headers;
                h.push(Header::new("content-length", "8388608"));
                r
            })
            .collect()
    };
    let o = found(&reads(1 << 20), "obs.unread").unwrap();
    assert_eq!(arg(&o, "n"), "20");
    assert_eq!(o.saves_requests, 0);
    assert!(found(&reads(8 << 20), "obs.unread").is_none());
}

#[test]
fn a_loop_that_writes_the_same_keys_again_is_said_in_rounds() {
    // ten keys, six times over, each time something else
    let rs: Vec<Record> = (0..60)
        .map(|i| {
            let etag = format!("{i:032x}");
            rec(i + 1, "PutObject", &format!("s/{}", i % 10), &etag, 1 << 20)
        })
        .collect();
    let o = found(&rs, "obs.serial").unwrap();
    let rounds = o
        .phrases
        .iter()
        .find(|p| p.key == "obs.serial.rounds")
        .expect("rounds are said");
    assert_eq!(
        rounds.args.get("rounds").map(|x| x.to_string()),
        Some("6".into())
    );
    // 60 keys of their own: at once, no word of rounds
    let own: Vec<Record> = (0..60)
        .map(|i| {
            rec(
                i + 1,
                "PutObject",
                &format!("s/{i}"),
                &format!("{i:032x}"),
                1 << 20,
            )
        })
        .collect();
    let o = found(&own, "obs.serial").unwrap();
    assert!(o.phrases.iter().all(|p| p.key != "obs.serial.rounds"));
}

/// A lean reading lets the ETags go and is read in blocks, on threads: what
/// it marks is what the whole recording says, wherever a block ends.
#[test]
fn a_large_run_read_lean_says_the_same_of_its_writes() {
    let records: Vec<Record> = (0..6000)
        .map(|i| match i % 4 {
            0 => rec(
                i + 1,
                "GetObject",
                &format!("in/{i}"),
                &format!("{i:032x}"),
                1 << 20,
            ),
            1 => rec(
                i + 1,
                "PutObject",
                &format!("copy/{i}"),
                &format!("{:032x}", i - 1),
                1 << 20,
            ),
            2 => rec(
                i + 1,
                "PutObject",
                "state/a",
                &format!("{:032x}", (1 << 40) | (i / 40)),
                512,
            ),
            _ => rec(
                i + 1,
                "PutObject",
                &format!("own/{i}"),
                &format!("{:032x}", 1 << 30 | i),
                9,
            ),
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.sonde");
    let header = r#"{"format":"sonde-run","version":2,"created":"2026-01-01T00:00:00Z","endpoint":"e","url":"http://x/","region":"us-east-1"}"#;
    let mut text = format!("{header}\n");
    for r in &records {
        text += &serde_json::to_string(r).unwrap();
        text.push('\n');
    }
    assert!(text.len() > 1 << 20);
    std::fs::write(&path, text).unwrap();
    let whole = sonde_analysis::run::RunFile::open(&path).unwrap();
    let lean = sonde_analysis::run::RunFile::open_lean(&path).unwrap();
    let mut said = sonde_analysis::moved::writes(&whole.records);
    let mut kept = sonde_analysis::moved::writes(&lean.records);
    said.sort_by_key(|x| x.0);
    kept.sort_by_key(|x| x.0);
    assert!(said.len() > 1500, "{}", said.len());
    assert_eq!(said, kept);
}
