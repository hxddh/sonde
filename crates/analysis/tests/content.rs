//! Advice that would break the program if followed (42.0): a cache of what
//! changed, a verdict of better on objects lost. Each run is written to a
//! file and read as `show` and the app read one (lean, no ETags).

use chrono::DateTime;
use reqlog::{Header, Record, Sink};
use sonde_analysis::episode::{Observation, episodes, observations_of};
use sonde_analysis::fixloop::{Verdict, since_last, unclear_why, verdict};
use sonde_analysis::profile::{RequestPrices, Run, profile};
use sonde_analysis::run::{RunFile, RunHeader, RunWriter};

struct Job(Vec<Record>);

impl Job {
    fn add(&mut self, op: &str, key: &str) -> &mut Record {
        let id = self.0.len() as u64 + 1;
        self.0.push(Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10).unwrap(),
            method: match op {
                "HeadObject" => "HEAD",
                "PutObject" => "PUT",
                "DeleteObject" => "DELETE",
                _ => "GET",
            }
            .into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: (!key.is_empty()).then(|| key.into()),
            status: Some(200),
            latency_ms: 2.0,
            response_bytes: Some(100).into(),
            request_bytes: Some(if op == "PutObject" { 900 } else { 0 }).into(),
            ..Default::default()
        });
        self.0.last_mut().unwrap()
    }

    fn found(&self, kind: &str) -> Vec<Observation> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("r.sonde");
        write(&path, &header(0), &self.0);
        let run = RunFile::open_lean(&path).unwrap();
        observations_of(&run.header, &run.records, &episodes(&run.records))
            .into_iter()
            .filter(|o| o.kind == kind)
            .collect()
    }
}

fn answered(r: &mut Record, name: &str, value: &str) {
    r.lists_mut()
        .response_headers
        .push(Header::new(name, value));
}

fn asked(r: &mut Record, name: &str, value: &str) {
    r.lists_mut().request_headers.push(Header::new(name, value));
}

fn header(minute: i64) -> RunHeader {
    let mut h = RunHeader::new("e", "http://e", "", Some("python job.py".into()));
    h.name = Some("job".into());
    h.created = DateTime::from_timestamp_millis(1_700_000_000_000 + minute * 60_000).unwrap();
    h
}

fn write(path: &std::path::Path, header: &RunHeader, records: &[Record]) {
    let w = RunWriter::create(path, header).unwrap();
    for r in records {
        w.write(r);
    }
    w.flush().unwrap();
}

/// A key someone else writes between the reads is not one to cache: a
/// watcher, a lock, a table's pointer.
#[test]
fn a_key_whose_contents_change_is_not_told_to_be_cached() {
    for (op, kind) in [("GetObject", "obs.hot"), ("HeadObject", "obs.hot")] {
        let of = |etags: &dyn Fn(u32) -> String| {
            let mut job = Job(Vec::new());
            for i in 0..40 {
                answered(job.add(op, "state.json"), "etag", &etags(i));
            }
            job.found(kind).len()
        };
        assert_eq!(of(&|_| "\"a\"".into()), 1, "{op}: the same each time");
        assert_eq!(of(&|i| format!("\"{}\"", i / 10)), 0, "{op}: changed");
    }
}

/// Reads of two versions are two objects; an answer of 304 is a cache at work.
#[test]
fn versions_and_revalidations_are_not_reads_of_the_same_bytes() {
    let mut job = Job(Vec::new());
    for i in 0..40 {
        job.add("GetObject", "k")
            .lists_mut()
            .query
            .push(("versionId".into(), format!("v{i}").as_str().into()));
    }
    assert!(job.found("obs.hot").is_empty());
    let mut job = Job(Vec::new());
    answered(job.add("GetObject", "k"), "etag", "\"a\"");
    for _ in 0..40 {
        let r = job.add("GetObject", "k");
        r.status = Some(304);
        asked(r, "if-none-match", "\"a\"");
    }
    assert!(job.found("obs.hot").is_empty());
}

#[test]
fn a_range_of_an_object_that_changed_is_not_read_again() {
    let of = |changes: bool| {
        let mut job = Job(Vec::new());
        for i in 0..60 {
            let r = job.add("GetObject", "log.bin");
            r.status = Some(206);
            asked(r, "range", "bytes=0-99");
            answered(r, "content-range", "bytes 0-99/100000");
            let tag = if changes { i / 20 } else { 0 };
            answered(r, "etag", &format!("\"{tag}\""));
        }
        job.found("obs.rangeagain").len()
    };
    assert_eq!((of(false), of(true)), (1, 0));
}

/// A poll for new objects, and the pages of one listing.
#[test]
fn a_listing_asked_otherwise_or_answered_otherwise_is_not_listed_again() {
    let of = |what: &str| {
        let mut job = Job(Vec::new());
        for i in 0..30u64 {
            let r = job.add("ListObjectsV2", "");
            r.lists_mut().query.push(("prefix".into(), "in/".into()));
            if what == "after" {
                r.lists_mut()
                    .query
                    .push(("start-after".into(), format!("in/{i}").as_str().into()));
            }
            r.response_bytes = Some(if what == "grows" { 100 + i * 50 } else { 100 }).into();
        }
        job.found("obs.listed").len()
    };
    assert_eq!((of("same"), of("after"), of("grows")), (1, 0, 0));
}

/// One lost update is one too many: two workers' cycles that overlap.
#[test]
fn a_read_modify_write_seen_to_interleave_is_found_at_once() {
    let mut job = Job(Vec::new());
    for (op, worker) in [
        ("GetObject", "a"),
        ("GetObject", "b"),
        ("PutObject", "a"),
        ("PutObject", "b"),
    ] {
        let r = job.add(op, "total.json");
        asked(
            r,
            "x-sonde-caller",
            &format!(
                "etl.py:{} in {worker}",
                if op == "GetObject" { 3 } else { 5 }
            ),
        );
    }
    assert_eq!(job.found("obs.rmw").len(), 1);
}

/// A marker beside many parts; a lock let go on a condition; a few of many
/// objects checked, then read.
#[test]
fn what_is_not_one_of_many_is_not_told_to_be_batched_or_dropped() {
    let mut job = Job(Vec::new());
    for i in 0..60 {
        job.add("PutObject", &format!("out/part-{i}.json"));
    }
    job.add("PutObject", "out/_state.json");
    let small = job.found("obs.small");
    assert!(small[0].text.starts_with("60 objects"), "{}", small[0].text);

    let deletes = |conditional: bool| {
        let mut job = Job(Vec::new());
        for i in 0..40 {
            let r = job.add("DeleteObject", &format!("locks/{i}"));
            r.status = Some(204);
            if conditional {
                asked(r, "if-match", "\"a\"");
            }
        }
        job.found("obs.deletes").len()
    };
    assert_eq!((deletes(false), deletes(true)), (1, 0));

    let headget = |read: u32| {
        let mut job = Job(Vec::new());
        for i in 0..20 {
            job.add("HeadObject", &format!("in/{i}"));
            if i < read {
                job.add("GetObject", &format!("in/{i}"));
            }
        }
        job.found("obs.headget").len()
    };
    assert_eq!((headget(20), headget(4)), (1, 0));
    // a library's own check after the program's (s3fs's `exists`, then `cat`): both go with the GET; a key asked
    // again and again before one read is `obs.hot`'s
    let saved = |heads: u32| {
        let mut job = Job(Vec::new());
        for i in 0..20 {
            for _ in 0..heads {
                job.add("HeadObject", &format!("in/{i}"));
            }
            job.add("GetObject", &format!("in/{i}"));
        }
        job.found("obs.headget")[0].saved_ids.len()
    };
    assert_eq!((saved(1), saved(2), saved(6)), (20, 40, 20));
}

/// The verdict of a run of `after` against one of `before`.
fn judged(before: &[Record], after: &[Record]) -> (Verdict, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let analysed = |records: &[Record]| {
        Run::of(
            records,
            profile(records, &RequestPrices::default()),
            sonde_analysis::episode::observations(records, &episodes(records)),
        )
    };
    write(&dir.path().join("run-1.sonde"), &header(1), before);
    let path = dir.path().join("run-2.sonde");
    write(&path, &header(2), after);
    let since = since_last(
        dir.path(),
        &path,
        &header(2),
        after,
        analysed(after),
        &|_: &str| RequestPrices::default(),
        None,
    );
    (
        verdict(since.as_ref()),
        since.as_ref().and_then(unclear_why),
    )
}

/// A quarter of the outputs not written, and the reads cached: fewer
/// requests, and no better.
#[test]
fn a_run_that_lost_outputs_is_unclear_never_better() {
    let run = |outputs: u32, reads: u32| {
        let mut job = Job(Vec::new());
        for _ in 0..reads {
            answered(job.add("GetObject", "cfg.json"), "etag", "\"a\"");
        }
        for i in 0..outputs {
            job.add("PutObject", &format!("out/part-{i}.json"));
        }
        job.0
    };
    let (v, _) = judged(&run(20, 60), &run(20, 1));
    assert_eq!(v, Verdict::Better);
    let (v, why) = judged(&run(20, 60), &run(15, 1));
    assert_eq!(v, Verdict::Unclear);
    let why = why.unwrap();
    assert!(why.contains("output lost"), "{why}");
}
