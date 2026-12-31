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
        method: match op {
            "GetObject" => "GET",
            "HeadObject" => "HEAD",
            _ => "PUT",
        }
        .into(),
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
fn copies_of_one_content_side_by_side_are_each_told() {
    // eight threads copy files that hold the same: as each writes what it has
    // read, the others' reads of that content are on their way
    let (threads, each) = (8, 5);
    let mut rs: Vec<Record> = Vec::new();
    for round in 0..each {
        for t in 0..threads {
            let (n, at) = (round * threads + t, round * 160 + t * 20);
            for (op, dir, at) in [("GetObject", "in", at), ("PutObject", "out", at + 80)] {
                let mut r = rec(0, op, &format!("{dir}/{n}"), "same", 1 << 20);
                r.time = DateTime::from_timestamp_millis(1_700_000_000_000 + at as i64).unwrap();
                r.latency_ms = 79.0;
                rs.push(r);
            }
        }
    }
    rs.sort_by_key(|r| r.time);
    for (i, r) in rs.iter_mut().enumerate() {
        r.id = i as u64 + 1;
    }
    let o = found(&rs, "obs.copied").unwrap();
    assert_eq!(arg(&o, "n"), (threads * each).to_string());
}

#[test]
fn a_read_on_its_way_does_not_hide_what_a_key_was_seen_to_hold() {
    // a key read by one, and by another as the first writes the same back
    let mut rs: Vec<Record> = Vec::new();
    for i in 0..30u64 {
        for (n, op, at, ms) in [
            (1, "GetObject", 0, 50.0),
            (2, "GetObject", 55, 200.0),
            (3, "PutObject", 60, 50.0),
        ] {
            let mut r = rec(3 * i + n, op, &format!("k/{i}"), &format!("e{i}"), 1 << 20);
            r.time =
                DateTime::from_timestamp_millis(1_700_000_000_000 + (i * 300 + at) as i64).unwrap();
            r.latency_ms = ms;
            rs.push(r);
        }
    }
    assert_eq!(arg(&found(&rs, "obs.rewritten").unwrap(), "n"), "30");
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

/// Writers that each read a manifest for the ETag they then write it on: no
/// copy would do, and nothing is said of a key read again. The same reads
/// with no condition after them are.
#[test]
fn a_read_for_the_etag_a_write_goes_by_is_not_a_read_again() {
    let run = |condition: bool| -> Vec<Record> {
        // five writers at once, each reads, then each writes; one is taken
        (0..8u64)
            .flat_map(|round| {
                (0..10u64).map(move |n| {
                    let id = round * 10 + n + 1;
                    let kind = if n < 5 { "GetObject" } else { "PutObject" };
                    // what a round reads is what the round before left
                    let tag = if n < 5 { round } else { round + 1 };
                    let mut r = rec(id, kind, "t/manifest.json", &format!("{tag:032x}"), 900);
                    if n >= 5 && condition {
                        r.lists_mut()
                            .request_headers
                            .push(Header::new("if-match", format!("{round:032x}")));
                    }
                    if n > 5 && condition {
                        r.status = Some(412);
                    }
                    r
                })
            })
            .collect()
    };
    assert!(found(&run(true), "obs.hot").is_none());
    assert!(found(&run(false), "obs.hot").is_some());
    // each reads, asks with HEAD just before it writes, and writes on that:
    // neither is a read again, though all have read before one writes
    let looks = |condition: bool| -> Vec<Record> {
        (0..30u64)
            .map(|n| {
                let (kind, tag) = match n / 10 {
                    0 => ("GetObject", 1),
                    1 => ("HeadObject", 1),
                    _ => ("PutObject", 2),
                };
                let mut r = rec(n + 1, kind, "t/team.json", &format!("{tag:032x}"), 900);
                if n >= 20 && condition {
                    let on = Header::new("if-match", format!("{:032x}", 1));
                    r.lists_mut().request_headers.push(on);
                    r.status = Some(if n == 20 { 200 } else { 412 });
                }
                r
            })
            .collect()
    };
    let hot = |rs: &[Record]| {
        ["obs.hot", "obs.hot.mixed"]
            .iter()
            .any(|k| found(rs, k).is_some())
    };
    assert!(!hot(&looks(true)));
    // (nor is a look the check before the read another makes next)
    let turns: Vec<Record> = (0..40u64)
        .map(|n| {
            let (kind, tag) = [
                ("GetObject", 0),
                ("HeadObject", 0),
                ("GetObject", 0),
                ("PutObject", 1),
            ][if n == 0 { 0 } else { (n % 4) as usize }];
            let tag = n / 4 + tag;
            let mut r = rec(n + 1, kind, "t/team.json", &format!("{tag:032x}"), 900);
            if kind == "PutObject" {
                let on = Header::new("if-match", format!("{:032x}", tag - 1));
                r.lists_mut().request_headers.push(on);
            }
            r
        })
        .collect();
    assert!(found(&turns, "obs.headget.one").is_none());
    assert!(!hot(&turns));
    // one that checks, reads and saves in turn: its check is one too many
    let each: Vec<Record> = (turns.iter().enumerate())
        .filter(|(i, _)| i % 4 != 0)
        .map(|(_, r)| r.clone())
        .collect();
    assert!(found(&each, "obs.headget.one").is_some());
    assert!(hot(&looks(false)));
}

/// aiobotocore's requests sent by a package (s3fs) for a program with no
/// client of its own: no code for one. The program's own awaits get it.
#[test]
fn asyncio_code_is_for_a_program_that_awaits() {
    let run = |by: Option<&str>| -> Vec<Record> {
        (0..40)
            .map(|i| {
                let mut r = rec(
                    i + 1,
                    "GetObject",
                    &format!("in/{i}"),
                    &format!("{i:032x}"),
                    900,
                );
                let h = &mut r.lists_mut().request_headers;
                h.push(Header::new(
                    "user-agent",
                    "aiobotocore/3.10.0 md/Botocore#1.43.1",
                ));
                h.push(Header::new("x-sonde-caller", "job.py:7 main"));
                if let Some(by) = by {
                    h.push(Header::new("x-sonde-caller-by", by));
                }
                r
            })
            .collect()
    };
    let sdks = |rs: &[Record]| -> Vec<&'static str> {
        let o = found(rs, "obs.serial.reads")
            .or(found(rs, "obs.serial"))
            .unwrap();
        o.fixes.iter().map(|f| f.sdk).collect()
    };
    assert!(sdks(&run(None)).contains(&"python-asyncio"));
    let package = sdks(&run(Some("looked")));
    assert!(
        !package.iter().any(|s| s.starts_with("python")),
        "{package:?}"
    );
}

/// An upload's parts one after another, each read and hashed for 30 ms
/// before it is sent: none waits on the one before it, so they are one
/// chain; reads as far apart may each wait on what the last one held.
#[test]
fn parts_are_one_after_another_however_long_each_takes_to_hash() {
    let run = |op: &str| -> Vec<Record> {
        (0..24u64)
            .map(|i| {
                let mut r = rec(
                    i + 1,
                    op,
                    &format!("big/{}", i * u64::from(op != "UploadPart")),
                    "",
                    5 << 20,
                );
                r.time += chrono::Duration::milliseconds(i as i64 * 30);
                if op == "UploadPart" {
                    let q = &mut r.lists_mut().query;
                    q.push(("uploadId".into(), "u".into()));
                    q.push(("partNumber".into(), (i + 1).to_string().into()));
                }
                r
            })
            .collect()
    };
    assert!(found(&run("UploadPart"), "obs.serial").is_some());
    assert!(found(&run("GetObject"), "obs.serial").is_none());
}

/// Forty keys written, then read, the machine held up amid the writes: some
/// are in a chain before, and the reads of those wait for none here. They
/// go at once all the same: no rounds, as no key is read twice.
#[test]
fn reads_of_what_another_loop_wrote_are_no_rounds() {
    let mut records: Vec<Record> = (0..80u64)
        .map(|i| {
            let op = if i < 40 { "PutObject" } else { "GetObject" };
            let mut r = rec(i + 1, op, &format!("a/{}", i % 40), "", 9000);
            let line = if i < 40 {
                "job.py:4 main"
            } else {
                "job.py:6 main"
            };
            r.lists_mut().request_headers = vec![Header::new("x-sonde-caller", line)];
            r
        })
        .collect();
    for r in &mut records[15..] {
        r.time += chrono::Duration::milliseconds(400);
    }
    let serial: Vec<Observation> = observations(&records, &episodes(&records))
        .into_iter()
        .filter(|o| o.phrases[0].key == "obs.serial")
        .collect();
    assert_eq!(serial.len(), 2, "the writes and the reads: {serial:?}");
    for o in &serial {
        assert!(o.phrases.iter().all(|p| p.key != "obs.serial.rounds"));
    }
}
