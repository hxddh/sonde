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
        publishing: sonde_analysis::publish::publishing(&r.records, start),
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
    r.lists_mut()
        .request_headers
        .push(Header::new(name, value.to_string()));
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
