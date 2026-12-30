//! The plan's numbers (30.0): the time a change saves on a run of requests at
//! once, requests sent at once weighed on their own, what is wrong before
//! what is slow, and a run's time said as whose it was.

use chrono::DateTime;
use reqlog::{Header, Record};
use sonde_analysis::profile::RequestPrices;
use sonde_analysis::run::RunHeader;
use sonde_analysis::view::Analysis;

/// A request started `at_us` after the run began, taking `ms`.
fn rec(id: u64, at_us: i64, ms: f64, op: &str, key: &str) -> Record {
    let method = match op {
        "PutObject" => "PUT",
        "HeadObject" => "HEAD",
        _ => "GET",
    };
    Record {
        id,
        time: DateTime::from_timestamp_micros(1_700_000_000_000_000 + at_us).unwrap(),
        method: method.into(),
        kind: op.into(),
        bucket: Some("lake".into()),
        key: Some(key.into()),
        status: Some(200),
        latency_ms: ms,
        request_bytes: Some(if method == "PUT" { 600 } else { 0 }).into(),
        response_bytes: Some(if method == "PUT" { 0 } else { 2000 }).into(),
        ..Default::default()
    }
}

fn analysed_as(command: Option<&str>, rs: &[Record]) -> Analysis {
    let h = RunHeader::new("e", "http://e", "us-east-1", command.map(String::from));
    Analysis::of_records(&h, rs, &RequestPrices::default())
}

fn analysed(rs: &[Record]) -> Analysis {
    analysed_as(Some("python3 job.py"), rs)
}

/// The head finding's kind of each diagnosis, in order.
fn heads(a: &Analysis) -> Vec<&str> {
    a.diagnoses
        .iter()
        .map(|d| a.observations[d.findings[0]].kind.as_str())
        .collect()
}

/// Requests one after another, 2 ms of the program's own between them.
struct Serial(Vec<Record>, i64);

impl Serial {
    fn add(&mut self, op: &str, key: &str) -> &mut Record {
        let id = self.0.len() as u64 + 1;
        self.0.push(rec(id, self.1, 30.0, op, key));
        self.1 += 32_000;
        self.0.last_mut().unwrap()
    }
}

#[test]
fn a_change_on_a_run_of_requests_at_once_saves_their_part_of_its_waiting() {
    // eight at once, a pool kept full: 1,000 reads in waves of 10 ms, one
    // read in eleven of the same key. 29.0 took them out and found the
    // waiting as long (others still in flight): it saved "nothing"
    let rs: Vec<Record> = (0..1000u64)
        .map(|i| {
            let key = match i % 11 {
                0 => "conf/settings.json".to_string(),
                _ => format!("in/part-{i}.parquet"),
            };
            rec(i + 1, (i / 8) as i64 * 10_000, 10.0, "GetObject", &key)
        })
        .collect();
    let a = analysed(&rs);
    let hot = a
        .observations
        .iter()
        .find(|o| o.kind == "obs.hot")
        .unwrap_or_else(|| panic!("{:#?}", a.observations));
    assert_eq!(hot.saves_requests, 90);
    // each read is an eighth of its 10 ms of the waiting: 90 of them, 112.5
    // ms, held to what the run replayed without them takes (36.0: a saving
    // past its own replay's range was said)
    let r = hot.simulated.as_ref().unwrap();
    assert!(
        hot.saves_ms <= 112.5
            && r.low <= hot.saves_ms
            && hot.saves_ms <= r.high
            && hot.saves_ms > 100.0,
        "{} of {} in {r:?}",
        hot.saves_ms,
        a.profile.waiting_ms
    );
}

#[test]
fn requests_sent_at_once_are_weighed_on_their_own_and_first_when_they_save_most() {
    // an ETL: each object read, summed, its sum written to an object of its
    // own, one after another. Writing fewer objects saves the writes' time;
    // sending them at once saves most of all of it (29.0 counted only the
    // reads, those no other finding took, and put the format change first)
    let mut job = Serial(Vec::new(), 0);
    for i in 0..120 {
        job.add("GetObject", &format!("events/dt=1/{i:03}.json"));
        job.add("PutObject", &format!("out/sums/dt=1/sum-{i:03}.json"));
    }
    let a = analysed(&job.0);
    // 36.0: the reads and the writes are two loops (two lines, two shapes of
    // key), each a finding of its own; writing fewer objects goes with the
    // writes' loop, the reads at once are the other
    assert_eq!(
        heads(&a)[..2],
        ["obs.small", "obs.serial"],
        "{:#?}",
        a.diagnoses
    );
    let (first, second) = (&a.diagnoses[0], &a.diagnoses[1]);
    assert_eq!(
        first.identities,
        [
            "obs.small|lake",
            "obs.serial|lake/out/sums/dt={v}/sum-{n}.json|write"
        ]
    );
    assert_eq!(
        second.identities,
        ["obs.serial|lake/events/dt={v}/{n}.json|read"]
    );
    // 120 reads of 30 ms, eight at once: 3.6 s → 15 waves, 0.45 s
    let reads = &a.observations[second.findings[0]];
    assert!((reads.saves_ms - 3150.0).abs() < 1.0, "{}", reads.saves_ms);
    assert_eq!(second.saves_ms, reads.saves_ms);
    // each within the range its replay gives
    for d in [first, second] {
        let r = d.simulated.as_ref().unwrap();
        assert!(r.low <= d.saves_ms && d.saves_ms <= r.high, "{d:?}");
    }
    // the second says what it adds after the first: both at once, the writes
    // gone and the reads at once, save their sum
    let w = a.what_if.as_ref().unwrap();
    let (before, after) = w.waiting_ms.unwrap();
    assert!(
        (before - after - (first.saves_ms + second.saves_ms)).abs() < 1.0,
        "{w:?}"
    );
}

#[test]
fn a_key_each_time_round_a_loop_holds_back_its_own_requests_not_the_loop_s() {
    // each item read, then a manifest read and written back on condition:
    // the manifest's requests need the one before; the item reads do not
    // (29.0 ended the run of requests at each manifest read: none was said)
    let mut job = Serial(Vec::new(), 0);
    for i in 0..30 {
        job.add("GetObject", &format!("kv/item-{i}"));
        job.add("GetObject", "kv/manifest.json");
        job.add("PutObject", "kv/manifest.json")
            .lists_mut()
            .request_headers = vec![Header::new("If-Match", "\"e1\"")];
    }
    let a = analysed(&job.0);
    let serial = a
        .observations
        .iter()
        .find(|o| o.kind == "obs.serial")
        .unwrap_or_else(|| panic!("{:#?}", a.observations));
    // the 30 item reads go at once; the manifest's reads, of another key,
    // are not part of the loop (36.0: the manifest's first read was)
    assert_eq!(serial.impact, 30, "{}", serial.text);
    assert!(
        serial
            .text
            .starts_with("30 requests like lake/kv/item-0 ran one after another"),
        "{}",
        serial.text
    );
}

#[test]
fn what_is_wrong_comes_before_what_is_slow() {
    // a lost update (a read written back with no condition) and a key read
    // again and again: the lost update is the next step, though it saves no time
    // (two writers of it: one alone is a note, 36.0)
    let mut job = Serial(Vec::new(), 0);
    for i in 0..5 {
        job.add("GetObject", "job/config.json");
        job.add("PutObject", "job/config.json")
            .lists_mut()
            .request_headers = vec![Header::new(
            "user-agent",
            if i % 2 == 0 {
                "Boto3/1.34"
            } else {
                "aws-sdk-java/2.21"
            },
        )];
    }
    for i in 0..60 {
        job.add("GetObject", "conf/settings.json");
        job.add("GetObject", &format!("in/{i}"));
    }
    let a = analysed(&job.0);
    let kinds = heads(&a);
    assert_eq!(kinds[0], "obs.rmw", "{kinds:?}");
    assert!(kinds.contains(&"obs.hot"), "{kinds:?}");
    // the findings in the diagnoses' order
    let placed: Vec<usize> = a
        .diagnoses
        .iter()
        .flat_map(|d| d.findings.clone())
        .collect();
    assert_eq!(placed, (0..a.observations.len()).collect::<Vec<_>>());
}

#[test]
fn a_run_s_time_is_said_as_whose_it_was() {
    let mut job = Serial(Vec::new(), 0);
    for i in 0..20 {
        job.add("GetObject", &format!("in/{i}"));
    }
    // a program's run: its own time between requests
    let t = analysed(&job.0).time.expect("a program's time");
    assert!(t.own_ms > 0.0 && t.injected_ms == 0.0, "{t:?}");
    // an endpoint that stood waiting (`run --listen`), a log source's
    // import: what was idle is no program's own, and is not said so
    assert!(analysed_as(None, &job.0).time.is_none());
    assert!(
        analysed_as(Some("logs of s3://b/logs/"), &job.0)
            .time
            .is_none()
    );
    // a trial: the time sonde held a request is sonde's, not S3's
    for r in job.0.iter_mut().take(5) {
        r.latency_ms += 200.0;
        r.rare_mut().injected = Some("slowdown".into());
    }
    // (later requests start later: the run as the program saw it)
    let mut at = 0;
    for r in job.0.iter_mut() {
        r.time = DateTime::from_timestamp_micros(1_700_000_000_000_000 + at).unwrap();
        at += (r.latency_ms * 1000.0) as i64 + 2_000;
    }
    let t = analysed(&job.0).time.unwrap();
    assert!((t.injected_ms - 5.0 * 230.0).abs() < 1.0, "{t:?}");
    assert!((t.waiting_ms - 15.0 * 30.0).abs() < 1.0, "{t:?}");
    assert!(t.text.contains("held or answered by sonde"), "{}", t.text);
    // faults answered at once (a throttle sonde says without holding it): no sentence for a fraction of a millisecond
    for r in job.0.iter_mut().take(5) {
        r.latency_ms = 0.1;
    }
    let mut at = 0;
    for r in job.0.iter_mut() {
        r.time = DateTime::from_timestamp_micros(1_700_000_000_000_000 + at).unwrap();
        at += (r.latency_ms * 1000.0) as i64 + 2_000;
    }
    let t = analysed(&job.0).time.unwrap();
    assert!(t.injected_ms > 0.0 && t.injected_ms < 1.0, "{t:?}");
    assert!(!t.text.contains("held or answered by sonde"), "{}", t.text);
}

#[test]
fn a_poll_saves_requests_and_money_not_time() {
    // a loop that asks for a marker every 200 ms until it is there: a backoff
    // asks less often over the same time, the program waits as long (29.0
    // said "≈636 ms" of a poll that already slept between tries)
    let mut rs: Vec<Record> = (0..25u64)
        .map(|i| {
            let mut r = rec(
                i + 1,
                i as i64 * 230_000,
                30.0,
                "HeadObject",
                "jobs/run-17/_SUCCESS",
            );
            r.status = Some(404);
            r
        })
        .collect();
    rs.push(rec(
        26,
        25 * 230_000,
        30.0,
        "GetObject",
        "jobs/run-17/out.json",
    ));
    let a = analysed(&rs);
    let polled = a
        .observations
        .iter()
        .find(|o| o.kind == "obs.polled")
        .unwrap_or_else(|| panic!("{:#?}", a.observations));
    assert!(
        polled.saves_requests > 0 && polled.saves_cost > 0.0,
        "{polled:?}"
    );
    assert_eq!(polled.saves_ms, 0.0);
    let d = &a.diagnoses[heads(&a).iter().position(|k| *k == "obs.polled").unwrap()];
    assert_eq!(d.saves_ms, 0.0);
    let w = a.what_if.as_ref().unwrap();
    assert!(w.requests.1 < w.requests.0, "{w:?}");
    assert_eq!(w.waiting_ms.map(|(a, b)| a - b), Some(0.0), "{w:?}");
}

#[test]
fn the_parts_of_the_waiting_add_up_to_it() {
    // requests overlapping every which way, out of order, one of no time
    let rs: Vec<Record> = (0..500u64)
        .map(|i| {
            let at = ((i * 7919) % 500) as i64 * 1_300;
            rec(
                i + 1,
                at,
                ((i * 31) % 17) as f64,
                "GetObject",
                &format!("k{i}"),
            )
        })
        .collect();
    let parts = sonde_analysis::profile::waits_ms(&rs);
    let sum: f64 = parts.iter().sum();
    let waiting = sonde_analysis::profile::in_flight_ms(&rs);
    assert!((sum - waiting).abs() < 1e-6, "{sum} of {waiting}");
    assert!(parts.iter().all(|&p| p >= 0.0));
}

#[test]
fn the_requests_sent_at_once_beside_a_change_are_those_it_leaves() {
    // 40 files, a slow HEAD then a GET each, one after another: dropping
    // the HEADs saves more than sending all 80 at once, and the 40 GETs it
    // leaves are what is sent at once beside it (30.0 said "the other 80")
    let mut rs = Vec::new();
    let mut at = 0;
    for i in 0..40 {
        let key = format!("in/{i}.csv");
        for (op, ms) in [("HeadObject", 100.0), ("GetObject", 5.0)] {
            rs.push(rec(rs.len() as u64 + 1, at, ms, op, &key));
            at += (ms as i64 + 1) * 1000;
        }
    }
    let a = analysed(&rs);
    let d = &a.diagnoses[0];
    assert_eq!(heads(&a)[0], "obs.headget", "{:#?}", a.diagnoses);
    assert!(d.serial.is_some(), "{d:#?}");
    let rest = d.rest.as_ref().expect("the rest at once");
    assert_eq!(rest.args["n"], "40", "{rest:?}");
    assert_eq!(d.at_once.as_ref().unwrap().requests, 40);
}

/// 33.0: the requests sent at once beside a change were counted after the
/// change took its own away (40 of 80), their saving before: 40 GETs of 5 ms
/// were said to save the 3.7 s that sending all 80, the 40 slow HEADs with them, at once would.
#[test]
fn sending_the_requests_a_change_leaves_at_once_saves_their_part_alone() {
    let mut rs = Vec::new();
    let mut at = 0;
    for i in 0..40 {
        let key = format!("in/{i}.csv");
        for (op, ms) in [("HeadObject", 100.0), ("GetObject", 5.0)] {
            rs.push(rec(rs.len() as u64 + 1, at, ms, op, &key));
            at += (ms as i64 + 1) * 1000;
        }
    }
    let a = analysed(&rs);
    let d = &a.diagnoses[0];
    let serial = &a.observations[d.serial.expect("its requests one after another")];
    let at_once = d.at_once.as_ref().expect("the rest at once");
    assert_eq!(at_once.requests, 40);
    // the 40 GETs left wait 200 ms in all, and the finding is of them alone
    // (36.0: the HEADs paired with them are dropping them's, not sent at once)
    assert_eq!(serial.impact, 40);
    let part = serial.saves_ms;
    assert!(
        (at_once.saves_ms - part).abs() < 0.1,
        "{at_once:?} of {}",
        serial.saves_ms
    );
    assert!(at_once.saves_ms > 0.0 && at_once.saves_ms <= 200.0);
    // a chain no other finding takes from saves its whole figure
    let alone: Vec<Record> = (0..80)
        .map(|i| {
            rec(
                i + 1,
                i as i64 * 31_000,
                30.0,
                "GetObject",
                &format!("in/{i}.csv"),
            )
        })
        .collect();
    let a = analysed(&alone);
    let d = a
        .diagnoses
        .iter()
        .find(|d| d.at_once.is_some())
        .expect("requests one after another");
    let serial = &a.observations[d.findings[0]];
    assert_eq!(d.at_once.as_ref().unwrap().saves_ms, serial.saves_ms);
}

/// 38.0's eval: a key checked with a HEAD and read 40 times one after
/// another was one diagnosis of three (GET alone, read it once, and "send
/// the other 1 request 8 at once"): an agent making every member's fix
/// wrapped one cached read in a pool of eight. Requests one after another
/// that the others' fix leaves fewer than two of are moot: kept among the
/// diagnosis's findings (the fix loop knows them), no member to act on, and
/// never "the other 1 request".
#[test]
fn a_loop_the_others_fix_leaves_one_request_of_is_no_change_to_make() {
    let mut rs = Vec::new();
    let mut at = 0;
    for _ in 0..40 {
        for (op, ms) in [("HeadObject", 5.0), ("GetObject", 5.0)] {
            rs.push(rec(rs.len() as u64 + 1, at, ms, op, "conf.json"));
            at += (ms as i64 + 1) * 1000;
        }
    }
    let a = analysed(&rs);
    let d = a
        .diagnoses
        .iter()
        .find(|d| d.serial.is_some())
        .unwrap_or_else(|| panic!("{:#?}", a.diagnoses));
    let kinds: Vec<&str> = d
        .findings
        .iter()
        .map(|&i| a.observations[i].kind.as_str())
        .collect();
    assert!(kinds.contains(&"obs.hot"), "{kinds:?}");
    assert!(d.moot, "{d:#?}");
    assert_eq!(d.rest, None, "never the other 1 request");
    assert_eq!(d.at_once, None);
    // still among its identities: the fix loop says it fixed with the cache
    assert!(
        d.identities.iter().any(|i| i.starts_with("obs.serial|")),
        "{:?}",
        d.identities
    );
    // forty keys each checked then read: the HEADs dropped leave forty GETs,
    // sent at once beside it
    let mut rs = Vec::new();
    let mut at = 0;
    for i in 0..40 {
        for (op, ms) in [("HeadObject", 5.0), ("GetObject", 5.0)] {
            rs.push(rec(rs.len() as u64 + 1, at, ms, op, &format!("in/{i}.csv")));
            at += (ms as i64 + 1) * 1000;
        }
    }
    let a = analysed(&rs);
    let d = a.diagnoses.iter().find(|d| d.serial.is_some()).unwrap();
    assert!(!d.moot, "{d:#?}");
    assert_eq!(d.rest.as_ref().unwrap().args["n"], "40");
}
