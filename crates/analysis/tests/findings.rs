//! Findings added in 5.0, and how findings are ranked.

use chrono::DateTime;
use reqlog::Record;
use sonde_analysis::episode::{Observation, episodes, observations};

fn rec(id: u64, at_ms: i64, op: &str, key: Option<&str>, status: u16, latency: f64) -> Record {
    let method = match op {
        "HeadObject" => "HEAD",
        "PutObject" => "PUT",
        _ => "GET",
    };
    Record {
        id,
        time: DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
        method: method.into(),
        kind: op.into(),
        bucket: Some("b".into()),
        key: key.map(Into::into),
        status: Some(status),
        latency_ms: latency,
        request_bytes: Some(0).into(),
        response_bytes: Some(10).into(),
        ..Default::default()
    }
}

fn findings(recs: &[Record]) -> Vec<Observation> {
    observations(recs, &episodes(recs))
}

fn key(o: &Observation) -> &str {
    o.phrases[0].key
}

#[test]
fn a_head_before_each_get_is_a_request_too_many() {
    let mut recs = Vec::new();
    for i in 0..4u64 {
        let k = format!("data/{i}.parquet");
        recs.push(rec(
            i * 2 + 1,
            i as i64 * 1000,
            "HeadObject",
            Some(&k),
            200,
            5.0,
        ));
        recs.push(rec(
            i * 2 + 2,
            i as i64 * 1000 + 10,
            "GetObject",
            Some(&k),
            200,
            5.0,
        ));
    }
    let obs = findings(&recs);
    let f = obs
        .iter()
        .find(|o| key(o) == "obs.headget")
        .expect("HEAD then GET");
    assert_eq!(
        f.text,
        "4 objects under b/data/ were checked with HEAD and then read with GET: the GET alone answers both"
    );
    assert_eq!(
        f.saving.as_ref().unwrap().en(),
        "4 fewer requests (50% of the run)"
    );
}

#[test]
fn throttling_under_load_says_the_rate_it_was_refused_at() {
    // twenty reads a millisecond apart, three of the last answered 503: S3
    // refuses a prefix's requests past a rate (35.0: not "under 7 at once")
    let recs: Vec<Record> = (0..20u64)
        .map(|i| {
            rec(
                i + 1,
                i as i64,
                "GetObject",
                Some(&format!("k{i}")),
                if i >= 17 { 503 } else { 200 },
                200.0,
            )
        })
        .collect();
    let obs = findings(&recs);
    let f = obs
        .iter()
        .find(|o| key(o) == "obs.throttled")
        .expect("throttled");
    assert_eq!(f.level, "warn");
    assert_eq!(
        f.text,
        "3 requests throttled (503 SlowDown or 429), at about 19 requests a second to their prefix: keep under that rate, backing off with jitter on each 503"
    );
}

#[test]
fn throttling_without_load_is_about_the_rate() {
    let recs = [
        rec(1, 0, "GetObject", Some("k"), 503, 5.0),
        rec(2, 500, "GetObject", Some("k"), 200, 5.0),
    ];
    let obs = findings(&recs);
    assert!(
        obs.iter().any(|o| key(o) == "obs.throttled.rate"),
        "{obs:#?}"
    );
}

#[test]
fn a_request_far_slower_than_the_rest_is_no_finding() {
    // every run has a tail: the latency charts show it (18.0)
    let mut recs: Vec<Record> = (0..20u64)
        .map(|i| rec(i + 1, i as i64 * 100, "GetObject", Some("k"), 200, 8.0))
        .collect();
    recs.push(rec(21, 5_000, "GetObject", Some("big.bin"), 200, 3_250.0));
    assert!(findings(&recs).iter().all(|o| key(o) == "obs.hot"));
}

#[test]
fn warnings_come_first_then_the_findings_that_bear_on_more_requests() {
    let mut recs = Vec::new();
    let mut id = 0;
    let mut push = |r: fn(u64) -> Record| {
        id += 1;
        recs.push(r(id));
    };
    // a key read 12 times, a listing repeated 5 times, one throttled request
    for _ in 0..12 {
        push(|id| rec(id, id as i64 * 50, "GetObject", Some("hot"), 200, 5.0));
    }
    for _ in 0..5 {
        push(|id| rec(id, id as i64 * 50, "ListObjectsV2", None, 200, 5.0));
    }
    push(|id| rec(id, id as i64 * 50, "PutObject", Some("x"), 503, 5.0));
    let obs = findings(&recs);
    let order: Vec<&str> = obs.iter().map(key).collect();
    // (the write throttled and not sent again was never made: 56.0)
    assert_eq!(
        order[..2],
        ["obs.failed", "obs.throttled.rate"],
        "{order:?}"
    );
    let hot = order.iter().position(|k| *k == "obs.hot").unwrap();
    let listed = order.iter().position(|k| *k == "obs.listed").unwrap();
    assert!(hot < listed, "{order:?}");
    for w in obs.windows(2) {
        assert!(w[0].level == "warn" || w[1].level != "warn");
    }
}

#[test]
fn a_finding_whose_details_change_is_the_same_finding() {
    use sonde_analysis::profile::{RequestPrices, Run, compare_runs, profile};
    let run = |slow: &str| {
        let mut recs: Vec<Record> = (0..20u64)
            .map(|i| rec(i + 1, i as i64 * 100, "GetObject", Some("k"), 200, 8.0))
            .collect();
        recs.push(rec(21, 5_000, "GetObject", Some(slow), 200, 3_000.0));
        recs
    };
    let (a, b) = (run("x"), run("y"));
    let prices = RequestPrices::default();
    let (pa, pb) = (profile(&a, &prices), profile(&b, &prices));
    let (oa, ob) = (findings(&a), findings(&b));
    let c = compare_runs(&Run::of(&a, pa, oa), &Run::of(&b, pb, ob));
    assert!(c.resolved.is_empty() && c.appeared.is_empty(), "{c:?}");
}

#[test]
fn concurrent_uploads_to_one_key_each_get_their_own_create() {
    let q = |mut r: Record, kv: &[(&str, &str)]| {
        r.lists_mut().query = kv.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
        r
    };
    let mut recs = Vec::new();
    // create A, create B, then each upload's one part and its completion
    recs.push(q(
        rec(1, 0, "CreateMultipartUpload", Some("k"), 200, 5.0),
        &[("uploads", "")],
    ));
    recs.push(q(
        rec(2, 1, "CreateMultipartUpload", Some("k"), 200, 5.0),
        &[("uploads", "")],
    ));
    for (i, u) in ["a", "b", "c"].iter().enumerate() {
        let base = 10 + i as u64 * 10;
        if i == 2 {
            recs.push(q(
                rec(
                    base,
                    base as i64 - 1,
                    "CreateMultipartUpload",
                    Some("k"),
                    200,
                    5.0,
                ),
                &[("uploads", "")],
            ));
        }
        recs.push(q(
            rec(base + 1, base as i64, "UploadPart", Some("k"), 200, 5.0),
            &[("partNumber", "1"), ("uploadId", u)],
        ));
        recs.push(q(
            rec(
                base + 2,
                base as i64 + 1,
                "CompleteMultipartUpload",
                Some("k"),
                200,
                5.0,
            ),
            &[("uploadId", u)],
        ));
    }
    let obs = findings(&recs);
    let small = obs
        .iter()
        .find(|o| key(o) == "obs.small.parts")
        .expect("small uploads");
    // three uploads of three requests each: every create counted once
    assert_eq!(small.impact, 9, "{small:#?}");
}

#[test]
fn a_prefix_near_s3s_rate_per_prefix_is_named() {
    // 6,000 reads of one folder in a second: 55% of 11,000, no finding of its
    // rate (of so many small objects read one GET each, `obs.smallreads` alone)
    let reads = |n: u64| -> Vec<Record> {
        (0..n)
            .map(|i| {
                rec(
                    i + 1,
                    (i * 1000 / n) as i64,
                    "GetObject",
                    Some(&format!("logs/2026/{i}.json")),
                    200,
                    2.0,
                )
            })
            .collect()
    };
    let quiet = findings(&reads(6000));
    let kinds: Vec<&str> = quiet.iter().map(key).collect();
    assert_eq!(kinds, ["obs.smallreads"]);
    // 9,000: 81%, a warning
    let obs = findings(&reads(9000));
    let f = obs
        .iter()
        .find(|o| key(o) == "obs.prefixrate.reads")
        .expect("a hot prefix");
    assert_eq!(f.level, "warn");
    assert!(
        f.text
            .starts_with("b/logs/2026/ took up to 9,000 reads a second, 81% of the 11,000"),
        "{}",
        f.text
    );
    let recs: Vec<Record> = (0..3000u64)
        .map(|i| {
            rec(
                i + 1,
                (i / 3) as i64,
                "GetObject",
                Some(&format!("logs/2026/{i}.json")),
                200,
                2.0,
            )
        })
        .collect();
    let p = sonde_analysis::profile::profile(&recs, &Default::default());
    assert_eq!(p.prefixes[0].prefix, "b/logs/2026/");
    assert_eq!(p.prefixes[0].peak_reads, 3000);
    assert!(
        p.flows
            .iter()
            .any(|f| f.source == "GetObject" && f.target == "b/logs/2026/" && f.value == 3000)
    );
    assert!(
        p.flows
            .iter()
            .any(|f| f.source == "b/logs/2026/" && f.target == "ok")
    );
    assert_eq!(p.heat.iter().map(|c| c.n).sum::<usize>(), 3000);
}

#[test]
fn the_prefix_nearest_its_limit_is_named_first() {
    // three read prefixes at 27% of 11,000, one write prefix at 97% of 3,500
    let mut recs = Vec::new();
    let mut id = 0;
    for p in ["a", "b", "c"] {
        for i in 0..3000u64 {
            id += 1;
            recs.push(rec(
                id,
                (i / 3) as i64,
                "GetObject",
                Some(&format!("{p}/{i}")),
                200,
                1.0,
            ));
        }
    }
    for i in 0..3400u64 {
        id += 1;
        recs.push(rec(
            id,
            (i * 1000 / 3400) as i64,
            "PutObject",
            Some(&format!("w/{i}")),
            200,
            1.0,
        ));
    }
    let obs = findings(&recs);
    let hot: Vec<&Observation> = obs
        .iter()
        .filter(|o| key(o).starts_with("obs.prefixrate"))
        .collect();
    assert_eq!(
        key(hot[0]),
        "obs.prefixrate.writes",
        "{:#?}",
        hot.iter().map(|o| &o.text).collect::<Vec<_>>()
    );
    assert_eq!(hot[0].level, "warn");
}

#[test]
fn requests_one_after_another_are_a_chain_that_requests_at_once_would_shorten() {
    // 40 reads, each 20 ms, each starting as the one before ends
    let recs: Vec<Record> = (0..40u64)
        .map(|i| {
            rec(
                i + 1,
                i as i64 * 21,
                "GetObject",
                Some(&format!("k{i}")),
                200,
                20.0,
            )
        })
        .collect();
    let p = sonde_analysis::profile::profile(&recs, &Default::default());
    assert_eq!(p.chains.len(), 1);
    assert_eq!(p.chains[0].requests, 40);
    assert!(
        (p.chains[0].at_once_ms - 100.0).abs() < 1e-6,
        "{:?}",
        p.chains[0]
    );
    let obs = findings(&recs);
    let f = obs
        .iter()
        .find(|o| key(o) == "obs.serial")
        .expect("a chain");
    assert_eq!(
        f.text,
        "40 requests like b/k0 ran one after another for 839 ms, each after the one before: if each key is known before the one before it is answered, 8 at once would take about 100 ms"
    );
    // 800 ms waited, 100 ms at once (said as time of the run once ranked)
    assert!((f.saves_ms - 700.0).abs() < 1e-6, "{}", f.saves_ms);
    assert!(f.fixes.iter().any(|x| x.code.contains("get_object")));
    // the same reads 8 at a time make no chain
    let together: Vec<Record> = (0..40u64)
        .map(|i| {
            rec(
                i + 1,
                (i / 8) as i64 * 21,
                "GetObject",
                Some(&format!("k{i}")),
                200,
                20.0,
            )
        })
        .collect();
    assert!(
        sonde_analysis::profile::profile(&together, &Default::default())
            .chains
            .is_empty()
    );
}

/// 37.0: a loop whose requests a pool already sends eight at once is no
/// loop to send at once, whatever chains its requests fall into now and
/// then (36.0 found one, its count the timing's, and the verdict flipped);
/// and what separate chains of one loop take at once is each chain's own.
#[test]
fn a_loop_already_sent_at_once_is_none_and_each_chain_is_weighed_alone() {
    // 40 reads one after another, then 40 more of the same loop 8 at a time
    let mut recs: Vec<Record> = (0..40u64)
        .map(|i| {
            rec(
                i + 1,
                i as i64 * 21,
                "GetObject",
                Some(&format!("k{i}")),
                200,
                20.0,
            )
        })
        .collect();
    recs.extend((40..80u64).map(|i| {
        rec(
            i + 1,
            2000 + (i / 8) as i64 * 21,
            "GetObject",
            Some(&format!("k{i}")),
            200,
            20.0,
        )
    }));
    assert!(
        !findings(&recs).iter().any(|o| key(o) == "obs.serial"),
        "{:?}",
        findings(&recs).iter().map(|o| &o.text).collect::<Vec<_>>()
    );
    // a function called 5 times, each time 10 reads one after another
    // (100 ms each), its calls 50 ms apart: each call 2 waves at once,
    // 1 s in all; not 50 reads in 7 waves of the five calls together
    let mut calls = Vec::new();
    for c in 0..5u64 {
        for i in 0..10u64 {
            let id = c * 10 + i + 1;
            let at = c as i64 * 1100 + i as i64 * 101;
            calls.push(rec(
                id,
                at,
                "GetObject",
                Some(&format!("k{id}")),
                200,
                100.0,
            ));
        }
    }
    let p = sonde_analysis::profile::profile(&calls, &Default::default());
    assert_eq!(p.chains.len(), 5);
    let obs = findings(&calls);
    let f = obs.iter().find(|o| key(o) == "obs.serial").expect("a loop");
    assert!((f.saves_ms - 4000.0).abs() < 1e-6, "{}", f.saves_ms);
}

/// 37.0.1: the pool is seen whatever the bucket's name: one with digits in
/// it (`data-2024`) is in the shape as `data-{n}`, and was never matched to
/// its requests' own bucket, so the loop a pool sends at once was a finding.
#[test]
fn a_loop_already_sent_at_once_is_none_in_a_bucket_with_digits() {
    let mut recs: Vec<Record> = (0..80u64)
        .map(|i| {
            let at = if i < 40 {
                i as i64 * 21
            } else {
                2000 + (i / 8) as i64 * 21
            };
            let mut r = rec(i + 1, at, "GetObject", Some(&format!("k{i}")), 200, 20.0);
            r.bucket = Some("data-2024".into());
            r
        })
        .collect();
    assert!(
        !findings(&recs).iter().any(|o| key(o) == "obs.serial"),
        "{:?}",
        findings(&recs).iter().map(|o| &o.text).collect::<Vec<_>>()
    );
    // (and the 40 one after another alone are a loop in it)
    recs.truncate(40);
    assert!(findings(&recs).iter().any(|o| key(o) == "obs.serial"));
}

/// 37.0.1: a loop in `etl.py load` over `etl.py fetch`, which sends, with
/// `run.py main` calling `load`: the loop is known by the innermost frame
/// of the program, its caller in another file only appended (37.0's hooks
/// made it `run.py main`).
#[test]
fn a_loop_is_known_by_the_innermost_frame_not_one_further_out() {
    let recs: Vec<Record> = (0..40u64)
        .map(|i| {
            let mut r = rec(
                i + 1,
                i as i64 * 21,
                "GetObject",
                Some(&format!("k{i}")),
                200,
                20.0,
            );
            r.lists_mut().request_headers = vec![reqlog::Header::new(
                "x-sonde-caller",
                "etl.py:12 fetch < etl.py:20 load < run.py:5 main",
            )];
            r
        })
        .collect();
    let found = findings(&recs);
    let f = found
        .iter()
        .find(|o| key(o) == "obs.serial")
        .expect("a loop");
    assert!(f.identity.ends_with("|etl.py fetch"), "{}", f.identity);
}

#[test]
fn the_pages_of_one_listing_are_not_the_prefix_listed_again() {
    // ListObjects (v1) pages with a marker, as ListObjectsV2's with a token
    let page = |id: u64, op: &str, param: Option<(&str, &str)>| {
        let mut r = rec(id, id as i64 * 10, op, None, 200, 5.0);
        r.lists_mut().query = vec![("prefix".into(), "t/".into())];
        if let Some((k, v)) = param {
            r.lists_mut().query.push((k.into(), v.into()));
        }
        r
    };
    let mut recs = vec![page(1, "ListObjects", None)];
    for i in 2..=8u64 {
        recs.push(page(i, "ListObjects", Some(("marker", "t/k"))));
    }
    recs.push(page(9, "ListObjectsV2", None));
    for i in 10..=16u64 {
        recs.push(page(i, "ListObjectsV2", Some(("continuation-token", "x"))));
    }
    let found = findings(&recs);
    assert!(
        !found.iter().any(|o| key(o) == "obs.listed"),
        "{:?}",
        found.iter().map(key).collect::<Vec<_>>()
    );
    // five listings from the start are
    let again: Vec<Record> = (1..=5).map(|i| page(i, "ListObjects", None)).collect();
    assert!(findings(&again).iter().any(|o| key(o) == "obs.listed"));
}

fn put(id: u64, at_ms: i64, key: &str) -> Record {
    let mut r = rec(id, at_ms, "PutObject", Some(key), 200, 20.0);
    r.request_bytes = Some(100).into();
    r
}

/// 28.0 told requests one after another of polls, and its fix was a pool of
/// get_object whatever the requests were. 29.0 told them of those no other
/// finding took away (not a HEAD before each GET): sent at once is a change
/// of its own (30.0), weighed on all the requests it sends at once.
#[test]
fn requests_one_after_another_are_all_those_that_could_go_at_once() {
    // 40 objects, a HEAD then a GET each, one after another
    let mut recs = Vec::new();
    for i in 0..40u64 {
        let k = format!("in/{i}.csv");
        recs.push(rec(
            i * 2 + 1,
            i as i64 * 42,
            "HeadObject",
            Some(&k),
            200,
            20.0,
        ));
        recs.push(rec(
            i * 2 + 2,
            i as i64 * 42 + 21,
            "GetObject",
            Some(&k),
            200,
            20.0,
        ));
    }
    let obs = findings(&recs);
    let serial = obs
        .iter()
        .find(|o| key(o) == "obs.serial")
        .expect("a chain");
    // the 40 GETs: the HEADs each paired with its GET go with dropping them,
    // another change (36.0: the 40 HEADs too, counted by both)
    assert!(
        serial
            .text
            .starts_with("40 requests like b/in/0.csv ran one after another"),
        "{}",
        serial.text
    );
    // a key asked for again and again while not there is a poll, not a chain
    let polls: Vec<Record> = (0..40u64)
        .map(|i| {
            rec(
                i + 1,
                i as i64 * 21,
                "HeadObject",
                Some("out/_READY"),
                404,
                20.0,
            )
        })
        .collect();
    assert!(!findings(&polls).iter().any(|o| key(o) == "obs.serial"));
    // writes one after another: the fix writes at once
    let puts: Vec<Record> = (0..40u64)
        .map(|i| put(i + 1, i as i64 * 21, &format!("big/{i}.bin")))
        .collect();
    let obs = findings(&puts);
    let serial = obs
        .iter()
        .find(|o| key(o) == "obs.serial")
        .expect("a chain");
    let py = serial.fixes.iter().find(|f| f.sdk == "python").unwrap();
    assert!(
        py.code.contains("put_object") && !py.code.contains("get_object"),
        "{}",
        py.code
    );
}

/// One root cause, one diagnosis: 600 tiny objects written one each, then
/// each checked with HEAD and read with GET, one after another (the eval's
/// four findings of 28.0).
#[test]
fn findings_of_one_root_cause_are_one_diagnosis_saving_what_all_at_once_saves() {
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    let mut recs = Vec::new();
    let mut id = 0u64;
    let mut at = 0i64;
    for i in 0..600 {
        id += 1;
        recs.push(put(id, at, &format!("tiny/{i:04}.json")));
        at += 21;
    }
    for i in 0..600 {
        let k = format!("tiny/{i:04}.json");
        id += 1;
        recs.push(rec(id, at, "HeadObject", Some(&k), 200, 20.0));
        at += 21;
        id += 1;
        recs.push(rec(id, at, "GetObject", Some(&k), 200, 20.0));
        at += 21;
    }
    // and a config read again and again: a cause of its own
    for _ in 0..30 {
        id += 1;
        recs.push(rec(id, at, "GetObject", Some("conf.json"), 200, 2.0));
        at += 30;
    }
    let header = RunHeader::new(
        "aws",
        "https://s3",
        "us-east-1",
        Some("python3 job.py".into()),
    );
    let a = Analysis::of_records(&header, &recs, &Default::default());
    let kinds = |d: &sonde_analysis::fixes::Diagnosis| -> Vec<&str> {
        d.findings
            .iter()
            .map(|&i| a.observations[i].kind.as_str())
            .collect()
    };
    let first = &a.diagnoses[0];
    let mut members = kinds(first);
    members.sort_unstable();
    assert_eq!(
        members,
        ["obs.headget", "obs.small", "obs.smallreads"],
        "{:#?}",
        a.diagnoses
    );
    // the writes, then the reads back (each after its write), sent at once
    // save more than writing fewer objects alone: a change of its own (31.0)
    assert!(
        a.diagnoses.iter().any(|d| kinds(d) == ["obs.serial"]),
        "{:#?}",
        a.diagnoses
    );
    // the members keep their identities; the id is made of them
    assert_eq!(first.identities.len(), 3);
    assert!(first.id.starts_with("dx-"));
    // one saving, of them all at once: never more than the waiting, never their sum
    let sum: f64 = first
        .findings
        .iter()
        .map(|&i| a.observations[i].saves_ms)
        .sum();
    assert!(first.saves_ms > 0.0 && first.saves_ms <= a.profile.waiting_ms + 1e-6);
    assert!(first.saves_ms <= sum + 1e-6, "{} of {sum}", first.saves_ms);
    assert!(
        first.saving_text.starts_with('≈') && first.saving_text.contains(" of "),
        "{}",
        first.saving_text
    );
    // records, packed as lines: no tar shard beside a JSONL batch
    let head = &a.observations[first.findings[0]];
    assert!(head.fixes.iter().all(|f| !f.code.contains("tarfile")));
    // the config read is another diagnosis, after: it saves less time
    assert!(
        a.diagnoses[1..].iter().any(|d| kinds(d) == ["obs.hot"]),
        "{:#?}",
        a.diagnoses
    );
    // the same findings, the same id
    let again = Analysis::of_records(&header, &recs, &Default::default());
    assert_eq!(again.diagnoses[0].id, first.id);
}

/// 28.0 ranked money first: a poll saving a millionth of a dollar above
/// requests one after another saving most of the run.
#[test]
fn diagnoses_are_ranked_by_the_time_they_save() {
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    let mut recs: Vec<Record> = (0..60u64)
        .map(|i| {
            rec(
                i + 1,
                i as i64 * 101,
                "GetObject",
                Some(&format!("data/{i}")),
                200,
                100.0,
            )
        })
        .collect();
    // 200 small writes, quick: cheap in time, dear in money
    for i in 0..200u64 {
        recs.push(put(61 + i, 7000 + i as i64 * 3, &format!("out/{i}.json")));
        recs.last_mut().unwrap().latency_ms = 1.0;
    }
    let header = RunHeader::new(
        "aws",
        "https://s3",
        "us-east-1",
        Some("python3 job.py".into()),
    );
    let a = Analysis::of_records(&header, &recs, &Default::default());
    let head = |d: &sonde_analysis::fixes::Diagnosis| a.observations[d.findings[0]].kind.as_str();
    let order: Vec<&str> = a.diagnoses.iter().map(head).collect();
    assert_eq!(order.first(), Some(&"obs.serial"), "{order:?}");
    assert!(order.contains(&"obs.small"), "{order:?}");
    // the money of the writes is under a cent: not said
    let small = a.diagnoses.iter().find(|d| head(d) == "obs.small").unwrap();
    assert!(!small.saving_text.contains("USD"), "{}", small.saving_text);
    // packed, the same bytes are uploaded still: only the round trips go
    let small = a
        .observations
        .iter()
        .find(|o| o.kind == "obs.small")
        .unwrap();
    assert!(small.keeps_bytes);
}

/// On the demo store, whose times say little, requests one after another
/// are no warning (35.0 warned of them). The plan is ranked by time there
/// too, its times said indicative: 38.0 ranked it by money, and sent an
/// agent to test fixtures' writes before a loop saving twice their time.
#[test]
fn on_the_demo_store_a_finding_of_time_alone_is_no_warning_and_ranks_by_time() {
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    let mut recs: Vec<Record> = (0..60u64)
        .map(|i| {
            rec(
                i + 1,
                i as i64 * 101,
                "GetObject",
                Some(&format!("data/{i}")),
                200,
                100.0,
            )
        })
        .collect();
    for i in 0..200u64 {
        recs.push(put(61 + i, 7000 + i as i64 * 3, &format!("out/{i}.json")));
        recs.last_mut().unwrap().latency_ms = 1.0;
    }
    let header = RunHeader::new("demo", "http://demo", "", Some("python3 job.py".into()));
    let a = Analysis::of_records(&header, &recs, &Default::default());
    let head = |d: &sonde_analysis::fixes::Diagnosis| a.observations[d.findings[0]].kind.as_str();
    let order: Vec<&str> = a.diagnoses.iter().map(head).collect();
    assert_eq!(order, ["obs.serial", "obs.small"], "{order:?}");
    let serial = &a.diagnoses[0];
    assert_eq!(serial.level, "info");
    assert!(a.observations.iter().all(|o| o.level == "info"));
}

/// The time account: the program's own time, the round trips, and on the
/// demo store, times said as indicative.
#[test]
fn a_run_says_where_its_time_went() {
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    // 10 requests of 10 ms, 100 ms apart: 100 ms of 910 waiting
    let recs: Vec<Record> = (0..10u64)
        .map(|i| {
            rec(
                i + 1,
                i as i64 * 100,
                "GetObject",
                Some(&format!("k{i}")),
                200,
                10.0,
            )
        })
        .collect();
    let demo = RunHeader::new("demo", "http://demo", "", Some("python3 job.py".into()));
    let a = Analysis::of_records(&demo, &recs, &Default::default());
    let t = a.time.unwrap();
    assert_eq!((t.wall_ms, t.waiting_ms, t.most), (910.0, 100.0, "program"));
    // the program's own work said once, by what limits the run; the demo's
    // times said indicative once, on the time account's line
    let l = a.limit.unwrap();
    assert_eq!(l.kind, "program");
    assert!(!l.text.contains("indicative"), "{}", l.text);
    assert_eq!(
        t.text,
        "first request to last 910 ms: your program's own 810 ms (89%) · waiting on the store 100 ms (10 requests, median 10 ms) (the demo store's times are indicative)"
    );
    // a log's times, to the second: none said
    let mut log = RunHeader::new("aws", "", "", Some("imported".into()));
    log.whole_seconds = true;
    assert!(
        Analysis::of_records(&log, &recs, &Default::default())
            .time
            .is_none()
    );
}

/// 31.0's eval: one listing of the bucket before 100 uploads one after
/// another held every upload after it, each after the one before, and the
/// finding was gone. A request that needs one before it waits for that one
/// alone: those that need it go at once among themselves, one wave after.
#[test]
fn requests_that_need_one_before_them_go_at_once_after_it() {
    let lat = 50.0;
    let serial_ms = |recs: &[Record]| {
        findings(recs)
            .iter()
            .find(|o| key(o) == "obs.serial")
            .map(|o| o.saves_ms)
    };
    let uploads = |from: u64| -> Vec<Record> {
        (0..100u64)
            .map(|i| {
                let mut r = rec(
                    i + from,
                    (i + from) as i64 * 51,
                    "PutObject",
                    None,
                    200,
                    lat,
                );
                r.key = Some(format!("out/{i}.bin").into());
                r
            })
            .collect()
    };
    // alone: 100 × 50 ms, 13 waves of 8 at once
    assert_eq!(serial_ms(&uploads(1)), Some(4350.0));
    // after a listing of the bucket: the listing, then the same waves
    let mut listed = vec![rec(0, 0, "ListObjectsV2", None, 200, lat)];
    listed.extend(uploads(1));
    assert_eq!(serial_ms(&listed), Some(4350.0));
    // each key written and read back: the writes at once, then the reads
    let back: Vec<Record> = (0..50u64)
        .flat_map(|i| {
            let k = format!("out/{i}.bin");
            [
                rec(
                    2 * i + 1,
                    (2 * i) as i64 * 51,
                    "PutObject",
                    Some(&k),
                    200,
                    lat,
                ),
                rec(
                    2 * i + 2,
                    (2 * i + 1) as i64 * 51,
                    "GetObject",
                    Some(&k),
                    200,
                    lat,
                ),
            ]
        })
        .collect();
    // 100 × 50 ms waited, 2 × 7 waves at once
    assert_eq!(serial_ms(&back), Some(5000.0 - 700.0));
    // a manifest read and written back each time round a loop holds back
    // its own requests, one after another, not the loop's other reads: those
    // (another shape of key) are a loop of their own, the manifest's never
    // at once (36.0)
    let mut kv = Vec::new();
    for i in 0..20u64 {
        for (op, k) in [
            ("GetObject", "manifest".to_string()),
            ("GetObject", format!("data/{i}")),
            ("PutObject", "manifest".to_string()),
        ] {
            let id = kv.len() as u64 + 1;
            kv.push(rec(id, id as i64 * 51, op, Some(&k), 200, lat));
        }
    }
    // the 20 reads waited 1 s, in 3 waves at once
    assert_eq!(serial_ms(&kv), Some(1000.0 - 150.0));
}

/// 35.0's audit: 80 records of 8 B written one PUT each, an object a
/// folder (`out/part-NNNN/rec.json`), were no finding (it asked for folders
/// of two or more), though nearly all the run's cost. Small objects of one
/// shape of key are a kind of them, whatever their folders; two config
/// files side by side are not.
#[test]
fn small_objects_one_a_folder_are_small_files_and_a_few_configs_are_not() {
    let mut recs: Vec<Record> = (0..80u64)
        .map(|i| {
            let mut r = put(i + 1, i as i64 * 10, &format!("out/part-{i:04}/rec.json"));
            r.request_bytes = Some(8).into();
            r
        })
        .collect();
    for (i, k) in ["cfg/a", "cfg/b"].iter().enumerate() {
        let mut r = put(81 + i as u64, 900 + i as i64, k);
        r.request_bytes = Some(1).into();
        recs.push(r);
    }
    let obs = findings(&recs);
    let small = obs
        .iter()
        .find(|o| key(o) == "obs.small")
        .unwrap_or_else(|| panic!("{obs:#?}"));
    assert_eq!(small.impact, 80, "{}", small.text);
    assert_eq!(small.saves_requests, 79, "{}", small.text);
    assert!(small.text.contains("b/out/"), "{}", small.text);
}

/// 35.0's audit: each diagnosis was ranked and said by what it saves
/// alone, so sending requests at once and packing the small files they are
/// counted each other's requests. Ranked greedily, each says what it adds
/// after those above it: together they save what all of them at once do.
#[test]
fn each_diagnosis_saves_what_it_adds_after_those_above_it() {
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    let mut recs = Vec::new();
    let mut at = 0i64;
    for i in 0..100u64 {
        let mut r = put(i + 1, at, &format!("out/{i:04}.json"));
        r.request_bytes = Some(100).into();
        recs.push(r);
        at += 21;
    }
    for i in 0..30u64 {
        recs.push(rec(
            101 + i,
            at,
            "GetObject",
            Some(&format!("in/{i}.bin")),
            200,
            20.0,
        ));
        at += 21;
    }
    let header = RunHeader::new(
        "aws",
        "https://s3",
        "us-east-1",
        Some("python3 job.py".into()),
    );
    let a = Analysis::of_records(&header, &recs, &Default::default());
    assert_eq!(a.diagnoses.len(), 2, "{:#?}", a.diagnoses);
    let (first, second) = (&a.diagnoses[0], &a.diagnoses[1]);
    let alone = |d: &sonde_analysis::fixes::Diagnosis| a.observations[d.findings[0]].saves_ms;
    // the small files and their PUTs sent at once (one loop, 36.0) are one
    // diagnosis, saving less than the two alone added up: they count the
    // same requests
    let sum: f64 = first
        .findings
        .iter()
        .map(|&i| a.observations[i].saves_ms)
        .sum();
    assert_eq!(first.findings.len(), 2, "{first:#?}");
    assert!(first.saves_ms < sum - 1.0, "{first:#?}");
    assert!(first.saves_ms >= second.saves_ms, "{:#?}", a.diagnoses);
    // the reads, another loop, touch none of its requests: they add what
    // they save alone, not said to be after the changes above
    assert!((second.saves_ms - alone(second)).abs() < 1.0, "{second:#?}");
    assert!(
        !second.saving_text.contains("after"),
        "{}",
        second.saving_text
    );
    // their savings add up to all of them at once
    let w = a.what_if.as_ref().unwrap();
    let all = w.waiting_ms.map(|(x, y)| x - y).unwrap();
    assert!(
        (first.saves_ms + second.saves_ms - all).abs() < 1.0,
        "{} + {} against {all}",
        first.saves_ms,
        second.saves_ms
    );
}

/// 35.1's eval: HEAD then GET of one object again and again was said as
/// "6 objects under b/ were checked": one object, said as the object, and
/// the key read again says its HEADs apart from its reads.
#[test]
fn one_object_checked_again_and_again_is_said_as_that_object() {
    let mut recs = Vec::new();
    for i in 0..6u64 {
        recs.push(rec(
            i * 2 + 1,
            i as i64 * 100,
            "HeadObject",
            Some("conf.json"),
            200,
            5.0,
        ));
        recs.push(rec(
            i * 2 + 2,
            i as i64 * 100 + 10,
            "GetObject",
            Some("conf.json"),
            200,
            5.0,
        ));
    }
    let obs = findings(&recs);
    let f = obs
        .iter()
        .find(|o| key(o) == "obs.headget.one")
        .unwrap_or_else(|| panic!("{obs:#?}"));
    assert_eq!(
        f.text,
        "b/conf.json was checked with HEAD and then read with GET 6 times: the GET alone answers both"
    );
    assert_eq!(f.kind, "obs.headget");
    // checked with HEAD alone (no GET after): those are the key's own
    let mut recs = Vec::new();
    for i in 0..12u64 {
        let op = if i >= 8 { "HeadObject" } else { "GetObject" };
        recs.push(rec(i + 1, i as i64 * 100, op, Some("conf.json"), 200, 5.0));
    }
    let obs = findings(&recs);
    let hot = obs
        .iter()
        .find(|o| o.kind == "obs.hot")
        .unwrap_or_else(|| panic!("{obs:#?}"));
    assert_eq!(key(hot), "obs.hot.mixed", "{}", hot.text);
    assert!(hot.text.contains("checked with HEAD"), "{}", hot.text);
}

/// 35.1's eval: two findings of the same objects made by different lines
/// (small writes in one file, their reads back in another) were one
/// diagnosis, "one root cause". Findings are one diagnosis only where they
/// share a line of the program, when the lines are known.
#[test]
fn findings_of_the_same_objects_from_other_lines_are_two_diagnoses() {
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    let at = |mut r: Record, place: &str| {
        r.lists_mut().request_headers = vec![reqlog::Header::new("x-sonde-caller", place)];
        r
    };
    let mut recs = Vec::new();
    let (mut id, mut t) = (0u64, 0i64);
    for i in 0..600 {
        id += 1;
        recs.push(at(
            put(id, t, &format!("tiny/{i:04}.json")),
            "write.py:5 save",
        ));
        t += 21;
    }
    for i in 0..600 {
        let k = format!("tiny/{i:04}.json");
        id += 1;
        recs.push(at(
            rec(id, t, "HeadObject", Some(&k), 200, 20.0),
            "read.py:9 load",
        ));
        t += 21;
        id += 1;
        recs.push(at(
            rec(id, t, "GetObject", Some(&k), 200, 20.0),
            "read.py:9 load",
        ));
        t += 21;
    }
    let header = RunHeader::new(
        "aws",
        "https://s3",
        "us-east-1",
        Some("python3 job.py".into()),
    );
    let a = Analysis::of_records(&header, &recs, &Default::default());
    let of = |kind: &str| {
        a.diagnoses
            .iter()
            .position(|d| d.findings.iter().any(|&i| a.observations[i].kind == kind))
            .unwrap_or_else(|| panic!("{kind} in {:#?}", a.diagnoses))
    };
    assert_ne!(of("obs.small"), of("obs.headget"), "{:#?}", a.diagnoses);
}

/// An upload a store that is not AWS refused for the checksum a newer SDK
/// adds unasked (`obs.checksum`), read back from a run's file as `show`
/// reads it: one warning with the fix for the SDK; none for AWS, for a
/// refusal about something else, or for an SDK that sent no checksum.
#[test]
fn a_checksum_a_store_refuses_is_a_warning_with_the_sdks_setting() {
    let ua = |features: &str| {
        reqlog::Lists {
            request_headers: vec![reqlog::Header {
                name: "User-Agent".into(),
                value: format!(
                    "Boto3/1.36.2 md/Botocore#1.36.2 ua/2.1 os/linux lang/python#3.12 m/{features}"
                )
                .into(),
            }],
            ..Default::default()
        }
        .into()
    };
    let refused = |id: u64, url: &str, code: &str, features: &str| {
        Record {
        lists: ua(features),
        rare: reqlog::Rare {
            url: url.into(),
            error_body: Some(format!(
                "<Error><Code>{code}</Code><Message>x-amz-checksum-crc32 is not supported</Message></Error>"
            )),
            ..Default::default()
        }
        .into(),
        ..rec(id, id as i64 * 10, "PutObject", Some(&format!("out/{id}.json")), 400, 5.0)
    }
    };
    let store = "http://minio.local:9000/b/out/x.json";
    let dir = tempfile::tempdir().unwrap();
    let read_back_from = |url: &str, records: &[Record]| -> Vec<Observation> {
        use reqlog::Sink;
        let path = dir.path().join("checksum.sonde");
        let header = sonde_analysis::run::RunHeader::new("e", url, "r", None);
        let w = sonde_analysis::run::RunWriter::create(&path, &header).unwrap();
        for r in records {
            w.write(r);
        }
        w.flush().unwrap();
        let run = sonde_analysis::run::RunFile::open_lean(&path).unwrap();
        let eps = episodes(&run.records);
        sonde_analysis::episode::observations_of(&run.header, &run.records, &eps)
    };
    let read_back = |records: &[Record]| read_back_from("http://minio.local:9000", records);
    let recs: Vec<Record> = (1..=3)
        .map(|i| refused(i, store, "InvalidArgument", "E,U,Z"))
        .collect();
    let obs = read_back(&recs);
    let f = obs
        .iter()
        .find(|o| key(o) == "obs.checksum")
        .expect("a checksum refused");
    assert_eq!(f.level, "warn");
    assert!(
        f.text.starts_with(
            "3 uploads refused by the store (InvalidArgument) for the CRC32 checksum the SDK adds unasked"
        ),
        "{}",
        f.text
    );
    assert_eq!(f.identity, "obs.checksum|");
    let fixes = sonde_analysis::fixes::for_key("obs.checksum");
    let fix = sonde_analysis::fixes::for_sdk(&fixes, Some("boto3 1.36.2")).unwrap();
    assert!(
        fix.code
            .contains("request_checksum_calculation=\"when_required\""),
        "{}",
        fix.code
    );
    assert_eq!(
        ["python", "python-asyncio", "java", "go", "js", "rust-aws"],
        *fixes.iter().map(|f| f.sdk).collect::<Vec<_>>()
    );
    // AWS, a refusal about something else, no checksum sent: no finding
    let aws = "https://b.s3.us-east-1.amazonaws.com/out/1.json";
    let to_aws = [refused(1, aws, "InvalidArgument", "E,U")];
    assert!(
        !read_back_from("https://s3.us-east-1.amazonaws.com", &to_aws)
            .iter()
            .any(|o| key(o) == "obs.checksum")
    );
    // (read whole, a record says its own URL)
    assert!(!findings(&to_aws).iter().any(|o| key(o) == "obs.checksum"));
    for recs in [
        vec![Record {
            rare: reqlog::Rare {
                url: store.into(),
                error_body: Some("<Error><Code>EntityTooSmall</Code></Error>".into()),
                ..Default::default()
            }
            .into(),
            ..refused(1, store, "", "E,U")
        }],
        vec![refused(1, store, "InvalidArgument", "E,Z")],
        // an InvalidArgument of a checksummed upload about something else
        vec![Record {
            rare: reqlog::Rare {
                url: store.into(),
                error_body: Some(
                    "<Error><Code>InvalidArgument</Code><Message>Invalid storage class.</Message></Error>"
                        .into(),
                ),
                ..Default::default()
            }
            .into(),
            ..refused(1, store, "", "E,U")
        }],
    ] {
        assert!(
            !read_back(&recs).iter().any(|o| key(o) == "obs.checksum"),
            "{:?}",
            recs[0].rare
        );
    }
    // a 501 is the store's own word that it does not take it
    let mut r = refused(1, store, "NotImplemented", "E,W");
    r.status = Some(501);
    let obs = read_back(&[r]);
    let f = obs.iter().find(|o| key(o) == "obs.checksum").unwrap();
    assert!(f.text.contains("CRC64NVME"), "{}", f.text);
    // a 501 of an operation that requires its checksum (DeleteObjects, a
    // bucket's lifecycle): the store has no such operation, and no setting
    // of the SDK's changes that (36.0: a warning)
    for op in ["DeleteObjects", "PutBucketLifecycleConfiguration"] {
        let mut r = refused(1, store, "NotImplemented", "E,U");
        r.status = Some(501);
        r.kind = op.into();
        r.method = if op == "DeleteObjects" { "POST" } else { "PUT" }.into();
        assert!(
            !read_back(&[r]).iter().any(|o| key(o) == "obs.checksum"),
            "{op}"
        );
    }
}

/// 37.0: a program whose every request met NoSuchBucket had no finding
/// and no word of why; what limits it says the bucket is not there, and on
/// the demo store which buckets are.
#[test]
fn a_run_whose_every_request_failed_says_why() {
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    let recs: Vec<Record> = (1..=3u64)
        .map(|i| {
            let mut r = rec(i, i as i64 * 10, "GetObject", Some("k"), 404, 5.0);
            r.bucket = Some("nosuchbucket".into());
            r.rare_mut().error_body =
                Some("<Error><Code>NoSuchBucket</Code><Message>x</Message></Error>".into());
            r
        })
        .collect();
    let mut h = RunHeader::new(
        "demo",
        "http://127.0.0.1:1",
        "r",
        Some("python etl.py".into()),
    );
    let a = Analysis::of_records(&h, &recs, &Default::default());
    let text = &a.limit.as_ref().expect("a limit").text;
    assert!(
        text.contains("every request failed: no bucket nosuchbucket on the store (NoSuchBucket): the demo store has the buckets demo and demo-large, and any the program creates (CreateBucket)"),
        "{text}"
    );
    // elsewhere, the bucket alone; another failure, its code
    h.endpoint = "minio".into();
    let a = Analysis::of_records(&h, &recs, &Default::default());
    assert!(!a.limit.as_ref().unwrap().text.contains("demo-large"));
    let denied: Vec<Record> = (1..=3u64)
        .map(|i| {
            let mut r = rec(i, i as i64 * 10, "GetObject", Some("k"), 403, 5.0);
            r.rare_mut().error_body = Some("<Error><Code>AccessDenied</Code></Error>".into());
            r
        })
        .collect();
    let a = Analysis::of_records(&h, &denied, &Default::default());
    assert!(
        a.limit
            .as_ref()
            .unwrap()
            .text
            .contains("every request failed (AccessDenied)"),
        "{}",
        a.limit.as_ref().unwrap().text
    );
    // no answer at all (a TLS failure, a store gone): no code to say, and
    // never "(0)" (39.0); why is said on its own line
    let lost: Vec<Record> = (1..=3u64)
        .map(|i| {
            let mut r = rec(i, i as i64 * 10, "GetObject", Some("k"), 200, 5.0);
            r.status = None;
            r.rare_mut().transport_error = Some("connection refused".into());
            r
        })
        .collect();
    let a = Analysis::of_records(&h, &lost, &Default::default());
    let l = a.limit.as_ref().expect("a limit");
    assert!(!l.text.contains("every request failed"), "{}", l.text);
    // (41.0: the store never reached is the limit's why, for `-f json` too)
    assert_eq!((l.kind, l.why), ("failed", Some("unreachable")), "{l:?}");
    assert!(l.text.starts_with("sonde could not reach"), "{}", l.text);
    // what is said in place of the limit: the failure, the demo's buckets
    // after it; the limit is `failed`, never the program's own work (41.0)
    h.endpoint = "demo".into();
    let a = Analysis::of_records(&h, &recs, &Default::default());
    let l = a.limit.as_ref().expect("a limit");
    assert_eq!((l.kind, l.why), ("failed", Some("noBucket")), "{l:?}");
    let keys: Vec<&str> = l.phrases.iter().map(|p| p.key).collect();
    assert_eq!(keys, ["limit.noBucket", "limit.demoBuckets"]);
    assert!(
        l.text.starts_with("every request failed: no bucket"),
        "{}",
        l.text
    );
    // eval40 G7: an invalid name beside NoSuchBucket is not "no bucket":
    // its codes are said
    h.endpoint = "moto".into();
    let mut mixed = recs.clone();
    mixed[0].status = Some(400);
    mixed[0].rare_mut().error_body = Some("<Error><Code>InvalidBucketName</Code></Error>".into());
    let a = Analysis::of_records(&h, &mixed, &Default::default());
    let l = a.limit.as_ref().unwrap();
    assert!(
        l.text
            .contains("every request failed (InvalidBucketName, NoSuchBucket)"),
        "{}",
        l.text
    );
    assert_eq!((l.kind, l.why), ("failed", Some("allFailed")));
    // one went through: the limit is what it was, no word of every one failing
    let mut some = mixed.clone();
    some[1].status = Some(200);
    some[1].rare_mut().error_body = None;
    let a = Analysis::of_records(&h, &some, &Default::default());
    let l = a.limit.as_ref().unwrap();
    assert!(
        l.why.is_none() && !l.text.contains("every request"),
        "{l:?}"
    );
}

/// Small objects stored in Intelligent-Tiering (38.0): under 128 KiB it
/// never moves them to a cheaper tier. Asked for by the PUT's class, or
/// the bucket's default (S3, 2026-11-29) as the run shows it: a
/// `PutBucketDefaultStorageClass`, or a read naming the class of a key
/// written without one. `obs.small` says it.
#[test]
fn small_objects_in_intelligent_tiering_are_said_never_to_tier_down() {
    use reqlog::Header;
    let puts = |class: Option<&str>| -> Vec<Record> {
        (0..60u64)
            .map(|i| {
                let mut r = put(i + 10, i as i64 * 10, &format!("out/{i}.json"));
                if let Some(c) = class {
                    r.lists_mut()
                        .request_headers
                        .push(Header::new("x-amz-storage-class", c));
                }
                r
            })
            .collect()
    };
    let read_back = |class: Option<&str>| {
        let mut r = rec(100, 5_000, "GetObject", Some("out/0.json"), 200, 5.0);
        if let Some(c) = class {
            r.lists_mut()
                .response_headers
                .push(Header::new("x-amz-storage-class", c));
        }
        r
    };
    let note = |recs: &[Record]| -> Option<String> {
        let obs = findings(recs);
        let small = obs.iter().find(|o| key(o) == "obs.small").expect("small");
        assert_eq!(small.phrases.len() > 1, small.text.contains("128 KiB"));
        small.phrases.get(1).map(|p| p.key.to_string())
    };
    // asked for
    assert_eq!(
        note(&puts(Some("INTELLIGENT_TIERING"))).as_deref(),
        Some("obs.small.tiering.asked")
    );
    // the bucket's default, read back
    let mut recs = puts(None);
    recs.push(read_back(Some("INTELLIGENT_TIERING")));
    assert_eq!(note(&recs).as_deref(), Some("obs.small.tiering.default"));
    let small = findings(&recs)
        .into_iter()
        .find(|o| key(o) == "obs.small")
        .unwrap();
    assert!(
        small
            .text
            .ends_with("; they took the bucket's default class, INTELLIGENT_TIERING, which never moves an object under 128 KiB to a cheaper tier: send small objects with x-amz-storage-class STANDARD"),
        "{}",
        small.text
    );
    // the bucket's default, set by the run
    let mut recs = puts(None);
    let mut set = rec(1, -100, "PutBucketDefaultStorageClass", None, 200, 5.0);
    set.method = "PUT".into();
    set.rare_mut().request_body = Some(
        "<DefaultStorageClassConfiguration><DefaultStorageClass>INTELLIGENT_TIERING</DefaultStorageClass></DefaultStorageClassConfiguration>".into(),
    );
    recs.insert(0, set);
    assert_eq!(note(&recs).as_deref(), Some("obs.small.tiering.default"));
    // Standard, read back with no class named; another class asked for; nothing known
    let mut recs = puts(None);
    recs.push(read_back(None));
    assert_eq!(note(&recs), None);
    assert_eq!(note(&puts(Some("STANDARD"))), None);
    assert_eq!(note(&puts(None)), None);
}

/// 39.0: a run whose every request failed said "limited by your program's
/// own work" in the app, and why only in `sonde run`'s own lines: the
/// store refusing the keys sonde signs with, sonde refusing an unsigned
/// request, a store never reached are said where the limit is, in the CLI
/// and the app alike.
#[test]
fn every_request_failed_for_keys_sonde_refused_or_a_store_away_is_said_whole() {
    use reqlog::Header;
    use sonde_analysis::run::RunHeader;
    use sonde_analysis::view::Analysis;
    let h = RunHeader::new(
        "badkey",
        "http://127.0.0.1:5000",
        "r",
        Some("python etl.py".into()),
    );
    let of = |status: u16, body: &str, sonde: bool| -> Vec<Record> {
        (1..=2u64)
            .map(|i| {
                let mut r = rec(i, i as i64 * 10, "GetObject", Some("k"), status, 5.0);
                r.rare_mut().error_body = Some(body.into());
                if sonde {
                    r.lists_mut()
                        .response_headers
                        .push(Header::new("x-sonde-proxy", "refused"));
                }
                r
            })
            .collect()
    };
    let keys = of(403, "<Error><Code>InvalidAccessKeyId</Code></Error>", false);
    let a = Analysis::of_records(&h, &keys, &Default::default());
    let l = a.limit.as_ref().unwrap();
    assert!(
        l.phrases.iter().any(|p| p.key == "limit.keysRefused"),
        "{}",
        l.text
    );
    assert!(
        l.text.contains("every request failed (InvalidAccessKeyId): the store refused the keys sonde signed with for badkey"),
        "{}",
        l.text
    );
    // eval41 A4: `-f json`'s limit says it too, never `program`
    assert_eq!((l.kind, l.why), ("failed", Some("keysRefused")), "{l:?}");
    // the demo store's keys are sonde's own: never said of it
    let demo = RunHeader::new("demo", "http://127.0.0.1:1", "r", None);
    let a = Analysis::of_records(&demo, &keys, &Default::default());
    assert!(
        !a.limit
            .unwrap()
            .phrases
            .iter()
            .any(|p| p.key == "limit.keysRefused")
    );
    // sonde refused them: its reason, not "(403)"
    let unsigned = of(
        403,
        "sonde refused the request: it is not signed: give the program the keys sonde set (AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY)",
        true,
    );
    let a = Analysis::of_records(&h, &unsigned, &Default::default());
    let text = &a.limit.as_ref().unwrap().text;
    assert!(
        text.contains("every request failed: sonde refused it: it is not signed: give the program the keys sonde set"),
        "{text}"
    );
    assert_eq!(a.limit.as_ref().unwrap().why, Some("refused"));
    // nothing answered: the store away, as a phrase the app says as the run's head
    let lost: Vec<Record> = (1..=2u64)
        .map(|i| {
            let mut r = rec(i, i as i64 * 10, "GetObject", Some("k"), 200, 5.0);
            r.status = None;
            r.rare_mut().transport_error =
                Some("tcp connect error: Connection refused (os error 111)".into());
            r
        })
        .collect();
    let a = Analysis::of_records(&h, &lost, &Default::default());
    let u = a.unreachable.as_ref().expect("unreachable");
    assert_eq!(u.key, "unreachable");
    assert_eq!(
        sonde_analysis::signals::unreachable_said(u, &h.endpoint),
        "sonde could not reach http://127.0.0.1:5000: connection refused; `sonde endpoints test badkey` says what is wrong"
    );
    let v = a.view("p", &h);
    assert_eq!(v["unreachable"]["key"], "unreachable");
}
