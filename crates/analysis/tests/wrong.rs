//! What makes a program's data wrong (46.2), and an object that grows and a
//! listing asked again key by key: each beside the programs that look like
//! it and are right.

use chrono::DateTime;
use reqlog::{Header, Record};
use sonde_analysis::episode::{Observation, episodes, observations};

/// A run built a request at a time, each sent `gap` ms after the last.
#[derive(Default)]
struct Run {
    at: i64,
    records: Vec<Record>,
}

impl Run {
    fn send(&mut self, op: &str, key: &str, bytes: u64) -> &mut Record {
        let read = matches!(op, "GetObject" | "HeadObject" | "ListObjectsV2");
        self.at += 60;
        self.records.push(Record {
            id: self.records.len() as u64 + 1,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + self.at).unwrap(),
            method: match op {
                "GetObject" | "ListObjectsV2" => "GET",
                "HeadObject" => "HEAD",
                "DeleteObject" => "DELETE",
                "PutObject" | "CopyObject" | "UploadPart" => "PUT",
                _ => "POST",
            }
            .into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: (!key.is_empty()).then(|| key.into()),
            status: Some(200),
            latency_ms: 50.0,
            request_bytes: Some(if read { 0 } else { bytes }).into(),
            response_bytes: Some(if read { bytes } else { 0 }).into(),
            ..Default::default()
        });
        self.records.last_mut().unwrap()
    }

    fn put(&mut self, key: &str, bytes: u64) {
        self.send("PutObject", key, bytes);
    }

    fn get(&mut self, key: &str, bytes: u64) {
        self.send("GetObject", key, bytes);
    }

    fn list(&mut self, prefix: &str, keys: usize, more: bool) -> &mut Record {
        let r = self.send("ListObjectsV2", "", 100);
        let l = r.lists_mut();
        l.query.push(("prefix".into(), prefix.into()));
        l.response_headers
            .push(Header::new("x-sonde-keys", keys.to_string()));
        if more {
            l.response_headers.push(Header::new("x-sonde-more", "true"));
        }
        r
    }

    fn delete(&mut self, keys: &[String]) {
        let body: String = keys
            .iter()
            .map(|k| format!("<Object><Key>{k}</Key></Object>"))
            .collect();
        let r = self.send("DeleteObjects", "", 0);
        r.rare_mut().request_body = Some(format!("<Delete>{body}</Delete>"));
    }

    fn found(&self, key: &str) -> Option<Observation> {
        let of = |rs: &[Record]| {
            observations(rs, &episodes(rs))
                .into_iter()
                .find(|o| o.phrases[0].key.starts_with(key))
        };
        of(&self.records)
    }
}

fn arg(o: &Observation, name: &str) -> String {
    o.phrases[0].args.get(name).unwrap().to_string()
}

fn keys(folder: &str, n: usize) -> Vec<String> {
    (0..n).map(|i| format!("{folder}{i:03}.json")).collect()
}

/// Reads `n` parts, then writes one file for them and deletes them, in the
/// order asked.
fn compaction(write_first: bool, to: &str) -> Run {
    let mut r = Run::default();
    let parts = keys("in/day=1/", 20);
    for k in &parts {
        r.get(k, 1000);
    }
    if write_first {
        r.put(to, 20_000);
    }
    r.delete(&parts);
    if !write_first {
        r.put(to, 20_000);
    }
    r
}

#[test]
fn objects_deleted_before_their_replacement_is_written_are_found() {
    for to in ["in/day=1/all.json", "out/day=1.json"] {
        let o = compaction(false, to).found("obs.deletedfirst").unwrap();
        assert_eq!((o.level, arg(&o, "n")), ("warn", "20".into()), "{to}");
        assert_eq!(arg(&o, "prefix"), "b/in/day=1/");
        assert!(compaction(true, to).found("obs.deletedfirst").is_none());
    }
}

#[test]
fn a_delete_with_nothing_lost_is_no_gap() {
    // read and found old, deleted, and a line written of it elsewhere
    let mut r = Run::default();
    let old = keys("sessions/", 30);
    for k in &old {
        r.get(k, 4000);
    }
    r.delete(&old);
    r.put("reports/expired.json", 500);
    assert!(r.found("obs.deletedfirst").is_none());
    // never read: the program knew they were done with
    let mut r = Run::default();
    r.delete(&old);
    r.put("sessions/new.json", 4000);
    assert!(r.found("obs.deletedfirst").is_none());
    // its own work, made again when it is run again
    let mut r = Run::default();
    let spill = keys("tmp/spill-", 20);
    for k in &spill {
        r.put(k, 1000);
    }
    for k in &spill {
        r.get(k, 1000);
    }
    r.delete(&spill);
    r.put("out/sorted.json", 20_000);
    assert!(r.found("obs.deletedfirst").is_none());
    // the store copied them away before
    let mut r = Run::default();
    let inbox = keys("inbox/", 5);
    for k in &inbox {
        let c = r.send("CopyObject", &k.replace("inbox", "done"), 0);
        c.lists_mut()
            .request_headers
            .push(Header::new("x-amz-copy-source", format!("b/{k}")));
    }
    for k in &inbox {
        r.get(k, 1000);
    }
    r.delete(&inbox);
    r.put("inbox/next.json", 9000);
    assert!(r.found("obs.deletedfirst").is_none());
}

#[test]
fn a_marker_before_the_last_of_its_data_is_found() {
    let publish = |marker: &str, at: usize| {
        let mut r = Run::default();
        for (i, k) in keys("out/hour=1/part-", 8).iter().enumerate() {
            if i == at {
                r.put(&format!("out/hour=1/{marker}"), 20);
            }
            r.put(k, 1000);
        }
        if at == 8 {
            r.put(&format!("out/hour=1/{marker}"), 20);
        }
        r
    };
    for marker in ["_SUCCESS", "_DONE.json", "manifest.json"] {
        let o = publish(marker, 5).found("obs.earlymarker").unwrap();
        assert_eq!(arg(&o, "m"), "3", "{marker}");
        assert_eq!(arg(&o, "key"), format!("b/out/hour=1/{marker}"));
        assert!(publish(marker, 8).found("obs.earlymarker").is_none());
    }
    assert!(publish("_SUCCESS", 0).found("obs.earlymarker").is_some());
    // a manifest before any of its data may be the plan of it
    assert!(
        publish("manifest.json", 0)
            .found("obs.earlymarker")
            .is_none()
    );
    // the name of the version to read now is no plan: written ahead of each
    let ahead = |last: bool| {
        let mut r = Run::default();
        for v in ["v1", "v2", "v3"] {
            r.put("idx/current.json", 100);
            for k in keys(&format!("idx/{v}/"), 4) {
                r.put(&k, 1000);
            }
        }
        if last {
            r.put("idx/current.json", 100);
        }
        r.found("obs.earlymarker")
    };
    assert_eq!(arg(&ahead(false).unwrap(), "m"), "4");
    assert!(ahead(true).is_none());
    // each version first, and then its name; what is written after is no version
    let mut r = Run::default();
    for v in ["v1", "v2"] {
        for k in keys(&format!("idx/{v}/"), 4) {
            r.put(&k, 1000);
        }
        r.put("idx/current.json", 100);
    }
    r.put("idx/logs/1.json", 100);
    assert!(r.found("obs.earlymarker").is_none());
    // a write still on its way when the marker was sent
    let mut r = publish("_SUCCESS", 8);
    let last = r.records.len() - 2;
    assert!(r.found("obs.earlymarker").is_none());
    r.records[last].latency_ms = 90.0;
    assert!(r.found("obs.earlymarker").is_some());
}

#[test]
fn a_marker_written_last_or_covered_by_another_is_right() {
    // two batches in one folder, the marker again after the second
    let mut r = Run::default();
    for batch in 0..2 {
        for k in keys(&format!("out/{batch}-"), 4) {
            r.put(&k, 1000);
        }
        r.put("out/_SUCCESS", 0);
    }
    assert!(r.found("obs.earlymarker").is_none());
    // a report beside it, of another kind; what readers pass over
    r.put("out/report.html", 3000);
    r.put("out/_metadata", 3000);
    r.put("out/_temporary/0/x.json", 3000);
    assert!(r.found("obs.earlymarker").is_none());
    // a plan rewritten as it goes, and the marker that readers wait for
    let mut r = Run::default();
    for k in keys("v2/", 6) {
        r.put(&k, 1000);
        r.put("v2/manifest.json", 100);
    }
    r.put("v2/z.json", 1000);
    r.put("_SUCCESS", 0);
    r.put("v2/_SUCCESS", 0);
    assert!(r.found("obs.earlymarker").is_none());
    // another job's files, a while after
    let mut r = Run::default();
    for k in keys("out/", 4) {
        r.put(&k, 1000);
    }
    r.put("out/_SUCCESS", 0);
    r.at += 60_000;
    r.put("out/900.json", 1000);
    assert!(r.found("obs.earlymarker").is_none());
}

/// A read of bytes `a..=b` of an object of `size`, in the version `etag`.
fn range(r: &mut Run, a: u64, b: u64, size: u64, etag: &str) -> usize {
    let g = r.send("GetObject", "prices.bin", b + 1 - a);
    g.status = Some(206);
    let l = g.lists_mut();
    l.request_headers
        .push(Header::new("Range", format!("bytes={a}-{b}")));
    l.response_headers.push(Header::new(
        "Content-Range",
        format!("bytes {a}-{b}/{size}"),
    ));
    l.response_headers.push(Header::new("ETag", etag));
    r.records.len() - 1
}

#[test]
fn ranges_of_two_versions_put_together_are_found() {
    let mut r = Run::default();
    for (at, etag) in [(0, "1"), (1, "1"), (2, "2"), (3, "2")] {
        range(&mut r, at * 100, at * 100 + 99, 400, etag);
    }
    // and then a whole pass of the second
    for at in 0..4 {
        range(&mut r, at * 100, at * 100 + 99, 400, "2");
    }
    let o = r.found("obs.mixedread").unwrap();
    assert_eq!((o.level, arg(&o, "n")), ("warn", "1".into()));
    // the same, held to one version
    for g in &mut r.records {
        g.lists_mut()
            .request_headers
            .push(Header::new("If-Match", "x"));
    }
    assert!(r.found("obs.mixedread").is_none());
}

#[test]
fn each_version_read_whole_and_a_log_followed_are_right() {
    // two passes at once, each of a version of its own
    let mut r = Run::default();
    for at in 0..4 {
        for etag in ["1", "2"] {
            range(&mut r, at * 100, at * 100 + 99, 400, etag);
        }
    }
    assert!(r.found("obs.mixedread").is_none());
    // what was added to a log since, from where it ended
    let mut r = Run::default();
    for n in 0..6 {
        range(&mut r, n * 100, n * 100 + 99, (n + 1) * 100, &n.to_string());
    }
    assert!(r.found("obs.mixedread").is_none());
}

#[test]
fn a_prefix_that_is_other_names_beginning_is_found() {
    let clean = |prefix: &str, deletes: bool, other: &str| {
        let mut r = Run::default();
        r.list(prefix, 20, false);
        let mut all = keys("tmp/job-1/", 10);
        all.extend(keys(other, 10));
        if deletes {
            r.delete(&all);
        } else {
            all.iter().for_each(|k| r.get(k, 1000));
        }
        r
    };
    let o = clean("tmp/job-1", true, "tmp/job-10/").found("obs.siblings");
    let o = o.unwrap();
    assert_eq!((o.level, arg(&o, "n")), ("warn", "10".into()));
    assert_eq!(arg(&o, "other"), "b/tmp/job-10/");
    let read = clean("tmp/job-1", false, "tmp/job-10/");
    assert_eq!(read.found("obs.siblings").unwrap().level, "info");
    // its slash there, a stem of files, a folder of folders
    for (prefix, other) in [
        ("tmp/job-1/", "tmp/job-1/x/"),
        ("tmp/", "tmp/job-10/"),
        ("tmp/job-", "tmp/job-10/"),
    ] {
        assert!(clean(prefix, true, other).found("obs.siblings").is_none());
    }
    // every key goes on past the prefix: it is a stem the program means
    let mut r = Run::default();
    r.list("logs/2024", 20, false);
    for k in keys("logs/20240", 10) {
        r.get(&k, 1000);
    }
    assert!(r.found("obs.siblings").is_none());
}

#[test]
fn a_listing_whose_next_page_nothing_asks_for_is_found() {
    let used = |keys_of: usize| {
        let mut r = Run::default();
        r.list("in/", 1000, true);
        for k in keys("in/", keys_of) {
            r.get(&k, 1000);
        }
        r
    };
    let o = used(100).found("obs.firstpage").unwrap();
    assert_eq!((o.level, arg(&o, "keys")), ("warn", "1000".into()));
    assert_eq!(used(0).found("obs.firstpage").unwrap().level, "info");
    // the next page asked for, by its token or by a key
    for ask in ["continuation-token", "start-after"] {
        let mut r = used(100);
        let q = &mut r.list("in/", 200, false).lists_mut().query;
        q.push((ask.into(), "x".into()));
        assert!(r.found("obs.firstpage").is_none());
    }
    // listed, taken away and listed again until none is left
    let mut r = Run::default();
    for more in [true, true, false] {
        r.list("queue/", if more { 1000 } else { 40 }, more);
        r.delete(&keys("queue/", 50));
    }
    assert!(r.found("obs.firstpage").is_none());
}

#[test]
fn a_page_of_a_size_the_program_chose_may_be_all_it_wants() {
    let page = |max: usize, used: usize, takes: bool| {
        let mut r = Run::default();
        let q = &mut r.list("in/", max, true).lists_mut().query;
        q.push(("max-keys".into(), max.to_string().into()));
        for k in keys("in/", used) {
            r.get(&k, 1000);
        }
        if takes {
            r.delete(&keys("in/", used));
        }
        r.found("obs.firstpage")
    };
    let o = page(250, 250, false).unwrap();
    assert_eq!((o.level, o.phrases[0].key), ("info", "obs.firstpage.asked"));
    // is there any; the newest few; a queue's next jobs
    assert!(page(1, 0, false).is_none());
    assert!(page(20, 20, false).is_none());
    assert!(page(250, 3, false).is_none());
    assert!(page(250, 250, true).is_none());
}

#[test]
fn a_head_of_each_key_listed_is_found() {
    let audit = |change: &dyn Fn(&mut Run)| {
        let mut r = Run::default();
        change(&mut r);
        r.list("in/", 30, false);
        for k in keys("in/", 30) {
            r.send("HeadObject", &k, 0);
        }
        r
    };
    let r = audit(&|_| ());
    let o = r.found("obs.headlisted").unwrap();
    assert_eq!((arg(&o, "n"), o.saves_requests), ("30".into(), 30));
    // an answer with the program's own metadata: no listing says it
    let mut meta = audit(&|_| ());
    for h in meta.records.iter_mut().skip(1) {
        h.lists_mut()
            .response_headers
            .push(Header::new("x-amz-meta-owner", "a"));
    }
    assert!(meta.found("obs.headlisted").is_none());
    // names of the program's own, some of them not there
    let mut some = audit(&|_| ());
    some.records[7].status = Some(404);
    assert!(some.found("obs.headlisted").is_none());
    // read after, in ranges: the size a reader starts from
    let mut read = audit(&|_| ());
    for k in keys("in/", 30) {
        read.get(&k, 10);
        let l = read.records.last_mut().unwrap().lists_mut();
        l.request_headers.push(Header::new("Range", "bytes=0-9"));
    }
    assert!(read.found("obs.headlisted").is_none());
    // written since it was listed: each looked at once written
    let mut wrote = Run::default();
    wrote.list("in/", 30, false);
    for k in keys("in/", 30) {
        wrote.put(&k, 100);
        wrote.send("HeadObject", &k, 0);
    }
    assert!(wrote.found("obs.headlisted").is_none());
}

#[test]
fn an_object_written_whole_each_time_it_grows_is_found() {
    let log = |sizes: &mut dyn Iterator<Item = u64>| {
        let mut r = Run::default();
        sizes.for_each(|n| r.put("logs/run.jsonl", n));
        r
    };
    let o = log(&mut (1..=40).map(|i| i << 18)).found("obs.growing");
    let o = o.unwrap();
    assert_eq!(arg(&o, "n"), "40");
    assert_eq!(o.saves_bytes, (1..40).map(|i| i << 18).sum::<u64>());
    // a manifest of a few KB, a state as large each time, one that shrinks
    let small = log(&mut (1..=40).map(|i| i * 100));
    assert!(small.found("obs.growing").is_none());
    let same = log(&mut (1..=40).map(|i| (1 << 20) + i));
    assert!(same.found("obs.growing").is_none());
    let back = log(&mut (1..=40).map(|i| (i % 4 + 1) << 20));
    assert!(back.found("obs.growing").is_none());
}

/// One object uploaded in three parts, `etag` before each part's own.
fn upload(r: &mut Run, key: &str, id: &str, etag: &str) {
    for n in 1..=3 {
        let p = r.send("UploadPart", key, 8 << 20).lists_mut();
        p.query.push(("uploadId".into(), id.into()));
        p.query.push(("partNumber".into(), n.to_string().into()));
        p.response_headers
            .push(Header::new("ETag", format!("\"{etag}{n}\"")));
    }
    let c = r.send("CompleteMultipartUpload", key, 300).lists_mut();
    c.query.push(("uploadId".into(), id.into()));
}

#[test]
fn the_same_parts_uploaded_again_are_the_same_object() {
    let sync = |same: bool| {
        let mut r = Run::default();
        for i in 0..5 {
            let etag = if same { "a".into() } else { format!("{i}-") };
            upload(&mut r, "video.bin", &format!("u{i}"), &etag);
        }
        r
    };
    let o = sync(true).found("obs.rewritten").unwrap();
    assert_eq!((arg(&o, "n"), arg(&o, "m")), ("4".into(), "1".into()));
    assert_eq!(arg(&o, "size"), "96.0 MiB");
    assert_eq!(o.saves_requests, 16);
    assert!(sync(false).found("obs.rewritten").is_none());
}

#[test]
fn objects_deleted_into_an_upload_still_open_are_found() {
    // logs of another program's put into one archive, a page at a time, each
    // page deleted before the archive is there at all
    let pages = |own: bool| {
        let mut r = Run::default();
        let logs = keys("logs/", 12);
        if own {
            for k in &logs {
                r.put(k, 1000);
            }
        }
        r.send("CreateMultipartUpload", "archive/1.jsonl", 0);
        for page in logs.chunks(4) {
            for k in page {
                r.get(k, 1000);
            }
            r.delete(page);
        }
        upload(&mut r, "archive/1.jsonl", "u", "e-1");
        r.found("obs.deletedfirst")
    };
    assert_eq!(arg(&pages(false).unwrap(), "n"), "12");
    // files the program made itself are made again when it is run again
    assert!(pages(true).is_none());
}

/// [`Run`]'s two charts of its objects.
struct Charts {
    publishing: Option<sonde_analysis::publish::Publishing>,
    history: Option<sonde_analysis::history::History>,
}

fn why(r: &Run) -> Charts {
    let start = r.records[0].time.timestamp_micros();
    Charts {
        publishing: sonde_analysis::publish::publishing(&r.records, start, true),
        history: sonde_analysis::history::history(&r.records, start),
    }
}

#[test]
fn the_order_it_published_in_says_where_a_crash_loses_data() {
    let w = why(&compaction(false, "logs/")).publishing.unwrap();
    assert_eq!(w.gaps.len(), 1);
    let g = &w.gaps[0];
    assert_eq!(g.what, sonde_analysis::publish::What::Gone);
    assert!(g.to_ms > g.from_ms && g.objects > 1, "{g:?}");
    assert!(
        w.steps
            .iter()
            .any(|s| s.does == sonde_analysis::publish::Does::Delete)
    );
    // the marker last: its order is told, and is right
    let mut r = Run::default();
    for k in keys("out/", 30) {
        r.put(&k, 1000);
    }
    r.put("out/_SUCCESS", 0);
    let w = why(&r).publishing.unwrap();
    assert!(
        w.gaps.is_empty() && w.text.contains("once the data"),
        "{}",
        w.text
    );
    assert_eq!(w.steps.len(), 2);
    assert_eq!((w.steps[0].requests, w.steps[1].requests), (30, 1));
    assert!(w.steps.iter().all(|s| s.spans.len() <= 24));
    // no marker and no delete, no order to tell
    let mut r = Run::default();
    for k in keys("out/", 30) {
        r.put(&k, 1000);
    }
    assert!(why(&r).publishing.is_none() && why(&r).history.is_none());
}

#[test]
fn an_objects_history_says_which_version_each_read_saw() {
    let mut r = Run::default();
    // there before the run, read twice, replaced twice, and deleted
    r.get("state.json", 10);
    r.get("state.json", 10);
    r.put("state.json", 20);
    for _ in 0..90 {
        r.get("state.json", 20);
    }
    r.put("state.json", 30);
    r.delete(&["state.json".to_string()]);
    // (a read on its way when the first was replaced)
    r.records[1].latency_ms = 150.0;
    let h = why(&r).history.unwrap();
    let o = &h.objects[0];
    assert_eq!((o.versions, o.reads, o.outlived), (3, 92, 1), "{o:?}");
    assert_eq!(o.lives[0].from_ms, None);
    assert_eq!(o.lives[0].reads.len(), 2);
    assert!(o.lives[0].reads[1].outlived);
    let second = &o.lives[1];
    assert_eq!(second.reads.len() + second.more_reads, 90);
    assert!(second.reads.len() <= 40);
    assert_eq!(second.bytes, Some(20));
    assert_eq!(second.to_ms, o.lives[2].from_ms);
}

#[test]
fn the_apps_reading_of_a_run_tells_an_objects_versions_apart_too() {
    let mut r = Run::default();
    let tag = |r: &mut Record, t: &str| {
        let h = Header::new("etag", format!("\"{t}\""));
        r.lists_mut().response_headers.push(h);
    };
    for (n, t) in ["a", "b", "c"].iter().enumerate() {
        tag(r.send("PutObject", "x.bin", 20), t);
        r.records.last_mut().unwrap().latency_ms = 200.0;
        // sent before the write was answered: this got what it wrote
        tag(r.send("GetObject", "x.bin", 20), t);
        for _ in 0..4 {
            tag(r.send("GetObject", "x.bin", 20), t);
        }
        if n > 0 {
            // and this what was there before it
            let was = ["", "a", "b"][n];
            let got = r.records.len() - 4;
            r.records[got].lists_mut().response_headers.clear();
            tag(&mut r.records[got], was);
        }
    }
    let of = |records: &[Record]| {
        let run = Run {
            records: records.to_vec(),
            ..Default::default()
        };
        let o = why(&run).history.unwrap().objects.remove(0);
        let reads = |l: &sonde_analysis::history::Life| l.reads.len();
        (o.outlived, o.lives.iter().map(reads).collect::<Vec<_>>())
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.sonde");
    let mut lines =
        vec![r#"{"format":"sonde-run","version":3,"created":"2026-01-01T00:00:00Z","endpoint":"e","url":"http://x/","region":"us-east-1"}"#.to_string()];
    lines.extend(r.records.iter().map(|r| serde_json::to_string(r).unwrap()));
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    let app = sonde_analysis::run::RunFile::open_lean(&path).unwrap();
    assert_eq!(of(&r.records), of(&app.records));
    assert_eq!(of(&r.records).1, [6, 5, 4]);
}

#[test]
fn a_pointer_looked_at_by_another_function_is_not_read_to_be_written_back() {
    let run = |looks: usize, reader: &str| {
        let mut r = Run::default();
        for _ in 0..4 {
            for _ in 0..looks {
                r.get("state/counts.json", 10);
                let caller = Header::new("x-sonde-caller", reader);
                let g = r.records.last_mut().unwrap();
                g.lists_mut().request_headers.push(caller);
            }
            r.put("state/counts.json", 10);
            let caller = Header::new("x-sonde-caller", "job.py:9 publish");
            let p = r.records.last_mut().unwrap();
            p.lists_mut().request_headers.push(caller);
        }
        r.found("obs.rmw")
    };
    assert!(run(6, "job.py:3 serve").is_none());
    // looked at once for each write, or by the function that writes it
    assert!(run(1, "job.py:3 serve").is_some());
    assert!(run(6, "job.py:3 publish").is_some());
    // a pointer its one publisher reads for what it published last (47.0)
    let mut one = Run::default();
    for _ in 0..4 {
        one.get("state/latest.json", 10);
        one.put("state/latest.json", 10);
    }
    assert!(one.found("obs.rmw").is_none());
}

/// A header of a request.
fn says(r: &mut Record, name: &str, value: &str) {
    r.lists_mut().request_headers.push(Header::new(name, value));
}

/// The same records as a run's file is read for the app: its headers let
/// go, but the marks of what they said.
fn lean(r: &Run) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.sonde");
    let mut lines =
        vec![r#"{"format":"sonde-run","version":3,"created":"2026-01-01T00:00:00Z","endpoint":"e","url":"http://x/","region":"us-east-1"}"#.to_string()];
    lines.extend(r.records.iter().map(|r| serde_json::to_string(r).unwrap()));
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    let app = sonde_analysis::run::RunFile::open_lean(&path).unwrap();
    Run {
        records: app.records.to_vec(),
        ..Default::default()
    }
}

/// `n` small objects, each made as `as_it_is` says.
fn smalls(n: usize, as_it_is: impl Fn(&mut Record, usize)) -> Run {
    let mut r = Run::default();
    for i in 0..n {
        as_it_is(r.send("PutObject", &format!("out/{i:04}.json"), 100), i);
    }
    r
}

#[test]
fn small_files_that_are_each_one_of_its_own_are_no_small_files() {
    let found = |r: &Run| {
        let whole = r.found("obs.small").is_some();
        assert_eq!(lean(r).found("obs.small").is_some(), whole, "read lean");
        whole
    };
    assert!(found(&smalls(80, |_, _| {})));
    let with = |name: &'static str, value: &'static str| {
        found(&smalls(80, move |r, _| says(r, name, value)))
    };
    assert!(!with("content-type", "image/svg+xml"));
    assert!(!with("Content-Type", "text/javascript; charset=utf-8"));
    assert!(!with("x-amz-meta-operator", "kim"));
    // what records are, and what a tool keeps of its own
    assert!(with("content-type", "application/json"));
    assert!(with("x-amz-meta-mtime", "1700000000"));
    assert!(with("x-amz-meta-slatedbputid", "01M6"));
    // a job's scratch: deleted again in the run
    let mut scratch = smalls(80, |_, _| {});
    scratch.delete(
        &(0..80)
            .map(|i| format!("out/{i:04}.json"))
            .collect::<Vec<_>>(),
    );
    assert!(!found(&scratch));
}

#[test]
fn keys_that_come_late_and_sort_before_the_cursor_are_found() {
    let run = |after: &str, late: &str, read: bool| {
        let mut r = Run::default();
        r.put("in/0900-a.csv", 10);
        r.put("in/0905-a.csv", 10);
        r.list("in/", 2, false);
        r.get("in/0900-a.csv", 10);
        r.get("in/0905-a.csv", 10);
        r.put(late, 10);
        r.put(&late.replace("-b", "-c"), 10);
        r.put("in/0910-a.csv", 10);
        let l = r.list("in/", 1, false).lists_mut();
        l.query.push(("start-after".into(), after.into()));
        r.get("in/0910-a.csv", 10);
        if read {
            r.get(late, 10);
            r.get(&late.replace("-b", "-c"), 10);
        }
        r.found("obs.latekeys")
    };
    let o = run("in/0905-a.csv", "in/0903-b.csv", false).unwrap();
    assert_eq!((o.level, arg(&o, "n")), ("warn", "2".into()));
    assert_eq!(arg(&o, "key"), "b/in/0903-b.csv");
    // after the cursor, read by name, or gone back over
    assert!(run("in/0905-a.csv", "in/0907-b.csv", false).is_none());
    assert!(run("in/0905-a.csv", "in/0903-b.csv", true).is_none());
    assert!(run("in/0850", "in/0903-b.csv", false).is_none());
    assert!(run("", "in/0903-b.csv", false).is_none());
}

#[test]
fn parts_of_a_longer_write_read_with_the_new_ones_are_found() {
    let part = |i: usize| format!("t/day=1/part-{i:05}.parquet");
    let run = |clean: bool, read: usize| {
        let mut r = Run::default();
        (0..12).for_each(|i| r.put(&part(i), 1000));
        if clean {
            r.delete(&(0..12).map(part).collect::<Vec<_>>());
        }
        (0..8).for_each(|i| r.put(&part(i), 1000));
        r.list("t/day=1/", 12, false);
        (0..read).for_each(|i| r.get(&part(i), 1000));
        r.found("obs.leftover")
    };
    let o = run(false, 12).unwrap();
    assert_eq!(
        (o.level, arg(&o, "n"), arg(&o, "m")),
        ("warn", "4".into(), "8".into())
    );
    assert_eq!(arg(&o, "key"), "b/t/day=1/part-00008.parquet");
    assert!(run(true, 8).is_none());
    assert!(run(false, 8).is_none());
}

#[test]
fn what_a_replacing_copy_does_not_say_again_is_found() {
    let run = |put: &[(&str, &str)], copy: &[(&str, &str)]| {
        let mut r = Run::default();
        let p = r.send("PutObject", "site/a.css", 100);
        put.iter().for_each(|(n, v)| says(p, n, v));
        let c = r.send("CopyObject", "site/a.css", 0);
        says(c, "x-amz-copy-source", "b/site/a.css");
        copy.iter().for_each(|(n, v)| says(c, n, v));
        let of = |r: &Run| r.found("obs.metalost").map(|o| arg(&o, "what"));
        assert_eq!(of(&r), of(&lean(&r)));
        of(&r)
    };
    let made = [("content-type", "text/css"), ("content-encoding", "gzip")];
    let replace = ("x-amz-metadata-directive", "REPLACE");
    let cache = ("cache-control", "max-age=60");
    assert_eq!(
        run(&made, &[replace, cache]).unwrap(),
        "Content-Type, Content-Encoding"
    );
    assert_eq!(
        run(&made, &[replace, cache, made[0]]).unwrap(),
        "Content-Encoding"
    );
    assert!(run(&made, &[replace, cache, made[0], made[1]]).is_none());
    // the store's own copy keeps all; one that says nothing means to clear it
    assert!(run(&made, &[cache]).is_none());
    assert!(run(&made, &[replace]).is_none());
    assert!(
        run(
            &[("content-type", "application/octet-stream")],
            &[replace, cache]
        )
        .is_none()
    );
}

#[test]
fn small_or_short_lived_objects_in_a_cold_class_are_found() {
    let run = |bytes: u64, class: &str, delete: bool| {
        let mut r = Run::default();
        let all = keys("tmp/", 20);
        for k in &all {
            says(r.send("PutObject", k, bytes), "x-amz-storage-class", class);
        }
        if delete {
            r.delete(&all);
        }
        r.found("obs.coldsmall")
            .map(|o| o.phrases[0].key.to_string())
    };
    assert_eq!(run(4096, "STANDARD_IA", false).unwrap(), "obs.coldsmall");
    assert_eq!(
        run(4 << 20, "GLACIER_IR", true).unwrap(),
        "obs.coldsmall.gone"
    );
    assert!(run(4 << 20, "STANDARD_IA", false).is_none());
    assert!(run(4096, "STANDARD", true).is_none());
    assert!(run(4096, "INTELLIGENT_TIERING", true).is_none());
}

#[test]
fn an_object_rewritten_a_piece_at_a_time_is_found() {
    let run = |objects: usize, rounds: usize, grows: u64| {
        let mut r = Run::default();
        for o in 0..objects {
            for i in 0..rounds as u64 {
                let k = format!("a.zarr/c/{o}");
                r.get(&k, (100 << 10) + i * grows);
                r.put(&k, (100 << 10) + (i + 1) * grows);
            }
        }
        (r.found("obs.piecemeal"), r.found("obs.rmw").is_some())
    };
    let (o, rmw) = run(1, 24, 0);
    let o = o.unwrap();
    assert_eq!((o.level, arg(&o, "n"), rmw), ("info", "24".into(), false));
    // (once is what it takes)
    assert_eq!(o.saves_requests, 46);
    let (few, rmw) = run(1, 5, 0);
    assert!(few.is_none() && rmw);
    // chunks that compress to more as they fill; one log that grows
    assert!(run(3, 24, 100 << 10).0.is_some());
    assert!(run(1, 24, 100 << 10).0.is_none());
}

// what a program takes for granted of names, times and order (48.0)

impl Run {
    /// A write whose answer says `etag`, sent at `at` ms and taking `ms`.
    fn put_at(&mut self, at: i64, ms: f64, key: &str, etag: &str) -> &mut Record {
        self.at = at - 60;
        let r = self.send("PutObject", key, 100);
        r.latency_ms = ms;
        r.lists_mut()
            .response_headers
            .push(Header::new("etag", etag));
        r
    }

    fn miss_at(&mut self, at: i64, key: &str) -> &mut Record {
        self.at = at - 60;
        let r = self.send("HeadObject", key, 0);
        r.status = Some(404);
        r.latency_ms = 10.0;
        r
    }
}

#[test]
fn two_writes_of_one_second_under_a_name_from_the_clock() {
    // (the run begins at 22:13:20 UTC)
    let run = |names: [&str; 3], etags: [&str; 3], read: bool| {
        let mut r = Run::default();
        r.put_at(100, 20.0, names[0], etags[0]);
        if read {
            r.get(names[0], 100);
        }
        r.put_at(400, 20.0, names[1], etags[1]);
        r.put_at(700, 20.0, names[2], etags[2]);
        r.found("obs.clockkeys")
    };
    let one = ["log/web-221320.gz"; 3];
    let o = run(one, ["1", "2", "3"], false).unwrap();
    assert!(o.text.starts_with("2 writes under"), "{}", o.text);
    // the same contents sent again, one read before, a name of its own each
    assert!(run(one, ["1", "1", "1"], false).is_none());
    assert!(run(one, ["1", "2", "2"], true).is_none());
    let own = ["log/221320-a.gz", "log/221320-b.gz", "log/221320-c.gz"];
    assert!(run(own, ["1", "2", "3"], false).is_none());
    // a name that is no clock's, written over: its own business
    assert!(run(["state.json"; 3], ["1", "2", "3"], false).is_none());
}

#[test]
fn the_last_by_name_is_not_the_newest_past_nine() {
    let run = |numbers: &[&str], read: &[&str]| {
        let mut r = Run::default();
        for n in numbers {
            r.put(&format!("ck/step-{n}.npz"), 100);
        }
        r.list("ck/", numbers.len(), false);
        for n in read {
            r.get(&format!("ck/step-{n}.npz"), 100);
        }
        r.found("obs.nameorder")
    };
    let o = run(&["8", "9", "10", "11"], &["9"]).unwrap();
    assert!(o.text.contains("step-11.npz"), "{}", o.text);
    // the newest, all of them, one asked for that is no last, and of a width
    assert!(run(&["8", "9", "10", "11"], &["11"]).is_none());
    assert!(run(&["8", "9", "10", "11"], &["8", "9", "10", "11"]).is_none());
    assert!(run(&["8", "9", "10", "11"], &["10"]).is_none());
    assert!(run(&["08", "09", "10", "11"], &["09"]).is_none());
}

#[test]
fn a_key_two_look_for_and_both_write() {
    let run = |second_look: i64, guarded: bool| {
        let mut r = Run::default();
        r.miss_at(100, "links/sale.json");
        r.miss_at(second_look, "links/sale.json");
        for (at, etag) in [(130, "1"), (145, "2")] {
            let put = r.put_at(at.max(second_look + 15), 20.0, "links/sale.json", etag);
            if guarded {
                put.lists_mut()
                    .request_headers
                    .push(Header::new("if-none-match", "*"));
            }
        }
        r.records.sort_by_key(|x| x.time);
        r
    };
    assert!(run(105, false).found("obs.raced").is_some());
    assert!(run(105, true).found("obs.raced").is_none());
    // one waits for a key a job writes twice: by two lines of its code
    let mut waits = run(105, false);
    for (i, line) in [(2, "job.py:10 start"), (3, "job.py:40 end")] {
        waits.records[i]
            .lists_mut()
            .request_headers
            .push(Header::new("x-sonde-caller", line));
    }
    assert!(waits.found("obs.raced").is_none());
    // one writes it, and a thread of its own only waits for it
    let mut waits = run(105, false);
    for (i, way) in [
        (0, "job.py:7 serve"),
        (1, "job.py:7 serve"),
        (2, "job.py:30 publish < job.py:50 <module>"),
        (3, "job.py:30 publish < job.py:50 <module>"),
    ] {
        let l = waits.records[i].lists_mut();
        l.request_headers.push(Header::new("x-sonde-path", way));
    }
    assert!(waits.found("obs.raced").is_none());
    // one that read what it wrote before it wrote it again (kopia's own file)
    let mut again = run(105, false);
    let mut read = again.records[0].clone();
    read.id = 99;
    read.status = Some(200);
    read.time = again.records[2].time
        + chrono::Duration::microseconds((again.records[2].latency_ms * 1000.0) as i64);
    read.latency_ms = 0.1;
    again.records[3].time = read.time + chrono::Duration::milliseconds(5);
    again.records.push(read);
    assert!(again.found("obs.raced").is_none());
}

#[test]
fn what_comes_while_a_round_is_at_work_is_passed_over() {
    let run = |passes: bool| {
        let mut r = Run::default();
        for round in 0..3 {
            r.list("in/", 4 * round, false);
            if round > 0 {
                for i in 0..4 {
                    // (two came while the round before was at work)
                    if i >= 2 || !passes {
                        r.get(&format!("in/{}{i}.json", round - 1), 100);
                    }
                }
            }
            for i in 0..4 {
                r.put(&format!("in/{round}{i}.json"), 100);
            }
        }
        r.list("in/", 12, false);
        for i in 0..4 {
            if i >= 2 || !passes {
                r.get(&format!("in/2{i}.json"), 100);
            }
        }
        r
    };
    let o = run(true).found("obs.passedover").unwrap();
    assert!(o.text.starts_with("6 objects"), "{}", o.text);
    assert!(run(false).found("obs.passedover").is_none());
    // one read of every two, whatever its time: chosen by something else
    let mut some = run(false);
    some.records.retain(|x| {
        x.kind != "GetObject" || x.key.as_deref().is_some_and(|k| k.ends_with("1.json"))
    });
    assert!(some.found("obs.passedover").is_none());
}

#[test]
fn an_input_moved_away_before_its_output_is_there() {
    let run = |first: bool, on: bool| {
        let mut r = Run::default();
        for i in 0..4 {
            let (from, to) = (format!("in/{i}.json"), format!("done/{i}.json"));
            if !first {
                r.get(&from, 100);
                r.put(&format!("out/{i}.json"), 100);
            }
            let c = r.send("CopyObject", &to, 0);
            c.lists_mut()
                .request_headers
                .push(Header::new("x-amz-copy-source", format!("b/{from}")));
            r.send("DeleteObject", &from, 0);
            if first {
                r.get(&to, 100);
                r.put(&format!("out/{i}.json"), 100);
            }
            if on {
                r.send("DeleteObject", &to, 0);
            }
        }
        r.found("obs.movedfirst")
    };
    let o = run(true, false).unwrap();
    assert!(
        o.text.starts_with("4 objects moved to b/done/"),
        "{}",
        o.text
    );
    assert!(run(false, false).is_none());
    // taken in hand, and out of it once it is dealt with
    assert!(run(true, true).is_none());
}

#[test]
fn one_line_that_makes_a_client_each_time() {
    let run = |own: bool| {
        let mut r = Run::default();
        for i in 0..60 {
            let page = i % 2 == 0;
            let x = r.send("GetObject", &format!("p/{i}"), 100);
            let l = x.lists_mut();
            let line = if page {
                "app.py:44 page"
            } else {
                "app.py:9 meta"
            };
            l.request_headers.push(Header::new("x-sonde-caller", line));
            l.request_headers
                .push(Header::new("user-agent", "Boto3/1.43 md/Botocore#1.43"));
            if i == 1 || (page && own) {
                l.response_headers.push(Header::new("x-sonde-conn", "new"));
            }
        }
        r.found("obs.connections.line")
    };
    let o = run(true).unwrap();
    assert!(o.text.contains("app.py:44 page"), "{}", o.text);
    assert!(run(false).is_none());
}

/// What is found of a run, the same whether its records are whole or as its
/// file is read for a report.
fn both(r: &Run, key: &str) -> Option<Observation> {
    let (whole, file) = (r.found(key), lean(r).found(key));
    let said = |o: &Option<Observation>| o.as_ref().map(|o| o.text.clone());
    assert_eq!(said(&whole), said(&file));
    whole
}

fn etag(r: &mut Record, tag: &str) {
    (r.lists_mut().response_headers).push(Header::new("etag", format!("\"{tag}\"")));
}

#[test]
fn ranges_that_share_a_byte() {
    let run = |over: u64| {
        let mut r = Run::default();
        for i in 0..5u64 {
            let (a, b) = (i * 1000, i * 1000 + 999 + over);
            says(
                r.send("GetObject", "a.log", 1000),
                "range",
                &format!("bytes={a}-{b}"),
            );
        }
        both(&r, "obs.overlap")
    };
    let o = run(1).unwrap();
    assert!(o.text.starts_with("4 ranges of b/a.log"), "{}", o.text);
    assert!(run(0).is_none());
    // a window that goes back over what it read is no joint
    assert!(run(100).is_none());
}

#[test]
fn a_write_held_to_a_later_look_than_its_read() {
    let run = |changed: bool, looks: &str| {
        let mut r = Run::default();
        etag(r.send("PutObject", "team.json", 10), "v1");
        etag(r.send("GetObject", "team.json", 10), "v1");
        if changed {
            etag(r.send("PutObject", "team.json", 10), "v2");
        }
        let now = if changed { "v2" } else { "v1" };
        let h = r.send("HeadObject", "team.json", 0);
        etag(h, now);
        says(h, "x-sonde-caller", &format!("app.py:9 {looks}"));
        let w = r.send("PutObject", "team.json", 10);
        etag(w, "v3");
        says(w, "if-match", &format!("\"{now}\""));
        says(w, "x-sonde-caller", "app.py:10 save");
        both(&r, "obs.laterlook")
    };
    let o = run(true, "save").unwrap();
    assert!(o.text.starts_with("1 write held"), "{}", o.text);
    assert!(run(false, "save").is_none());
    // a watcher's look is not the writer's
    assert!(run(true, "watch").is_none());
}

#[test]
fn an_input_sent_anew_and_deleted_unread() {
    let run = |held: bool, all: bool| {
        let mut r = Run::default();
        for i in 0..4 {
            let k = format!("inbox/{}.csv", ["alder", "birch", "cedar", "maple"][i]);
            etag(r.send("PutObject", &k, 10), &format!("a{i}"));
            etag(r.send("GetObject", &k, 10), &format!("a{i}"));
            if i == 1 || all {
                etag(r.send("PutObject", &k, 10), &format!("b{i}"));
            }
            let d = r.send("DeleteObject", &k, 0);
            if held {
                says(d, "if-match", &format!("\"a{i}\""));
            }
        }
        both(&r, "obs.deletednewer")
    };
    let o = run(false, false).unwrap();
    assert!(o.text.starts_with("1 object under b/inbox/"), "{}", o.text);
    assert!(o.text.contains("birch"), "{}", o.text);
    assert!(run(true, false).is_none());
    // its own scratch, written again each time
    assert!(run(false, true).is_none());
}

#[test]
fn a_sites_files_with_no_type() {
    let run = |keys: &[&str], kind: Option<&str>| {
        let mut r = Run::default();
        for k in keys {
            let w = r.send("PutObject", k, 10);
            if let Some(kind) = kind {
                says(w, "content-type", kind);
            }
        }
        both(&r, "obs.untyped")
    };
    let site = ["www/index.html", "www/site.css", "www/app.js"];
    let o = run(&site, None).unwrap();
    assert!(
        o.text.starts_with("3 files of a web site under b/www/"),
        "{}",
        o.text
    );
    assert!(run(&site, Some("binary/octet-stream")).is_some());
    assert!(run(&site, Some("text/html")).is_none());
    // a crawler's pages are data
    assert!(run(&["raw/1.html", "raw/2.html", "raw/3.html"], None).is_none());
}

#[test]
fn an_object_written_again_and_kept_for_a_year() {
    let run = |cache: &str, new: bool| {
        let mut r = Run::default();
        for i in 0..4 {
            let w = r.send("PutObject", "live/index.m3u8", 10);
            etag(w, &format!("v{}", if new { i } else { 0 }));
            says(w, "cache-control", cache);
        }
        both(&r, "obs.cachedlong")
    };
    let o = run("public, max-age=31536000, immutable", true).unwrap();
    assert!(
        o.text.contains("(b/live/index.m3u8, 4 times)"),
        "{}",
        o.text
    );
    assert!(run("max-age=31536000", false).is_none());
    assert!(run("max-age=5", true).is_none());
    assert!(run("no-cache, max-age=31536000", true).is_none());
}

#[test]
fn tags_sent_apart_from_their_object() {
    let run = |scanned: bool| {
        let mut r = Run::default();
        for i in 0..30 {
            let k = format!("in/{i}.pdf");
            r.put(&k, 10);
            if scanned {
                r.get(&k, 10);
            }
            r.send("PutObjectTagging", &k, 10);
        }
        both(&r, "obs.tagged")
    };
    let o = run(false).unwrap();
    assert!(o.text.starts_with("30 objects under b/in/"), "{}", o.text);
    assert!(run(true).is_none());
}

#[test]
fn an_input_deleted_in_its_turn_is_no_batch() {
    let run = |turn: bool| {
        let mut r = Run::default();
        for i in 0..40 {
            r.get(&format!("spool/{i}.json"), 10);
            r.put(&format!("labels/{i}.pdf"), 10);
            if turn {
                r.send("DeleteObject", &format!("spool/{i}.json"), 0);
            }
        }
        for i in (0..40).filter(|_| !turn) {
            r.send("DeleteObject", &format!("spool/{i}.json"), 0);
        }
        r.found("obs.deletes")
    };
    assert!(run(false).is_some());
    assert!(run(true).is_none());
}

fn named(r: &mut Run, prefix: &str, new: &[(&str, i64)], keys: usize) {
    let at = 1_700_000_000;
    let said: String = new
        .iter()
        .map(|(k, s)| format!("{} 10 {k}\n", at + s))
        .collect();
    let l = r.list(prefix, keys, false).lists_mut();
    l.response_headers
        .push(Header::new(reqlog::LISTED_HEADER, said));
}

/// Three rounds of a program that reads a folder others write in: each
/// round's listing names what came since, and `skips` is never asked for.
fn rounds(skips: &[&str]) -> Run {
    let mut r = Run::default();
    named(&mut r, "in/", &[], 0);
    for round in 0..3 {
        r.at = (round + 1) * 10_000;
        let keys: Vec<String> = (0..4)
            .map(|n| format!("in/{}.json", round * 4 + n))
            .collect();
        let new: Vec<(&str, i64)> = keys
            .iter()
            .enumerate()
            .map(|(n, k)| (k.as_str(), round * 10 + 2 + n as i64))
            .collect();
        named(&mut r, "in/", &new, 4 * (round as usize + 1));
        for k in keys.iter().filter(|k| !skips.contains(&k.as_str())) {
            r.get(k, 10);
        }
    }
    r
}

#[test]
fn what_came_and_was_never_read_is_found_however_it_was_missed() {
    let missed = rounds(&["in/2.json", "in/5.json"]);
    let o = missed.found("obs.neverread").unwrap();
    assert_eq!((o.level, arg(&o, "n")), ("warn", "2".into()));
    assert_eq!(arg(&o, "key"), "b/in/2.json");
    assert!(rounds(&[]).found("obs.neverread").is_none());
    // one alone may be left on purpose; the last two, its next round may read
    assert!(rounds(&["in/5.json"]).found("obs.neverread").is_none());
    assert!(
        rounds(&["in/10.json", "in/11.json"])
            .found("obs.neverread")
            .is_none()
    );
    let came = whole(&missed).came.unwrap();
    assert_eq!(
        (came.came, came.asked, came.missed, came.looks.len()),
        (12, 10, 2, 4)
    );
    assert_eq!(came.folder, "b/in/");
}

fn whole(r: &Run) -> sonde_analysis::why::Why {
    let at = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/python-paths.sonde"
    );
    let mut run = sonde_analysis::run::RunFile::open(std::path::Path::new(at)).unwrap();
    run.records = r.records.clone();
    sonde_analysis::view::Analysis::of(&run, &Default::default()).why
}

#[test]
fn a_run_rests_on_what_nothing_in_it_makes_sure_of() {
    use sonde_analysis::premises::Kind::{self, *};
    let rests = |r: &Run| -> Vec<Kind> {
        (whole(r).premises).map_or(Vec::new(), |x| x.premises.iter().map(|p| p.kind).collect())
    };
    let held = |r: &mut Run| {
        let l = r.records.last_mut().unwrap().lists_mut();
        l.request_headers.push(Header::new("if-match", "\"e\""));
    };
    // read, then written back
    let edit = |held_to: bool| {
        let mut r = Run::default();
        r.get("s/report.json", 10);
        r.put("s/report.json", 12);
        if held_to {
            held(&mut r);
        }
        r
    };
    assert_eq!(rests(&edit(false)), [Alone]);
    assert_eq!(rests(&edit(true)), []);
    let x = whole(&edit(false)).premises.unwrap();
    assert_eq!(x.premises[0].trial, Some("other-writer"));
    // a thread that watches what the main one writes reads for itself
    let watched = |twice: bool| {
        let mut r = Run::default();
        r.get("state.json", 40);
        if twice {
            r.get("state.json", 40);
        }
        r.put("state.json", 40);
        let writes = r.records.len() - 1;
        for (i, x) in r.records.iter_mut().enumerate() {
            let way = match i == writes {
                true => "a.py:9 save < a.py:20 <module>",
                false => "a.py:3 look",
            };
            let headers = &mut x.lists_mut().request_headers;
            headers.push(Header::new("x-sonde-path", way));
        }
        whole(&r).premises.is_some_and(|x| !x.premises.is_empty())
    };
    assert!(
        watched(false),
        "read by a worker, written by the main thread"
    );
    assert!(!watched(true));
    let w = &x.windows[0];
    assert_eq!((w.look, w.act, w.broken, w.held), (1, 2, false, false));
    // written with nothing read of it, or a listing alone: rests on nothing
    let mut writes = Run::default();
    writes.put("s/a.json", 10);
    writes.put("s/b.json", 10);
    assert_eq!(rests(&writes), []);
}

#[test]
fn a_folder_of_names_listed_for_nothing_is_found() {
    let run = |asked: usize| {
        let mut r = Run::default();
        for n in 0..12 {
            // (with nothing written under it, it is a folder listed again)
            r.put(&format!("lib/new-{n}.txt"), 10);
            r.list("lib/", 100, false);
            if n < asked {
                (0..10).for_each(|i| r.get(&format!("lib/{n}-{i}.txt"), 10));
            }
        }
        r
    };
    let o = run(0).found("obs.unusednames").unwrap();
    assert_eq!(o.level, "warn");
    assert!(run(12).found("obs.unusednames").is_none());
}

#[test]
fn bytes_downloaded_again_by_ranges_that_overlap_are_found() {
    const MB: u64 = 1 << 20;
    let run = |to_the_end: bool| {
        let mut r = Run::default();
        for n in 0..12u64 {
            let (start, end) = (
                n * MB / 4,
                if to_the_end { 8 * MB } else { (n + 1) * MB / 4 },
            );
            r.get("t/prices.bin", end - start);
            let x = r.records.last_mut().unwrap();
            x.status = Some(206);
            let l = x.lists_mut();
            l.request_headers
                .push(Header::new("range", format!("bytes={start}-{}", end - 1)));
            l.response_headers.push(Header::new("etag", "\"e\""));
            l.response_headers.push(Header::new(
                "content-range",
                format!("bytes {start}-{}/{}", end - 1, 8 * MB),
            ));
        }
        r
    };
    assert_eq!(run(true).found("obs.readagain").unwrap().level, "warn");
    assert!(run(false).found("obs.readagain").is_none());
}

#[test]
fn a_state_read_as_a_program_begins_and_saved_again_and_again_has_one_writer() {
    let run = |writes: usize| {
        let mut r = Run::default();
        r.put("s/progress.json", 10);
        for _ in 0..3 {
            r.get("s/progress.json", 10);
            r.get("s/progress.json", 10);
            (0..writes).for_each(|_| r.put("s/progress.json", 10));
        }
        r
    };
    // two that read, then two that write: one of the changes is lost
    assert_eq!(run(2).found("obs.rmw").unwrap().level, "warn");
    // its own saves: the state it keeps, nothing to say (51.0)
    assert!(run(5).found("obs.rmw").is_none());
}

#[test]
fn a_cursor_that_stays_behind_takes_no_order_for_granted() {
    use sonde_analysis::premises::Kind;
    // each look goes on from `back` names before the last one seen
    let rests = |back: usize| {
        let mut r = Run::default();
        for n in [3, 6, 9] {
            (n - 3..n).for_each(|i| r.put(&format!("s/{i:03}.json"), 10));
            let l = r.list("s/", 3, false).lists_mut();
            // (a name that sorts after them all is of another kind)
            let names = (0..n).map(|i| format!("s/{i:03}.json"));
            let said: Vec<String> = (names.chain(["s/_last".into()]))
                .map(|k| format!("1704067200 10 {k}"))
                .collect();
            l.response_headers
                .push(Header::new("x-sonde-listed", said.join("\n")));
            if n > 3 {
                let after = format!("s/{:03}.json", n - 4 - back);
                l.query.push(("start-after".into(), after.into()));
            }
        }
        (whole(&r).premises).map_or(0, |x| {
            (x.premises.iter())
                .filter(|p| p.kind == Kind::InOrder)
                .count()
        })
    };
    assert_eq!((rests(0), rests(1)), (1, 0));
}

// ---- 50.0: what a run did to its data, each beside its look-alike

/// `op` of `key` by the function `by`, its contents `tag`.
fn by<'a>(r: &'a mut Run, op: &str, key: &str, by: &str, tag: &str) -> &'a mut Record {
    r.at += 60;
    let x = r.send(op, key, tag.len() as u64 + 600);
    says(x, "x-sonde-caller", by);
    if !tag.is_empty() {
        etag(x, tag);
    }
    x
}

fn looks(r: &mut Run, prefix: &str, keys: usize, who: &str) {
    r.at += 60;
    says(r.list(prefix, keys, false), "x-sonde-caller", who);
}

/// The same found of the whole records as of the app's lean ones, or not at
/// all.
fn is(r: &Run, key: &str, n: Option<&str>) {
    let o = both(r, key);
    assert_eq!(
        o.as_ref().map(|o| (o.level, arg(o, "n"))),
        n.map(|n| ("warn", n.to_string())),
        "{key}: {o:?}"
    );
}

#[test]
fn a_number_taken_by_a_count_that_stands_already() {
    let run = |deleted: bool, read: bool, held: bool| {
        let mut r = Run::default();
        for n in 1..6 {
            looks(&mut r, "quotes/", n - 1, "app.py:5 store");
            let k = format!("quotes/Q-{n:04}.json");
            by(&mut r, "PutObject", &k, "app.py:7 store", &format!("v{n}"));
        }
        if deleted {
            by(
                &mut r,
                "DeleteObject",
                "quotes/Q-0002.json",
                "app.py:9 withdraw",
                "",
            );
        }
        if read {
            by(
                &mut r,
                "GetObject",
                "quotes/Q-0005.json",
                "app.py:12 show",
                "v5",
            );
        }
        looks(&mut r, "quotes/", 4, "app.py:5 store");
        let n = if deleted { 5 } else { 6 };
        let k = format!("quotes/Q-{n:04}.json");
        let w = by(&mut r, "PutObject", &k, "app.py:7 store", "v6");
        if held {
            says(w, "if-none-match", "*");
        }
        r
    };
    is(&run(true, false, false), "obs.nameinuse", Some("1"));
    // the next number was free; what stood there was read; the store refuses
    // a name in use
    is(&run(false, false, false), "obs.nameinuse", None);
    is(&run(true, true, false), "obs.nameinuse", None);
    is(&run(true, false, true), "obs.nameinuse", None);
}

#[test]
fn a_round_made_of_the_round_before() {
    let run = |early: bool, looked: bool| {
        let mut r = Run::default();
        let write = |r: &mut Run, round: usize| {
            for n in 0..6 {
                let (k, tag) = (format!("parts/{n}.json"), format!("r{round}-{n}"));
                by(r, "PutObject", &k, "app.py:5 score", &tag);
            }
        };
        let merge = |r: &mut Run, round: usize| {
            if looked {
                looks(r, "parts/", 6, "app.py:9 wait");
            }
            for n in 0..6 {
                let (k, tag) = (format!("parts/{n}.json"), format!("r{round}-{n}"));
                by(r, "GetObject", &k, "app.py:12 merge", &tag);
            }
            let k = format!("whole/{}.json", r.at);
            by(r, "PutObject", &k, "app.py:14 merge", &format!("w{round}"));
        };
        write(&mut r, 1);
        merge(&mut r, 1);
        if early {
            merge(&mut r, 1);
            write(&mut r, 2);
        } else {
            write(&mut r, 2);
            merge(&mut r, 2);
        }
        r
    };
    is(&run(true, true), "obs.staleround", Some("6"));
    is(&run(false, true), "obs.staleround", None);
    // nothing waited for: a report made again as it pleases
    is(&run(true, false), "obs.staleround", None);
}

#[test]
fn what_a_program_made_taken_for_its_input() {
    let run = |out: &str| {
        let mut r = Run::default();
        let names: Vec<String> = (0..6).map(|n| format!("IMG_{n:04}.jpg")).collect();
        for n in &names {
            by(
                &mut r,
                "GetObject",
                &format!("in/{n}"),
                "app.py:5 preview",
                n,
            );
            let k = format!("{out}preview_{n}");
            by(
                &mut r,
                "PutObject",
                &k,
                "app.py:7 preview",
                &format!("p{n}"),
            );
        }
        for n in names.iter().filter(|_| out == "in/") {
            let k = format!("in/preview_{n}");
            by(
                &mut r,
                "GetObject",
                &k,
                "app.py:5 preview",
                &format!("p{n}"),
            );
            let k = format!("in/preview_preview_{n}");
            by(
                &mut r,
                "PutObject",
                &k,
                "app.py:7 preview",
                &format!("pp{n}"),
            );
        }
        r
    };
    is(&run("in/"), "obs.ownoutput", Some("6"));
    is(&run("made/"), "obs.ownoutput", None);
    // a name that says a word twice by itself is nobody's output
    let mut r = Run::default();
    for n in 0..4 {
        let k = format!("in/night_night_{n}.jpg");
        by(&mut r, "PutObject", &k, "app.py:3 fill", &k);
    }
    is(&r, "obs.ownoutput", None);
}

#[test]
fn a_name_used_as_the_event_spells_it() {
    let run = |there: bool, again: bool| {
        let mut r = Run::default();
        for k in ["in/Elm Street 4/a.dxf", "in/Oak Lane 1/b.dxf"] {
            if there {
                by(&mut r, "PutObject", k, "app.py:3 upload", k);
            }
            let spelt = k.replace(' ', "+");
            by(&mut r, "GetObject", &spelt, "app.py:9 handle", "").status = Some(404);
            if again {
                by(&mut r, "GetObject", k, "app.py:11 handle", k);
            }
        }
        r
    };
    let o = both(&run(true, false), "obs.misspelt").unwrap();
    assert_eq!(arg(&o, "n"), "2");
    assert_eq!(arg(&o, "real"), "in/Elm Street 4/a.dxf");
    // nothing stands there; it looks for both on purpose
    is(&run(false, false), "obs.misspelt", None);
    is(&run(true, true), "obs.misspelt", None);
}

#[test]
fn a_set_deleted_under_its_reader() {
    let run = |deleter: &str, part_way: bool| {
        let mut r = Run::default();
        let k = |n: usize| format!("set-1/{n}.json");
        for n in 0..8 {
            by(
                &mut r,
                "PutObject",
                &k(n),
                "app.py:3 publish",
                &format!("v{n}"),
            );
        }
        for n in (0..4).filter(|_| part_way) {
            by(
                &mut r,
                "GetObject",
                &k(n),
                "app.py:20 read",
                &format!("v{n}"),
            );
        }
        for n in 0..8 {
            by(&mut r, "DeleteObject", &k(n), deleter, "");
        }
        for n in 4..8 {
            by(&mut r, "GetObject", &k(n), "app.py:20 read", "").status = Some(404);
        }
        r
    };
    is(&run("app.py:9 tidy", true), "obs.deletedinuse", Some("4"));
    // deleted by who read it: a queue
    is(&run("app.py:22 read", true), "obs.deletedinuse", None);
    // gone before the reader began
    is(&run("app.py:9 tidy", false), "obs.deletedinuse", None);
}

#[test]
fn tags_put_over_the_tags_before() {
    let run = |asked: bool, whole: bool| {
        let mut r = Run::default();
        for n in 0..3 {
            let k = format!("letters/{n}.txt");
            let w = by(&mut r, "PutObject", &k, "app.py:3 store", &k);
            says(w, "x-amz-tagging", "client=K1&retention=7y");
            if asked {
                by(&mut r, "GetObjectTagging", &k, "app.py:8 sent", "");
            }
            let old = "<Tag><Key>client</Key><Value>K1</Value></Tag><Tag><Key>retention</Key><Value>7y</Value></Tag>";
            let old = if whole { old } else { "" };
            let t = by(&mut r, "PutObjectTagging", &k, "app.py:9 sent", "");
            t.rare_mut().request_body = Some(format!(
                "<Tagging><TagSet>{old}<Tag><Key>state</Key><Value>sent</Value></Tag></TagSet></Tagging>"
            ));
        }
        r
    };
    let o = both(&run(false, false), "obs.tagslost").unwrap();
    assert_eq!(arg(&o, "what"), "client, retention");
    is(&run(true, false), "obs.tagslost", None);
    is(&run(false, true), "obs.tagslost", None);
}

#[test]
fn an_old_one_made_the_newest_by_a_copy_onto_itself() {
    let run = |copied: bool, reads: &[&str]| {
        let mut r = Run::default();
        let all = ["lift-2.8.0.bin", "lift-2.8.1.bin", "lift-2.10.0.bin"];
        for k in all {
            by(
                &mut r,
                "PutObject",
                &format!("fw/{k}"),
                "app.py:3 release",
                k,
            );
        }
        for k in all.iter().take(2).filter(|_| copied) {
            let w = by(
                &mut r,
                "CopyObject",
                &format!("fw/{k}"),
                "app.py:9 colder",
                k,
            );
            says(w, "x-amz-copy-source", &format!("b/fw/{k}"));
        }
        looks(&mut r, "fw/", 3, "app.py:14 newest");
        for k in reads {
            by(
                &mut r,
                "GetObject",
                &format!("fw/{k}"),
                "app.py:16 newest",
                k,
            );
        }
        both(&r, "obs.renewed")
    };
    let o = run(true, &["lift-2.8.1.bin"]).unwrap();
    assert_eq!(arg(&o, "newest"), "lift-2.10.0.bin");
    assert!(run(true, &["lift-2.10.0.bin"]).is_none());
    assert!(run(false, &["lift-2.8.1.bin"]).is_none());
    // each read, whatever its time
    assert!(run(true, &["lift-2.8.0.bin", "lift-2.8.1.bin"]).is_none());
}

#[test]
fn a_body_refused_and_stored_nowhere() {
    let run = |same: bool, again: bool| {
        let mut r = Run::default();
        for n in 0..3 {
            let k = format!("hours/{n}.jsonl");
            let w = by(&mut r, "PutObject", &k, "app.py:3 flush", "a");
            says(w, "if-none-match", "*");
            let w = by(
                &mut r,
                "PutObject",
                &k,
                "app.py:3 flush",
                if same { "a" } else { "" },
            );
            says(w, "if-none-match", "*");
            w.request_bytes = Some(if same { 601 } else { 900 + n }).into();
            w.status = Some(412);
            if again {
                let k = format!("hours/{n}-1.jsonl");
                by(&mut r, "PutObject", &k, "app.py:5 flush", "b").request_bytes =
                    Some(900 + n).into();
            }
        }
        r
    };
    is(&run(false, false), "obs.notstored", Some("3"));
    // the same sent twice; sent again under the next name
    is(&run(true, false), "obs.notstored", None);
    is(&run(false, true), "obs.notstored", None);
}

#[test]
fn parts_of_a_data_set_written_over_by_the_next() {
    let run = |sizes: [u64; 3], read: bool| {
        let mut r = Run::default();
        for (n, size) in sizes.into_iter().enumerate() {
            for shop in ["a", "b"] {
                let k = format!("sales/shop={shop}/part-0.parquet");
                by(
                    &mut r,
                    "PutObject",
                    &k,
                    "app.py:9 append",
                    &format!("{n}{shop}"),
                )
                .request_bytes = Some(size).into();
                if read {
                    by(
                        &mut r,
                        "GetObject",
                        &k,
                        "app.py:7 append",
                        &format!("{n}{shop}"),
                    );
                }
            }
        }
        r
    };
    is(&run([900, 700, 800], false), "obs.partlost", Some("2"));
    // the set so far, written whole each time
    is(&run([700, 800, 900], false), "obs.partlost", None);
    // read before it was written anew
    is(&run([900, 700, 800], true), "obs.partlost", None);
}

#[test]
fn a_file_that_is_never_empty_stored_empty() {
    let run = |name: &str, again: bool| {
        let mut r = Run::default();
        by(&mut r, "PutObject", name, "app.py:9 store", "").request_bytes = Some(0).into();
        if again {
            by(&mut r, "PutObject", name, "app.py:12 store", "x").request_bytes = Some(40).into();
        }
        r
    };
    is(&run("out/a.csv.gz", false), "obs.emptied", Some("1"));
    is(&run("out/a.csv.gz", true), "obs.emptied", None);
    is(&run("out/a.csv", false), "obs.emptied", None);
    is(&run("out/_SUCCESS", false), "obs.emptied", None);
}

#[test]
fn what_came_after_the_look_and_was_swept_unread() {
    let run = |late: bool, relooks: bool| {
        let mut r = Run::default();
        let store = |r: &mut Run, n: usize| {
            by(
                r,
                "PutObject",
                &format!("in/{n}.json"),
                "probe.py:3 send",
                &n.to_string(),
            );
        };
        (0..6).for_each(|n| store(&mut r, n));
        looks(&mut r, "in/", 6, "app.py:5 fold");
        if late {
            (6..9).for_each(|n| store(&mut r, n));
        }
        for n in 0..6 {
            by(
                &mut r,
                "GetObject",
                &format!("in/{n}.json"),
                "app.py:7 fold",
                &n.to_string(),
            );
        }
        if relooks {
            looks(&mut r, "in/", 9, "app.py:9 fold");
        }
        for n in 0..if late { 9 } else { 6 } {
            by(
                &mut r,
                "DeleteObject",
                &format!("in/{n}.json"),
                "app.py:9 fold",
                "",
            );
        }
        r
    };
    is(&run(true, true), "obs.sweptunread", Some("3"));
    is(&run(false, true), "obs.sweptunread", None);
    // by no look of its own: named by who made them
    is(&run(true, false), "obs.sweptunread", None);
}

#[test]
fn a_file_begun_anew_read_from_where_the_old_one_ended() {
    let run = |size: u64, starts_again: bool| {
        let mut r = Run::default();
        let k = "logs/router.log";
        by(&mut r, "PutObject", k, "router.py:3 run", "a").request_bytes = Some(5000).into();
        let g = by(&mut r, "GetObject", k, "app.py:7 poll", "a");
        says(g, "range", "bytes=0-");
        by(&mut r, "PutObject", k, "router.py:3 run", "b").request_bytes = Some(size).into();
        let g = by(&mut r, "GetObject", k, "app.py:7 poll", "");
        says(g, "range", "bytes=5000-");
        g.status = Some(416);
        if starts_again {
            let g = by(&mut r, "GetObject", k, "app.py:9 poll", "b");
            says(g, "range", "bytes=0-");
        }
        r
    };
    is(&run(1200, false), "obs.offsetlost", Some("1"));
    // nothing new yet
    is(&run(5000, false), "obs.offsetlost", None);
    is(&run(1200, true), "obs.offsetlost", None);
}

#[test]
fn an_upload_aborted_while_it_was_sent() {
    let run = |listed: bool, refused: bool| {
        let mut r = Run::default();
        let k = "rushes/a.mxf";
        fn of(r: &mut Record) {
            r.lists_mut().query.push(("uploadId".into(), "U1".into()));
        }
        of(by(&mut r, "UploadPart", k, "app.py:5 send", ""));
        if listed {
            by(&mut r, "ListMultipartUploads", "", "app.py:9 clear", "");
        }
        of(by(&mut r, "AbortMultipartUpload", k, "app.py:10 clear", ""));
        let p = by(&mut r, "UploadPart", k, "app.py:5 send", "");
        of(p);
        if refused {
            p.status = Some(404);
        }
        r
    };
    is(&run(true, true), "obs.abortedinuse", Some("1"));
    is(&run(false, true), "obs.abortedinuse", None);
    is(&run(true, false), "obs.abortedinuse", None);
}

#[test]
fn a_class_a_move_did_not_take_along() {
    let run = |says_it: bool, moved: bool| {
        let mut r = Run::default();
        for n in 0..3 {
            let k = format!("closed/{n}.pdf");
            let w = by(&mut r, "PutObject", &k, "app.py:3 store", &k);
            says(w, "x-amz-storage-class", "GLACIER_IR");
        }
        for n in 0..3 {
            let k = format!("closed/{n}.pdf");
            let w = by(
                &mut r,
                "CopyObject",
                &format!("by-year/{n}.pdf"),
                "app.py:9 refile",
                &k,
            );
            says(w, "x-amz-copy-source", &format!("b/{k}"));
            if says_it {
                says(w, "x-amz-storage-class", "GLACIER_IR");
            }
            if moved {
                by(&mut r, "DeleteObject", &k, "app.py:12 refile", "");
            }
        }
        r
    };
    let o = both(&run(false, true), "obs.classlost").unwrap();
    assert_eq!(
        (arg(&o, "n"), arg(&o, "what")),
        ("3".into(), "GLACIER_IR".into())
    );
    is(&run(true, true), "obs.classlost", None);
    // a copy to work with
    is(&run(false, false), "obs.classlost", None);
}

#[test]
fn metadata_a_copy_was_sent_and_let_go() {
    let run = |replace: bool, meta: bool| {
        let mut r = Run::default();
        let w = by(
            &mut r,
            "CopyObject",
            "released/1.pdf",
            "app.py:9 release",
            "a",
        );
        says(w, "x-amz-copy-source", "b/review/1.pdf");
        if meta {
            says(w, "x-amz-meta-status", "released");
        }
        if replace {
            says(w, "x-amz-metadata-directive", "REPLACE");
        }
        r
    };
    is(&run(false, true), "obs.metaignored", Some("1"));
    is(&run(true, true), "obs.metaignored", None);
    is(&run(false, false), "obs.metaignored", None);
}

#[test]
fn a_write_asked_for_once_it_was_answered() {
    let run = |asks: bool| {
        let mut r = Run::default();
        for n in 0..20 {
            let k = format!("tickets/{n}.html");
            by(&mut r, "PutObject", &k, "app.py:9 make", &k);
            if asks {
                by(&mut r, "HeadObject", &k, "app.py:10 make", &k);
            }
        }
        r
    };
    let o = both(&run(true), "obs.storedasked").unwrap();
    assert_eq!((o.level, arg(&o, "n")), ("info", "20".into()));
    is(&run(false), "obs.storedasked", None);
    // written through a helper of its own
    let mut r = Run::default();
    for n in 0..20 {
        let k = format!("tickets/{n}.html");
        let w = by(&mut r, "PutObject", &k, "app.py:3 put", &k);
        says(
            w,
            "x-sonde-path",
            "app.py:3 put < app.py:9 make < app.py:20 <module>",
        );
        let h = by(&mut r, "HeadObject", &k, "app.py:10 make", &k);
        says(h, "x-sonde-path", "app.py:10 make < app.py:20 <module>");
    }
    assert!(both(&r, "obs.storedasked").is_some());
}

#[test]
fn a_mirror_that_takes_away_what_the_other_brought() {
    let run = |looks_first: bool, source_goes: bool| {
        let mut r = Run::default();
        for n in 0..3 {
            let k = format!("press/{n}.html");
            by(&mut r, "PutObject", &k, "app.py:3 write", &k);
            let w = by(
                &mut r,
                "CopyObject",
                &format!("www/{n}.html"),
                "app.py:9 sync",
                &k,
            );
            says(w, "x-amz-copy-source", &format!("b/{k}"));
        }
        if looks_first {
            looks(&mut r, "www/", 3, "app.py:7 sync");
        }
        for n in 0..3 {
            by(
                &mut r,
                "DeleteObject",
                &format!("www/{n}.html"),
                "app.py:12 sync",
                "",
            );
            if source_goes {
                by(
                    &mut r,
                    "DeleteObject",
                    &format!("press/{n}.html"),
                    "app.py:13 sync",
                    "",
                );
            }
        }
        r
    };
    is(&run(true, false), "obs.mirrored", Some("3"));
    // copies the program names itself: its own to take back
    is(&run(false, false), "obs.mirrored", None);
    is(&run(true, true), "obs.mirrored", None);
}

#[test]
fn a_count_that_ended_at_a_gap() {
    let run = |gap: u32, goes_on: bool| {
        let mut r = Run::default();
        for n in (1..=9).filter(|n| *n != gap) {
            let k = format!("till/{n:05}.json");
            by(&mut r, "PutObject", &k, "till.py:3 sell", &k);
        }
        for n in 1..=if goes_on { 10 } else { gap } {
            let k = format!("till/{n:05}.json");
            let g = by(&mut r, "GetObject", &k, "app.py:7 cash_up", &k);
            if n == gap || n == 10 {
                g.status = Some(404);
            }
        }
        r
    };
    is(&run(5, false), "obs.stoppedatgap", Some("4"));
    // the end is the end
    is(&run(10, false), "obs.stoppedatgap", None);
    is(&run(5, true), "obs.stoppedatgap", None);
}

#[test]
fn names_asked_for_in_another_folder() {
    let run = |finds_it_after: bool| {
        let mut r = Run::default();
        for n in 0..8 {
            by(
                &mut r,
                "PutObject",
                &format!("cards/{}/c{n}.json", n % 3),
                "desk.py:3 put",
                &n.to_string(),
            );
        }
        for n in 0..8 {
            let g = by(
                &mut r,
                "GetObject",
                &format!("cards/{}/c{n}.json", n % 3 + 1),
                "app.py:7 card",
                "",
            );
            g.status = Some(404);
            if finds_it_after {
                by(
                    &mut r,
                    "GetObject",
                    &format!("cards/{}/c{n}.json", n % 3),
                    "app.py:9 card",
                    &n.to_string(),
                );
            }
        }
        r
    };
    is(&run(false), "obs.elsewhere", Some("8"));
    is(&run(true), "obs.elsewhere", None);
}

#[test]
fn an_empty_file_that_is_looked_into_is_known_of() {
    let mut r = Run::default();
    by(&mut r, "PutObject", "in/a.png", "app.py:3 hand_in", "").request_bytes = Some(0).into();
    let g = by(&mut r, "GetObject", "in/a.png", "app.py:9 check", "");
    says(g, "range", "bytes=0-7");
    g.status = Some(416);
    is(&r, "obs.emptied", None);
}

#[test]
fn what_its_own_writer_takes_away_is_no_newer_one_lost() {
    let run = |by_reader: bool| {
        let mut r = Run::default();
        let send = |r: &mut Run, op: &str, k: &str, way: &str, tag: &str| {
            let x = by(r, op, k, way.split(" < ").next().unwrap(), tag);
            says(x, "x-sonde-path", way);
            says(x, "x-sonde-pid", "7");
        };
        let (host, guest) = (
            "app.py:5 beat < app.py:9 host",
            "app.py:20 look < app.py:30 guest",
        );
        for n in 0..6 {
            let k = format!("tables/{n}.json");
            send(&mut r, "PutObject", &k, host, "a");
            send(&mut r, "GetObject", &k, guest, "a");
            if n < 3 {
                send(&mut r, "PutObject", &k, host, "b");
            }
            send(
                &mut r,
                "DeleteObject",
                &k,
                if by_reader { guest } else { host },
                "",
            );
        }
        r
    };
    is(&run(true), "obs.deletednewer", Some("3"));
    is(&run(false), "obs.deletednewer", None);
}
