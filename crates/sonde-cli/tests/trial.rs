//! `sonde run --trial` end to end: the real binary, a small S3 in this
//! process, and small programs that retry or do not. Each program is this
//! test binary run again (`the_program`, told what to be by `SONDE_E2E`), so
//! nothing outside the workspace is needed.

#[path = "../../proxy/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use common::MiniS3;
use s3raw::{Body, ClientConfig, Credentials, RetryPolicy, S3Client, S3Request, StaticProvider};

/// A sonde.toml whose `[check]` holds `lines`, for `--config` (36.0: the
/// budget is sonde.toml's alone, no flag).
fn budget(lines: &str) -> String {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("budgets-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = dir.join(format!("{n}.toml"));
    std::fs::write(&p, format!("[check]\n{lines}\n")).unwrap();
    p.to_string_lossy().into_owned()
}

/// The program under trial. What it does is `SONDE_E2E`'s; without it this
/// is a test that passes.
#[test]
fn the_program() {
    let Ok(what) = std::env::var("SONDE_E2E") else {
        return;
    };
    let code = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(program(&what));
    std::process::exit(code);
}

fn put(key: &str, body: &str) -> S3Request {
    S3Request::new("PutObject", http::Method::PUT)
        .bucket("data")
        .key(key)
        .body(Body::from(body.to_string()))
}

fn get(key: &str) -> S3Request {
    S3Request::new("GetObject", http::Method::GET)
        .bucket("data")
        .key(key)
}

fn batch(keys: &[&str]) -> S3Request {
    let objects: String = keys
        .iter()
        .map(|k| format!("<Object><Key>{k}</Key></Object>"))
        .collect();
    S3Request::new("DeleteObjects", http::Method::POST)
        .bucket("data")
        .query("delete", "")
        .body(Body::from(format!("<Delete>{objects}</Delete>")))
}

/// A number by chance (an output's name).
fn rand_u128() -> u128 {
    use std::hash::{BuildHasher, Hasher};
    let one = || {
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish() as u128
    };
    one() << 64 | one()
}

async fn program(what: &str) -> i32 {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    // the key it is given: an argument `E2E_KEY=<key>` after its own (which
    // the test harness takes for a filter that matches nothing), so that
    // `{trial}` in it is the command's, on every system
    let given = || {
        std::env::args()
            .find_map(|a| a.strip_prefix("E2E_KEY=").map(str::to_string))
            .unwrap_or_default()
    };
    let mut cfg = ClientConfig::new("app", &env("AWS_ENDPOINT_URL"), &env("AWS_REGION")).unwrap();
    // a request held past two seconds is given up on and sent again; a
    // patient program waits as an SDK's minute does
    if !what.starts_with("patient") {
        cfg.timeout = std::time::Duration::from_secs(2);
    }
    // it says it is an SDK that signs a skewed request again (as the AWS
    // SDK for Java does), so that `skew` is offered to it
    if what == "retrying" {
        cfg.user_agent = "aws-sdk-java/2.25.1 sonde-e2e".into();
    }
    let retries = !what.starts_with("never");
    cfg.retry = if retries {
        RetryPolicy {
            max_attempts: 4,
            base_delay_ms: 20,
            max_delay_ms: 200,
        }
    } else {
        RetryPolicy::none()
    };
    let app = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new(
            env("AWS_ACCESS_KEY_ID"),
            env("AWS_SECRET_ACCESS_KEY"),
            None,
        )))),
        reqlog::RequestLog::default(),
    )
    .unwrap();
    // a program that checks what it is told, and one that does not
    let ok = |r: Result<s3raw::S3Response, s3raw::S3Error>| r.is_ok_and(|r| r.status < 300);
    // the trials of the data: four items to its outputs and their total
    if let Some(how) = what.strip_prefix("data-") {
        let at = given();
        let text = async |k: &str| match app.send(get(&format!("{at}/{k}"))).await {
            Ok(r) => String::from_utf8_lossy(&r.body).into_owned(),
            Err(_) => String::new(),
        };
        let write = async |k: String, v: String| ok(app.send(put(&format!("{at}/{k}"), &v)).await);
        let mut done = text("state").await;
        let mut fine = true;
        for i in 1..=4 {
            let me = i.to_string();
            match how {
                // each output under its item's name, the total from the input
                "safe" => fine &= write(format!("out/{i}"), me).await,
                "slow" => {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    fine &= write(format!("out/{i}"), me).await;
                }
                // begins an upload it never sends a part of, and fails where
                // it is run once more
                "fails" => {
                    fine &= write(format!("out/{i}"), me).await;
                    let begin = s3raw::S3Request::new("CreateMultipartUpload", http::Method::POST)
                        .bucket("data")
                        .key(&format!("{at}/big"))
                        .query("uploads", "");
                    fine &= ok(app.send(begin).await);
                    if i == 4 && at.contains("clean-") {
                        return 4;
                    }
                }
                // adds to its log, too large then to be a small text
                "grows" => {
                    if i == 1 {
                        let id = format!("{:032x}", rand_u128());
                        let line = format!("{}{id} {}\n", text("log").await, "x".repeat(200 << 10));
                        fine &= write("log".into(), line).await;
                    }
                }
                // named by chance, added to what is there, then said done
                "counts" => {
                    if done.contains(&me) {
                        continue;
                    }
                    let id = format!("{:032x}", rand_u128());
                    fine &= write(format!("out/{id}"), me.clone()).await;
                    let was: u32 = text("total").await.parse().unwrap_or(0);
                    fine &= write("total".into(), (was + i).to_string()).await;
                    done.push_str(&me);
                    fine &= write("state".into(), done.clone()).await;
                }
                // said done before it is
                "marks" => {
                    if !text(&format!("mark/{i}")).await.is_empty() {
                        continue;
                    }
                    fine &= write(format!("mark/{i}"), "done".into()).await;
                    fine &= write(format!("out/{i}"), me).await;
                }
                // finds its own output, and stops
                "stops" => {
                    if i == 1 && !text("out/1").await.is_empty() {
                        for j in 1..=4 {
                            write(format!("out/{j}"), j.to_string()).await;
                        }
                        return 3;
                    }
                    fine &= write(format!("out/{i}"), me).await;
                }
                _ => return 99,
            }
        }
        if how == "safe" {
            // (each run's own time: nothing two runs agree on)
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            fine &= write("took".into(), format!("{:x}g", now)).await;
            fine &= write("total".into(), "10".into()).await;
        }
        return if fine { 0 } else { 1 };
    }
    match what {
        // writes, reads and writes: every request retried
        "retrying" => {
            let all = ok(app.send_raw(put("a", "1")).await)
                && ok(app.send_raw(get("a")).await)
                && ok(app.send_raw(put("b", "2")).await);
            if all { 0 } else { 1 }
        }
        // writes its state, polls, writes its state again: never a retry,
        // never a look at an answer
        "never-twice" => {
            let _ = app.send_raw(put("state", "started")).await;
            let _ = app.send_raw(get("job")).await;
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            let _ = app.send_raw(put("state", "done")).await;
            0
        }
        // two batches of deletes
        "batches" | "never-batches" => {
            let first = ok(app.send_raw(batch(&["a", "b"])).await);
            let second = ok(app.send_raw(batch(&["c", "d"])).await);
            if retries && !(first && second) { 1 } else { 0 }
        }
        // an upload in parts as boto3's transfer manager makes one: its
        // completion retried, and on a failure it gives up, it aborts its own
        // upload (`E2E_BUCKET`, else `data`)
        "transfer" => {
            let bucket = std::env::var("E2E_BUCKET").unwrap_or_else(|_| "data".into());
            let req = |op: &str, method: http::Method| {
                S3Request::new(op, method).bucket(&bucket).key("big")
            };
            let Ok(created) = app
                .send_raw(req("CreateMultipartUpload", http::Method::POST).query("uploads", ""))
                .await
            else {
                return 1;
            };
            let text = created.text();
            let Some(id) = text
                .split("<UploadId>")
                .nth(1)
                .and_then(|t| t.split("</UploadId>").next())
                .map(str::to_string)
            else {
                return 1;
            };
            let part = app
                .send_raw(
                    req("UploadPart", http::Method::PUT)
                        .query("partNumber", "1")
                        .query("uploadId", &id)
                        .body(Body::from("part one")),
                )
                .await;
            let Some(etag) = part.ok().and_then(|r| r.header("etag").map(str::to_string)) else {
                return 1;
            };
            let done = app
                .send_raw(
                    req("CompleteMultipartUpload", http::Method::POST)
                        .query("uploadId", &id)
                        .body(Body::from(format!(
                            "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{etag}</ETag></Part></CompleteMultipartUpload>"
                        ))),
                )
                .await;
            if ok(done) {
                return 0;
            }
            let abort = req("AbortMultipartUpload", http::Method::DELETE).query("uploadId", &id);
            let _ = app.send_raw(abort).await;
            1
        }
        // an upload in parts, every answer checked; `multipart-tolerant`
        // takes a completion's NoSuchUpload as a question, and looks
        "multipart" | "multipart-tolerant" => {
            let created = app
                .send_raw(
                    S3Request::new("CreateMultipartUpload", http::Method::POST)
                        .bucket("data")
                        .key("big")
                        .query("uploads", ""),
                )
                .await;
            let Ok(created) = created else { return 1 };
            let text = created.text();
            let Some(id) = text
                .split("<UploadId>")
                .nth(1)
                .and_then(|t| t.split("</UploadId>").next())
            else {
                return 1;
            };
            let part = app
                .send_raw(
                    S3Request::new("UploadPart", http::Method::PUT)
                        .bucket("data")
                        .key("big")
                        .query("partNumber", "1")
                        .query("uploadId", id)
                        .body(Body::from("part one")),
                )
                .await;
            let Some(etag) = part.ok().and_then(|r| r.header("etag").map(str::to_string)) else {
                return 1;
            };
            let done = app
                .send_raw(
                    S3Request::new("CompleteMultipartUpload", http::Method::POST)
                        .bucket("data")
                        .key("big")
                        .query("uploadId", id)
                        .body(Body::from(format!(
                            "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{etag}</ETag></Part></CompleteMultipartUpload>"
                        ))),
                )
                .await;
            match done {
                Ok(r) if r.status < 300 => 0,
                // its retry found the upload gone: completed, or never was
                Ok(r) if what == "multipart-tolerant" && r.text().contains("NoSuchUpload") => {
                    let head = S3Request::new("HeadObject", http::Method::HEAD)
                        .bucket("data")
                        .key("big");
                    if ok(app.send_raw(head).await) { 0 } else { 1 }
                }
                _ => 1,
            }
        }
        // writes the key it is given; `never-key` says all is well whatever
        "key" | "never-key" => {
            if ok(app.send_raw(put(&given(), "x")).await) || !retries {
                0
            } else {
                1
            }
        }
        // marks its output done, if no one has: a 412 is "it is there"
        "marker" => {
            let marker = put(&format!("{}/_SUCCESS", given()), "").header("if-none-match", "*");
            match app.send_raw(marker).await.map(|r| r.status) {
                Ok(200 | 412) => 0,
                _ => 1,
            }
        }
        // writes two parts, lists them and reads each it is shown;
        // `lists-again` lists until it is shown what it wrote
        "lists" | "lists-again" => {
            for k in ["out/1", "out/2"] {
                if !ok(app.send_raw(put(k, "rows")).await) {
                    return 1;
                }
            }
            let mut listed: Vec<String> = Vec::new();
            for _ in 0..3 {
                let list = S3Request::new("ListObjectsV2", http::Method::GET)
                    .bucket("data")
                    .query("list-type", "2")
                    .query("prefix", "out/");
                let Ok(r) = app.send_raw(list).await else {
                    return 1;
                };
                listed = r
                    .text()
                    .split("<Key>")
                    .skip(1)
                    .filter_map(|k| k.split("</Key>").next())
                    .map(str::to_string)
                    .collect();
                if what == "lists" || listed.len() >= 2 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            for k in &listed {
                if !ok(app.send_raw(get(k)).await) {
                    return 1;
                }
            }
            0
        }
        // writes three objects, then lists twice and reads what is new to
        // it: `goes-on` lists from the last key it saw, `remembers` lists
        // all of it and leaves out what it has read
        // or, `strict`, will not go on with fewer than it wrote
        "goes-on" | "remembers" | "strict" => {
            for k in ["in/1", "in/2", "in/3"] {
                if !ok(app.send_raw(put(k, "rows")).await) {
                    return 1;
                }
            }
            let mut read: Vec<String> = Vec::new();
            for _ in 0..2 {
                let mut list = S3Request::new("ListObjectsV2", http::Method::GET)
                    .bucket("data")
                    .query("list-type", "2")
                    .query("prefix", "in/");
                if let (true, Some(last)) = (what == "goes-on", read.iter().max()) {
                    list = list.query("start-after", last);
                }
                let Ok(r) = app.send_raw(list).await else {
                    return 1;
                };
                let listed: Vec<String> = r
                    .text()
                    .split("<Key>")
                    .skip(1)
                    .filter_map(|k| k.split("</Key>").next())
                    .map(str::to_string)
                    .collect();
                if what == "strict" && listed.len() < 3 {
                    return 3;
                }
                for k in listed {
                    if !read.contains(&k) {
                        if !ok(app.send_raw(get(&k)).await) {
                            return 1;
                        }
                        read.push(k);
                    }
                }
            }
            0
        }
        // adds to a file what it read of it: with no condition, or
        // (`edits-held`) to the version it read, again when refused; or
        // (`edits-stops`) refused, it ends with an error
        "edits" | "edits-held" | "edits-stops" => {
            if !ok(app.send_raw(put("sum", "1")).await) {
                return 1;
            }
            for _ in 0..3 {
                let Ok(r) = app.send_raw(get("sum")).await else {
                    return 1;
                };
                let mut write = put("sum", &format!("{}1", r.text()));
                if what != "edits" {
                    write = write.header("if-match", r.header("etag").unwrap_or(""));
                }
                match app.send_raw(write).await {
                    Ok(r) if r.status == 412 && what == "edits-held" => continue,
                    Ok(r) if r.status < 300 => return 0,
                    _ => return 1,
                }
            }
            1
        }
        // writes what is not there yet (`E2E_BUCKET`)
        "once" => {
            let bucket = env("E2E_BUCKET");
            for k in ["once/1", "once/2"] {
                let head = S3Request::new("HeadObject", http::Method::HEAD)
                    .bucket(&bucket)
                    .key(k);
                if ok(app.send(head).await) {
                    continue;
                }
                let it = S3Request::new("PutObject", http::Method::PUT)
                    .bucket(&bucket)
                    .key(k)
                    .body(Body::from("rows".to_string()));
                if !ok(app.send(it).await) {
                    return 1;
                }
            }
            0
        }
        // writes what it reads on its input
        "stdin" => {
            use std::io::Read;
            let mut said = String::new();
            std::io::stdin().read_to_string(&mut said).unwrap();
            if said.is_empty() {
                return 9;
            }
            if ok(app.send_raw(put("said", &said)).await) {
                0
            } else {
                1
            }
        }
        // writes how much it read on its input
        "stdin-size" => {
            use std::io::Read;
            let mut said = Vec::new();
            std::io::stdin().read_to_end(&mut said).unwrap();
            if ok(app.send_raw(put("size", &said.len().to_string())).await) {
                0
            } else {
                1
            }
        }
        // reads the demo store's README, asking first whether it is there
        "demo" => {
            let on = |op: &str, method: http::Method| {
                S3Request::new(op, method).bucket("demo").key("README.md")
            };
            let head = ok(app.send_raw(on("HeadObject", http::Method::HEAD)).await);
            if head && ok(app.send_raw(on("GetObject", http::Method::GET)).await) {
                0
            } else {
                1
            }
        }
        // one write, then fails
        "fails" => {
            let _ = app.send_raw(put("a", "1")).await;
            3
        }
        // writes its state twice, a moment apart, under the place it is
        // given (E2E_KEY) or the one its environment names (SONDE_TRIAL);
        // `never-placed` never retries and never looks at an answer
        "placed" | "never-placed" => {
            let place = match given() {
                k if k.is_empty() => format!("etl-{}", env("SONDE_TRIAL")),
                k => k,
            };
            let key = format!("{place}/state");
            let first = ok(app.send_raw(put(&key, "started")).await);
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let second = ok(app.send_raw(put(&key, "done")).await);
            if retries && !(first && second) { 1 } else { 0 }
        }
        // writes its state under its place; when that fails, it never tries
        // again and clears its place's lock, which it did not make
        "never-cleans" => {
            let place = match given() {
                k if k.is_empty() => format!("etl-{}", env("SONDE_TRIAL")),
                k => k,
            };
            if !ok(app.send_raw(put(&format!("{place}/state"), "done")).await) {
                let lock = S3Request::new("DeleteObject", http::Method::DELETE)
                    .bucket("data")
                    .key(&format!("{place}/lock"));
                let _ = app.send_raw(lock).await;
            }
            0
        }
        // a write, and a batch of deletes it does not hold the store to
        "tolerant-batches" => {
            if !ok(app.send_raw(put("a", "1")).await) {
                return 1;
            }
            let _ = app.send_raw(batch(&["a"])).await;
            0
        }
        // polls a key for half a second, every 100 ms, the SDK retrying
        "polls-for" => {
            if !ok(app.send_raw(put("job", "queued")).await) {
                return 1;
            }
            let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
            while std::time::Instant::now() < until {
                if !ok(app.send_raw(get("job")).await) {
                    return 1;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            0
        }
        // polls a key until it has had three answers, never a retry
        "never-polls" => {
            let mut answers = 0;
            for _ in 0..20 {
                if ok(app.send_raw(get("job")).await) {
                    answers += 1;
                    if answers == 3 {
                        return 0;
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            }
            1
        }
        // downloads `big` and holds it to its length; `never-downloads`
        // takes whatever came; `patient-downloads` waits as long as it takes
        "downloads" | "never-downloads" | "patient-downloads" => {
            match app.send_raw(get("big")).await {
                Ok(r) if r.status == 200 && r.body.len() == BIG => 0,
                _ if retries => 1,
                _ => 0,
            }
        }
        // a commit to a log by conditional create (E2E_KEY names the log's
        // folder). `commits` reads the log again on a 412 and writes the
        // number after the newest commit it finds there, as a Delta writer
        // does; `never-commits` takes the 412 for an answer; `overwrites`
        // writes the same key without its condition; `fenced` stops there,
        // as a SlateDB writer does
        "commits" | "never-commits" | "never-overwrites" | "never-fenced" => {
            let dir = given();
            let name = |n: u32| {
                if dir.ends_with("wal") {
                    format!("{dir}/{n:020}.sst")
                } else {
                    format!("{dir}/{n:020}.json")
                }
            };
            let create = |n: u32| put(&name(n), "commit").header("if-none-match", "*");
            if !ok(app
                .send_raw(put(&format!("{dir}-data/part-1"), "rows"))
                .await)
            {
                return 1;
            }
            let mut n = 1;
            for _ in 1..5 {
                match app.send_raw(create(n)).await.map(|r| r.status) {
                    Ok(200) => return 0,
                    Ok(412) => match what {
                        "commits" => {
                            // what won: each commit from the one it lost on
                            while ok(app.send_raw(get(&name(n))).await) {
                                n += 1;
                            }
                        }
                        "never-overwrites" => {
                            let _ = app.send_raw(put(&name(n), "commit")).await;
                            return 0;
                        }
                        "never-fenced" => return 3,
                        _ => return 0,
                    },
                    _ => return 1,
                }
            }
            1
        }
        // three outputs, each of its own input: a write that failed is said
        // on the console and passed over, or stops the program
        "passes-over" | "says-it" | "stops-at-it" => {
            for n in 1..=3 {
                let key = format!("{}/out/{n}", given());
                if !ok(app.send_raw(put(&key, "rows")).await) {
                    if what != "passes-over" {
                        eprintln!("could not write {key}");
                    }
                    if what == "stops-at-it" {
                        return 1;
                    }
                }
            }
            0
        }
        // starts a process of its own and waits for it, under a trial
        "spawns-under-trial" => {
            let _ = app.send_raw(put("a", "1")).await;
            if env("SONDE_TRIAL") != "clean" {
                let mut child = std::process::Command::new("sleep")
                    .arg("300")
                    .spawn()
                    .unwrap();
                std::fs::write(env("E2E_PIDFILE"), child.id().to_string()).unwrap();
                let _ = child.wait();
            }
            0
        }
        // a trial's run that does not end
        "hangs-under-trial" => {
            let _ = app.send_raw(put("a", "1")).await;
            if env("SONDE_TRIAL") != "clean" {
                tokio::time::sleep(std::time::Duration::from_secs(120)).await;
            }
            0
        }
        other => panic!("no program {other}"),
    }
}

/// The size of the object `big` a bench's store holds.
const BIG: usize = 1000;

/// One place for a test: its store, sonde's directories, a folder to run in.
struct Bench {
    store: MiniS3,
    dir: tempfile::TempDir,
}

struct Out {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Bench {
    async fn new() -> Bench {
        let store = MiniS3::start(true).await;
        store.state.lock().buckets.entry("data".into()).or_default();
        Bench {
            store,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// A bench whose store holds `big`, an object large enough to cut.
    async fn with_big() -> Bench {
        let b = Bench::new().await;
        b.store
            .state
            .lock()
            .buckets
            .entry("data".into())
            .or_default()
            .insert("big".into(), (vec![b'x'; BIG], "\"big\"".into()));
        b
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn sonde(&self, program: Option<&str>) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"));
        c.current_dir(self.dir.path())
            .env("SONDE_CONFIG_DIR", self.path("config"))
            .env("SONDE_DATA_DIR", self.path("data"))
            .env("AWS_EC2_METADATA_DISABLED", "true")
            .env("AWS_ACCESS_KEY_ID", "k")
            .env("AWS_SECRET_ACCESS_KEY", "s")
            .env_remove("SONDE_E2E")
            .args(["--url", &self.store.url, "--path-style"])
            .stdin(Stdio::null());
        if let Some(p) = program {
            c.env("SONDE_E2E", p);
        }
        c
    }

    /// `sonde <args>`, the program (if any) after `--`.
    async fn run(&self, program: Option<&str>, args: &[&str]) -> Out {
        let mut c = self.sonde(program);
        c.args(args);
        // a run path recorded again, as these tests do, is written over
        if args.first() == Some(&"run") && args.contains(&"-o") && !args.contains(&"--force") {
            c.arg("--force");
        }
        if program.is_some() {
            c.arg("--").args(the_program_command());
        }
        out(c.output().await.unwrap())
    }
}

fn out(o: std::process::Output) -> Out {
    Out {
        code: o.status.code(),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

/// This binary, run as the program.
fn the_program_command() -> Vec<String> {
    vec![
        std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        "the_program".into(),
        "--exact".into(),
        "--nocapture".into(),
    ]
}

fn trials(run: &Path) -> Vec<serde_json::Value> {
    sonde_analysis::trial::load(run)
        .iter()
        .map(|t| serde_json::to_value(t).unwrap())
        .collect()
}

fn trial<'a>(all: &'a [serde_json::Value], scenario: &str) -> &'a serde_json::Value {
    all.iter()
        .find(|t| t["scenario"] == scenario)
        .unwrap_or_else(|| panic!("no trial under {scenario} in {all:#?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_retries_survives_every_scenario() {
    let b = Bench::new().await;
    let run = b.path("run.sonde");
    let o = b
        .run(
            Some("retrying"),
            &["run", "--trial", "-o", run.to_str().unwrap()],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert!(
        o.stderr.contains("The program did not break."),
        "{}",
        o.stderr
    );
    let all = trials(&run);
    assert_eq!(
        all.len(),
        5,
        "slowdown, error, skew, lost-answer, slow-first-byte: {all:#?}"
    );
    for t in &all {
        assert_eq!(t["standing"], "survived", "{t:#}");
        assert_eq!(t["faults"], t["retried"], "{t:#}");
        // each verdict names a run that is there, by a name and not a path
        let name = t["run"].as_str().unwrap();
        assert!(!name.contains('/'), "{name}");
        let file = b.path("trials").join(name);
        assert!(file.is_file(), "{}", file.display());
    }
    // one hint names them all, sonde as every command it prints says it
    // (by its path, none being on PATH here)
    let hint = format!(
        " show {}",
        b.path("trials").join("run.<scenario>.sonde").display()
    );
    assert!(o.stderr.contains("each trial is a run: "), "{}", o.stderr);
    assert!(o.stderr.contains(&hint), "{}", o.stderr);
    // the verdicts, not the clean run's summary again: its head line alone
    assert!(o.stderr.contains("  survived   slowdown"), "{}", o.stderr);
    for not in [
        "your program's own",
        "kind ",
        "since the run before",
        "\nrun: ",
    ] {
        assert!(!o.stderr.contains(not), "{not}: {}", o.stderr);
    }
    assert_eq!(trial(&all, "slowdown")["faults"], 3);
    // a skewed clock: each request signed again and sent
    assert_eq!(trial(&all, "skew")["retried"], 3);
    // a first byte held: its timeout cut it short, and it asked again
    let late = trial(&all, "slow-first-byte");
    assert_eq!(
        (&late["held"], &late["retried"]),
        (&1.into(), &1.into()),
        "{late:#}"
    );
    // two writes whose answer was lost and which were made again
    assert_eq!(trial(&all, "lost-answer")["wroteTwice"], 2);
    assert!(trial(&all, "slowdown")["wallMs"].as_f64().unwrap() > 0.0);
    // a trial's run says first that its faults were sonde's
    let shown = b
        .run(
            None,
            &[
                "show",
                b.path("trials/run.slowdown.sonde").to_str().unwrap(),
                "--all",
                "-f",
                "json",
            ],
        )
        .await;
    let doc: serde_json::Value = serde_json::from_str(&shown.stdout).expect(&shown.stdout);
    // the trial's faults are the trial's notice, no finding (18.0)
    assert!(!shown.stdout.contains("obs.injected"), "{}", shown.stdout);
    assert!(
        !shown.stdout.contains("obs.throttled"),
        "the store asked for nothing: {}",
        shown.stdout
    );
    // and the summary alone is the summary: no list of requests
    assert!(doc.get("requests").is_none() && doc["diagnoses"].is_array());
    assert!(doc["waiting"]["p95Ms"].is_number() && doc["waiting"]["peakInFlight"].is_number());
    assert!(doc["waiting"]["byKind"].is_array() && doc["cost"]["amount"].is_number());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scenario_pressed_harder_fails_more_attempts_in_a_row() {
    // the program makes four attempts at a request: three failures in a
    // row it gets through, four it does not
    let b = Bench::new().await;
    let file = b.path("run.sonde");
    let run = |fault: &'static str| {
        let (b, file) = (&b, file.clone());
        async move {
            b.run(
                Some("retrying"),
                &[
                    "run",
                    "--policy",
                    "allow",
                    format!("--trial={fault}").as_str(),
                    "-o",
                    file.to_str().unwrap(),
                ],
            )
            .await
        }
    };
    let o = run("slowdown:3").await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    // the row says how it was asked for; the run keeps the scenario's name
    assert!(o.stderr.contains("slowdown:3"), "{}", o.stderr);
    let all = trials(&file);
    let t = trial(&all, "slowdown");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(t["times"], 3, "{t:#}");
    assert_eq!(t["attempts"], 4, "{t:#}");
    assert_eq!(t["faults"], 9, "three requests, three attempts each: {t:#}");
    assert_eq!(t["run"], "run.slowdown-3x.sonde");
    assert_eq!(
        t["about"],
        "503 SlowDown on each distinct request's first 3 attempts"
    );
    let o = run("slowdown:4").await;
    let all = trials(&file);
    let t = trial(&all, "slowdown");
    // its first write fails four times: three retries, then it gives up and exits
    assert_eq!(t["standing"], "broke", "{t:#}\n{}", o.stderr);
    assert_eq!(t["faults"], 4, "{t:#}");
    assert_eq!(t["retried"], 3, "{t:#}");
    assert_eq!(t["droppedWrites"], 1, "{t:#}");
    // asked for once, without a count: nothing says "times"
    let o = run("slowdown").await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert!(trial(&trials(&file), "slowdown").get("times").is_none());
    // a count out of range, and a scenario that takes none, are usage errors
    for (fault, says) in [
        ("slowdown:0", "a count from 1 to 5"),
        ("lost-answer:2", "only slowdown and error take a count"),
    ] {
        let o = run(fault).await;
        assert_eq!(o.code, Some(64), "{fault}: {}", o.stderr);
        assert!(o.stderr.contains(says), "{fault}: {}", o.stderr);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_never_retries_and_writes_a_key_twice_did_not_survive() {
    let b = Bench::new().await;
    let run = b.path("run.sonde");
    let o = b
        .run(
            Some("never-twice"),
            &[
                "run",
                "--trial=slowdown",
                "-o",
                run.to_str().unwrap(),
                "--policy",
                "allow",
            ],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    // what broke is a finding: why, and the request it turned on
    assert!(
        o.stderr.contains("! broke under slowdown: gave up on 1 failed read; gave up on 1 failed write, and the program exited 0 (at GetObject data/job)"),
        "{}",
        o.stderr
    );
    let all = trials(&run);
    let t = trial(&all, "slowdown");
    assert_eq!(t["standing"], "broke", "{t:#}");
    // its own second write of the key is not the retry of the first
    // (two requests met the fault: the first write and the poll)
    assert_eq!(
        (&t["faults"], &t["retried"]),
        (&2.into(), &0.into()),
        "{t:#}"
    );
    assert_eq!(
        (&t["droppedWrites"], &t["droppedReads"]),
        (&1.into(), &1.into())
    );
    assert!(t.get("backoffMs").is_none(), "its own sleep is no backoff");
    assert!(!o.stderr.contains("retried, after"), "{}", o.stderr);
    assert!(
        o.stderr.contains("The program broke under 1 of 1."),
        "{}",
        o.stderr
    );

    // `check` fails the run on its trial, with no budget given
    let name = run.to_str().unwrap();
    let c = b.run(None, &["check", name]).await;
    assert_eq!(c.code, Some(1), "{}{}", c.stdout, c.stderr);
    // said once: what it did not survive, in place of its row (34.7.0)
    assert!(
        c.stdout.contains("! broke under slowdown: "),
        "{}",
        c.stdout
    );
    assert!(!c.stdout.contains("broke      slowdown"), "{}", c.stdout);
    assert!(c.stdout.contains("\nbroke under a trial\n"), "{}", c.stdout);
    assert!(
        c.stdout
            .trim_end()
            .lines()
            .last()
            .is_some_and(|l| l.starts_with("next: `sonde show` has what the trial did not survive")),
        "{}",
        c.stdout
    );
    assert!(!c.stdout.contains("over budget"), "{}", c.stdout);
    let j = b.run(None, &["check", name, "-f", "json"]).await;
    assert_eq!(j.code, Some(1));
    let doc: serde_json::Value = serde_json::from_str(&j.stdout).expect(&j.stdout);
    assert_eq!(doc["passed"], false);
    // (the inner one is of the budget's rows, and none of those failed)
    assert_eq!(doc["check"]["passed"], true);
    assert_eq!(doc["trials"][0]["standing"], "broke");
    for format in ["markdown", "github"] {
        let m = b.run(None, &["check", name, "-f", format]).await;
        assert_eq!(m.code, Some(1));
        assert!(m.stdout.contains("broke under a trial"), "{}", m.stdout);
        assert!(!m.stdout.contains("over budget"), "{}", m.stdout);
    }
    // within a budget and broken is said as both, and json's passed is true to it
    let w = b
        .run(
            None,
            &[
                "check",
                name,
                "--config",
                &budget("max-requests = 100"),
                "-f",
                "json",
            ],
        )
        .await;
    let doc: serde_json::Value = serde_json::from_str(&w.stdout).expect(&w.stdout);
    assert_eq!(doc["passed"], false);
    assert_eq!(doc["reason"], "within budget, and broke under a trial");
    assert!(doc["check"]["rows"][0]["ok"].as_bool().unwrap());

    // the program fixed and recorded again to the same file, with no trial:
    // the old verdict is not this run's
    let again = b.run(Some("retrying"), &["run", "-o", name]).await;
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(trials(&run).is_empty());
    assert!(
        !b.path("trials").exists(),
        "its trial runs went with the verdicts"
    );
    let c = b.run(None, &["check", name]).await;
    assert_eq!(c.code, Some(64), "nothing to check now: {}", c.stdout);
    let c = b
        .run(
            None,
            &["check", name, "--config", &budget("max-requests = 100")],
        )
        .await;
    assert_eq!(c.code, Some(0), "{}{}", c.stdout, c.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trial_run_again_leaves_no_run_of_the_one_before() {
    let b = Bench::new().await;
    let run = b.path("run.sonde");
    let name = run.to_str().unwrap();
    let first = b
        .run(
            Some("retrying"),
            &["run", "--policy", "allow", "--trial", "-o", name],
        )
        .await;
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let files = |dir: PathBuf| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        files(b.path("trials")),
        [
            "run.error.sonde",
            "run.lost-answer.sonde",
            "run.skew.sonde",
            "run.slow-first-byte.sonde",
            "run.slowdown.sonde"
        ]
    );
    // again, under one scenario: only that one's run, no -2, no orphan
    let second = b
        .run(
            Some("retrying"),
            &["run", "--policy", "allow", "--trial=error", "-o", name],
        )
        .await;
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    assert_eq!(files(b.path("trials")), ["run.error.sonde"]);
    assert_eq!(trials(&run).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_batches_of_deletes_are_each_failed_and_each_judged() {
    let b = Bench::new().await;
    // a program that retries: both batches reach the store in the trial too
    let run = b.path("retries.sonde");
    let o = b
        .run(
            Some("batches"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=slowdown",
                "-o",
                run.to_str().unwrap(),
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&run);
    let t = trial(&all, "slowdown");
    assert_eq!(
        (&t["faults"], &t["retried"]),
        (&2.into(), &2.into()),
        "{t:#}"
    );
    assert_eq!(t["standing"], "survived");
    let sent = b.store.sent("POST /data");
    // clean run and trial: each batch twice at the store
    for key in ["<Key>a</Key>", "<Key>c</Key>"] {
        assert_eq!(
            sent.iter().filter(|(_, body)| body.contains(key)).count(),
            2,
            "{sent:?}"
        );
    }
    // one that does not: neither batch is the other's retry, and the
    // objects of both were never deleted
    b.store.state.lock().log.clear();
    let run = b.path("never.sonde");
    let o = b
        .run(
            Some("never-batches"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=slowdown",
                "-o",
                run.to_str().unwrap(),
            ],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&run);
    let t = trial(&all, "slowdown");
    assert_eq!(
        (&t["faults"], &t["retried"]),
        (&2.into(), &0.into()),
        "{t:#}"
    );
    assert_eq!(t["droppedWrites"], 2);
    assert_eq!(t["standing"], "broke");
    assert_eq!(
        b.store.sent("POST /data").len(),
        2,
        "the clean run's two: the trial's never reached the store"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_completion_whose_answer_was_lost_says_why_the_program_broke() {
    let b = Bench::new().await;
    let run = b.path("run.sonde");
    let o = b
        .run(
            Some("multipart"),
            &["run", "--trial=lost-answer", "-o", run.to_str().unwrap()],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&run);
    let t = trial(&all, "lost-answer");
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert_eq!(t["leftUploads"], 0, "the store completed it: {t:#}");
    let reasons = sonde_analysis::trial::load(&run)
        .into_iter()
        .find(|t| t.scenario == "lost-answer")
        .unwrap()
        .reasons();
    assert!(
        reasons.iter().any(|r| r
            == "the retried CompleteMultipartUpload was answered 404 NoSuchUpload: the upload had completed"
        ),
        "{reasons:?}"
    );
    // the part was written twice; the completion was not
    assert_eq!(t["wroteTwice"], 1, "{t:#}");
    assert!(
        o.stderr.contains("the upload had completed"),
        "{}",
        o.stderr
    );
    // and the object is whole in the store
    assert!(b.store.keys("data").contains(&"big".to_string()));
    // the trial's run does not call the upload aborted or unfinished
    let shown = b
        .run(
            None,
            &[
                "show",
                b.path("trials/run.lost-answer.sonde").to_str().unwrap(),
            ],
        )
        .await;
    assert!(
        !shown.stdout.contains("(aborted)") && !shown.stdout.contains("(not completed)"),
        "{}",
        shown.stdout
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clean_run_that_fails_is_not_tried_and_a_scenario_that_meets_nothing_is_untested() {
    let b = Bench::new().await;
    let run = b.path("fails.sonde");
    let o = b
        .run(
            Some("fails"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial",
                "-o",
                run.to_str().unwrap(),
            ],
        )
        .await;
    assert_eq!(o.code, Some(3), "{}", o.stderr);
    assert!(
        o.stderr.contains("No trial: the clean run exited 3"),
        "{}",
        o.stderr
    );
    assert!(trials(&run).is_empty() && !b.path("trials").exists());

    let run = b.path("run.sonde");
    let o = b
        .run(
            Some("retrying"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=fail-complete",
                "-o",
                run.to_str().unwrap(),
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "untested is not broken: {}", o.stderr);
    assert!(o.stderr.contains("untested"), "{}", o.stderr);
    assert!(o.stderr.contains("Nothing was tried"), "{}", o.stderr);
    assert!(!o.stderr.contains("did not break"), "{}", o.stderr);
    let c = b.run(None, &["check", run.to_str().unwrap()]).await;
    assert_eq!(c.code, Some(0), "{}", c.stdout);
    assert!(
        c.stdout.contains("untested   fail-complete"),
        "{}",
        c.stdout
    );
    assert!(
        c.stdout.trim_end().ends_with("nothing was tried"),
        "{}",
        c.stdout
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_place_of_a_run_is_named_only_when_a_trial_runs() {
    let b = Bench::new().await;
    let run = |args: &'static [&'static str]| {
        let mut c = b.sonde(Some("key"));
        c.args(args)
            .arg("--")
            .args(the_program_command())
            .arg("E2E_KEY=k-{trial}");
        async move { out(c.output().await.unwrap()) }
    };
    // no trial: the command is run as it was written
    let o = run(&["run", "-o", "plain.sonde"]).await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert_eq!(b.store.keys("data"), ["k-{trial}"]);
    assert!(!o.stderr.contains("warning"), "{}", o.stderr);
    // a trial: each run its own place, and no warning that they share one
    let o = run(&[
        "run",
        "--policy",
        "allow",
        "--trial=slowdown",
        "-o",
        "tried.sonde",
    ])
    .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert_eq!(b.store.keys("data"), ["k-clean", "k-slowdown", "k-{trial}"]);
    assert!(!o.stderr.contains("warning"), "{}", o.stderr);
    // a command that names no place is warned of once
    let o = b
        .run(
            Some("retrying"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=slowdown",
                "-o",
                "w.sonde",
            ],
        )
        .await;
    assert_eq!(
        o.stderr
            .matches("every run of the trial writes to the same place")
            .count(),
        1,
        "{}",
        o.stderr
    );
    let help = b.run(None, &["run", "--help"]).await;
    assert!(
        help.stdout.contains("{trial}") && help.stdout.contains("SONDE_TRIAL"),
        "{}",
        help.stdout
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_fed_by_a_pipe_reads_the_same_in_every_run() {
    use tokio::io::AsyncWriteExt;
    let b = Bench::new().await;
    let mut c = b.sonde(Some("stdin"));
    c.args(["run", "--trial=slowdown,error", "-o", "run.sonde", "--"])
        .args(the_program_command())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"what it was told").await.unwrap();
    drop(stdin);
    let o = out(child.wait_with_output().await.unwrap());
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("run.sonde"));
    assert_eq!(all.len(), 2);
    for t in &all {
        assert_eq!(t["exit"], 0, "it read its input again: {t:#}");
        assert_eq!(t["standing"], "survived", "{t:#}");
    }
    assert_eq!(
        b.store.state.lock().buckets["data"]["said"].0,
        b"what it was told"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_interrupt_ends_the_trial_and_writes_no_verdict() {
    for (signal, code) in [("INT", 130), ("TERM", 143)] {
        let b = Bench::new().await;
        let mut c = b.sonde(Some("hangs-under-trial"));
        c.args(["run", "--trial", "-o", "run.sonde", "--"])
            .args(the_program_command())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = c.spawn().unwrap();
        let pid = child.id().unwrap();
        // the first scenario's run has begun once its file is there
        let trial_run = b.path("trials/run.slowdown.sonde");
        for _ in 0..600 {
            if trial_run.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(trial_run.exists(), "the trial never began");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let sent = std::process::Command::new("kill")
            .args([&format!("-{signal}"), &pid.to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        let o = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait_with_output())
            .await
            .expect("sonde ended the trial")
            .unwrap();
        let o = out(o);
        assert_eq!(o.code, Some(code), "{signal}: {}", o.stderr);
        assert!(
            o.stderr.contains("Interrupted under slowdown"),
            "{}",
            o.stderr
        );
        // one scenario was begun, none after it; nothing of it is kept
        assert!(!o.stderr.contains("  broke"), "{}", o.stderr);
        assert!(!trial_run.exists(), "the half-written run is gone");
        assert!(!b.path("trials").exists());
        // and `check` has no broken trial to fail the run on
        let c = b
            .run(
                None,
                &[
                    "check",
                    "run.sonde",
                    "--config",
                    &budget("max-requests = 10"),
                ],
            )
            .await;
        assert_eq!(c.code, Some(0), "{}{}", c.stdout, c.stderr);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sonde_toml_that_says_what_sonde_does_not_know_is_an_error() {
    let b = Bench::new().await;
    let cases = [
        (
            "[[scenarios]]\nname = \"x\"\nfault = \"500\"\n",
            "[[scenario]]",
        ),
        (
            "[[scenario]]\nname = \"x\"\nfault = \"500\"\non = [\"PutObjekt\"]\n",
            "PutObjekt",
        ),
        (
            "[[scenario]]\nname = \"slowdown\"\nfault = \"500\"\n",
            "one of sonde's own",
        ),
        (
            "[[scenario]]\nname = \"clean\"\nfault = \"500\"\n",
            "the run without faults",
        ),
        (
            "[[scenario]]\nname = \"x\"\nfault = \"503 Slow Down extra\"\n",
            "one word too many",
        ),
        ("[program]\nname = \"\"\n", "an empty name"),
        ("[program]\nname = \"nightly\"\n", "needs `runs`"),
        ("[chek]\nmax-requests = 3\n", "chek"),
        (
            "[check]\nmax-waiting = \"soon\"\nmax-requests = 3\n",
            "soon",
        ),
    ];
    for (toml, says) in cases {
        std::fs::write(b.path("sonde.toml"), toml).unwrap();
        // before anything runs
        let o = b
            .run(
                Some("retrying"),
                &["run", "--policy", "allow", "--trial", "-o", "run.sonde"],
            )
            .await;
        let code = if says == "soon" {
            // (a budget is `check`'s to read)
            assert_eq!(o.code, Some(0), "{}", o.stderr);
            b.run(None, &["check", "run.sonde"]).await
        } else {
            assert!(!b.path("run.sonde").exists() || says == "soon", "{toml}");
            o
        };
        assert_eq!(code.code, Some(64), "{toml}: {}", code.stderr);
        assert!(code.stderr.contains(says), "{toml}: {}", code.stderr);
        assert!(code.stderr.contains("sonde.toml"), "{}", code.stderr);
        let _ = std::fs::remove_file(b.path("run.sonde"));
    }
    // a pattern that matches an operation is taken
    std::fs::write(
        b.path("sonde.toml"),
        "[[scenario]]\nname = \"flaky-puts\"\nfault = \"503 SlowDown\"\non = [\"Put*\"]\n",
    )
    .unwrap();
    let o = b
        .run(
            Some("retrying"),
            &["run", "--policy", "allow", "--trial", "-o", "run.sonde"],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert!(o.stderr.contains("survived   flaky-puts"), "{}", o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_named_program_keeps_its_baseline_when_its_arguments_change() {
    let b = Bench::new().await;
    // the name is for the program this test's binary is
    let runs =
        sonde_analysis::program::program_key(Some(&the_program_command().join(" "))).unwrap();
    std::fs::write(
        b.path("sonde.toml"),
        format!("[program]\nname = \"nightly\"\nruns = \"{runs}\"\n"),
    )
    .unwrap();
    let run = |key: &'static str| {
        let mut c = b.sonde(Some("key"));
        c.args(["run", "--"]).args(the_program_command()).arg(key);
        async move { out(c.output().await.unwrap()) }
    };
    assert_eq!(run("E2E_KEY=first").await.code, Some(0));
    let set = b.run(None, &["check", "--set-baseline"]).await;
    assert_eq!(set.code, Some(0), "{}", set.stderr);
    assert!(
        set.stderr.contains("baseline for `nightly`"),
        "{}",
        set.stderr
    );
    // another argument: the same program, held to that baseline
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(run("E2E_KEY=second").await.code, Some(0));
    let c = b.run(None, &["check", "--baseline", "auto"]).await;
    assert_eq!(c.code, Some(0), "{}{}", c.stdout, c.stderr);
    assert!(
        c.stdout.contains("program `nightly` (its name)"),
        "{}",
        c.stdout
    );
    assert!(!c.stderr.contains("the baseline ran"), "{}", c.stderr);
    let list = b.run(None, &["runs", "-f", "json"]).await;
    let rows: serde_json::Value = serde_json::from_str(&list.stdout).unwrap();
    assert_eq!(rows[0]["program"], "nightly");
    assert_eq!(rows[0]["requests"], 1);
    // --name wins over the file, and a run without either is its command
    let mut c = b.sonde(Some("key"));
    c.args(["run", "--name", "other", "-o", "o.sonde", "--"])
        .args(the_program_command())
        .arg("E2E_KEY=third");
    assert_eq!(out(c.output().await.unwrap()).code, Some(0));
    let c = b
        .run(
            None,
            &["check", "o.sonde", "--config", &budget("max-requests = 5")],
        )
        .await;
    assert!(
        c.stdout.contains("program `other` (its name)"),
        "{}",
        c.stdout
    );
}

/// A program without a name is what its command runs: run with another date
/// it is the same program, its runs one history, and the fix loop says the
/// command changed.
#[tokio::test(flavor = "multi_thread")]
async fn an_unnamed_program_run_with_another_date_is_the_same_program() {
    let b = Bench::new().await;
    let run = |date: &'static str| {
        let mut c = b.sonde(Some("key"));
        c.args(["run", "--"])
            .args(the_program_command())
            .arg("E2E_KEY=out/latest")
            .arg(date);
        async move { out(c.output().await.unwrap()) }
    };
    let first = run("2026-11-13").await;
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let second = run("2026-11-14").await;
    assert_eq!(second.code, Some(0), "refused: {}", second.stderr);
    let list = b.run(None, &["runs", "-f", "json"]).await;
    let rows: serde_json::Value = serde_json::from_str(&list.stdout).unwrap();
    assert_eq!(rows[0]["program"], rows[1]["program"], "{rows:#}");
    assert!(
        rows[0]["program"].as_str().unwrap().starts_with("trial-"),
        "{rows:#}"
    );
    assert!(
        second
            .stderr
            .contains("the command changed (2026-11-13 → 2026-11-14)"),
        "{}",
        second.stderr
    );
}

/// `sonde run <args> -- <the program> E2E_KEY=<key>`.
async fn run_keyed(b: &Bench, program: &str, key: &str, args: &[&str]) -> Out {
    let mut c = b.sonde(Some(program));
    c.args(args);
    if args.contains(&"-o") {
        c.arg("--force");
    }
    c.arg("--")
        .args(the_program_command())
        .arg(format!("E2E_KEY={key}"));
    out(c.output().await.unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_placed_key_that_holds_the_clean_runs_name_or_the_scenarios_is_still_matched() {
    let b = Bench::new().await;
    // `etl-clean/clean/state` and `etl-slowdown/clean/state`: the second
    // `clean` is the program's own folder; `etl-error/error/state` the same
    for (fault, key) in [
        ("slowdown", "etl-{trial}/clean"),
        ("error", "etl-{trial}/error"),
    ] {
        let o = run_keyed(
            &b,
            "never-placed",
            key,
            &[
                "run",
                "--policy",
                "allow",
                format!("--trial={fault}").as_str(),
                "-o",
                "never.sonde",
            ],
        )
        .await;
        assert_eq!(o.code, Some(1), "{key}: {}", o.stderr);
        let t = trial(&trials(&b.path("never.sonde")), fault).clone();
        assert_eq!(t["standing"], "broke", "{key}: {t:#}");
        assert_eq!(
            (&t["retried"], &t["droppedWrites"]),
            (&0.into(), &1.into()),
            "{key}: {t:#}"
        );
        let o = run_keyed(
            &b,
            "placed",
            key,
            &[
                "run",
                "--policy",
                "allow",
                format!("--trial={fault}").as_str(),
                "-o",
                "retries.sonde",
            ],
        )
        .await;
        assert_eq!(o.code, Some(0), "{key}: {}", o.stderr);
        let t = trial(&trials(&b.path("retries.sonde")), fault).clone();
        assert_eq!(t["standing"], "survived", "{key}: {t:#}");
    }
    assert!(
        b.store
            .keys("data")
            .contains(&"etl-slowdown/clean/state".to_string()),
        "{:?}",
        b.store.keys("data")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_400_request_timeout_is_owed_a_retry_and_a_dropped_write_broke() {
    let b = Bench::new().await;
    std::fs::write(
        b.path("sonde.toml"),
        "[[scenario]]\nname = \"timeout\"\nfault = \"400 RequestTimeout\"\non = [\"PutObject\"]\n",
    )
    .unwrap();
    let o = run_keyed(
        &b,
        "never-key",
        "k-{trial}",
        &["run", "--policy", "allow", "--trial", "-o", "never.sonde"],
    )
    .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let t = trial(&trials(&b.path("never.sonde")), "timeout").clone();
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert!(t.get("notRetryable").is_none(), "{t:#}");
    assert_eq!(t["droppedWrites"], 1, "{t:#}");
    // sonde's own client sends it again, as an SDK does
    let o = run_keyed(
        &b,
        "key",
        "k-{trial}",
        &["run", "--policy", "allow", "--trial", "-o", "retries.sonde"],
    )
    .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let t = trial(&trials(&b.path("retries.sonde")), "timeout").clone();
    assert_eq!(t["standing"], "survived", "{t:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_created_if_absent_is_not_offered_a_race_and_survives_one() {
    let b = Bench::new().await;
    // not chosen: a create of a marker loses nothing to a race
    let o = run_keyed(
        &b,
        "marker",
        "out-{trial}",
        &["run", "--trial", "-o", "chosen.sonde"],
    )
    .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert!(
        trials(&b.path("chosen.sonde"))
            .iter()
            .all(|t| t["scenario"] != "lost-race"),
        "{}",
        o.stderr
    );
    // asked for: it took the 412 as "it is there", as it would against a
    // writer that won (none did: the marker is in no store)
    let o = run_keyed(
        &b,
        "marker",
        "out-{trial}",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=lost-race",
            "-o",
            "marker.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let t = trial(&trials(&b.path("marker.sonde")), "lost-race").clone();
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(t["yielded"], 1, "{t:#}");
    assert!(!o.stderr.contains("never made"), "{}", o.stderr);
    assert!(
        !b.store
            .keys("data")
            .contains(&"out-lost-race/_SUCCESS".to_string())
    );
}

/// A trial of a program that writes where each run has no place of its
/// own (no `{trial}` in the command, no SONDE_TRIAL in every key it wrote)
/// runs where it is, and says so (36.0: no longer refused, D-580).
#[tokio::test(flavor = "multi_thread")]
async fn a_trial_that_would_write_where_the_clean_run_wrote_is_warned_of() {
    let b = Bench::new().await;
    let run = |program: &'static str, flags: &'static [&'static str], key: &'static str| {
        let mut c = b.sonde(Some(program));
        c.args(["run", "-o", "run.sonde", "--force"])
            .args(flags)
            .arg("--")
            .args(the_program_command());
        if !key.is_empty() {
            c.arg(format!("E2E_KEY={key}"));
        }
        async move { out(c.output().await.unwrap()) }
    };
    // a fixed key: run where it is, and said
    let o = run("never-placed", &["--trial=slowdown"], "etl-fixed").await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    assert!(
        o.stderr.contains("writes to the same place") && o.stderr.contains("{trial}"),
        "{}",
        o.stderr
    );
    assert_eq!(trials(&b.path("run.sonde")).len(), 1);
    // `{trial}` in the command: a place for each run
    let o = run("placed", &["--trial=slowdown"], "etl-{trial}").await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    // SONDE_TRIAL read by the program: every key it wrote names its run
    let o = run("placed", &["--trial=slowdown"], "").await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert!(!o.stderr.contains("No trial"), "{}", o.stderr);
    assert!(
        b.store
            .keys("data")
            .contains(&"etl-slowdown/state".to_string())
    );
    // the flag is gone (36.0)
    let o = run("placed", &["--same-place"], "etl-fixed").await;
    assert_eq!(o.code, Some(64), "{}", o.stderr);
    // a program that only reads has nothing to write over
    b.store
        .state
        .lock()
        .buckets
        .entry("data".into())
        .or_default()
        .insert("big".into(), (vec![b'x'; BIG], "\"big\"".into()));
    let o = run("downloads", &["--trial=slowdown"], "").await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
}

/// A program whose every key named its clean run (`clean`, by chance or by
/// SONDE_TRIAL) is said to, and never held to it: a run under a fault
/// writes where it writes (36.0 refused every write of such a run, so a
/// program writing under `clean/` broke under every fault, sonde's doing).
#[tokio::test(flavor = "multi_thread")]
async fn a_run_under_a_fault_is_never_held_to_the_keys_that_name_it() {
    let b = Bench::new().await;
    // the key it is given is `etl-clean` in every run: the clean run's
    // name by chance, not the run's own
    let mut c = b.sonde(Some("never-placed"));
    c.args([
        "run",
        "--policy",
        "allow",
        "--trial=slowdown",
        "-o",
        "held.sonde",
        "--",
    ])
    .args(the_program_command())
    .arg("E2E_KEY=etl-clean");
    let before = b.store.sent("PUT").len();
    let o = out(c.output().await.unwrap());
    assert!(
        b.store.sent("PUT").len() > before + 2,
        "the run under a fault's writes reach the store too\n{}",
        o.stderr
    );
    let t = trial(&trials(&b.path("held.sonde")), "slowdown").clone();
    assert_ne!(t["standing"], "refused", "{t:#}\n{}", o.stderr);
    // (it does not retry: a write the fault failed is its own doing, said
    // as such, not a write sonde refused)
    assert!(!o.stderr.contains("refused"), "{}", o.stderr);
    assert!(o.stderr.contains("taken as SONDE_TRIAL's"), "{}", o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_completion_answered_500_though_made_is_looked_for_or_reported_wrongly() {
    let b = Bench::new().await;
    // its retry is answered NoSuchUpload, and it reports a failure: the
    // object is in the store all the same
    let o = b
        .run(
            Some("multipart"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=complete-500",
                "-o",
                "strict.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let t = trial(&trials(&b.path("strict.sonde")), "complete-500").clone();
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert!(
        o.stderr
            .contains("the retried CompleteMultipartUpload was answered 404 NoSuchUpload: the upload had completed"),
        "{}",
        o.stderr
    );
    // one that takes NoSuchUpload as a question and looks: survived
    let o = b
        .run(
            Some("multipart-tolerant"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial",
                "-o",
                "tolerant.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("tolerant.sonde"));
    let t = trial(&all, "complete-500");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(t["leftUploads"], 0, "{t:#}");
    // chosen with fail-complete for a program that uploads in parts
    assert_eq!(trial(&all, "fail-complete")["standing"], "survived");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_first_byte_waited_out_is_degraded() {
    let b = Bench::with_big().await;
    let started = std::time::Instant::now();
    let o = b
        .run(
            Some("patient-downloads"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=slow-first-byte",
                "-o",
                "patient.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let t = trial(&trials(&b.path("patient.sonde")), "slow-first-byte").clone();
    assert_eq!(t["standing"], "degraded", "{t:#}");
    assert_eq!((&t["held"], &t["waited"]), (&1.into(), &1.into()), "{t:#}");
    assert_eq!(
        t["finding"]["advice"]["key"], "trial.advice.timeout",
        "{t:#}"
    );
    assert!(
        o.stderr
            .contains("waited out 1 stall of 10.0 s before the first byte"),
        "{}",
        o.stderr
    );
    // the stall is held once, and no longer than it says
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_that_does_not_show_a_write_yet_is_listed_again_or_broke() {
    let b = Bench::new().await;
    // it reads what it is shown, and goes on without the rest
    let o = b
        .run(
            Some("lists"),
            &["run", "--policy", "allow", "--trial", "-o", "lists.sonde"],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let t = trial(&trials(&b.path("lists.sonde")), "stale-list").clone();
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert_eq!((&t["stale"], &t["missed"]), (&2.into(), &2.into()), "{t:#}");
    assert_eq!(t["finding"]["where"]["kind"], "ListObjectsV2", "{t:#}");
    // the next step is said: the fault tried again once the program changed
    let next = o
        .stderr
        .lines()
        .find_map(|l| l.strip_prefix("next: after a change, `"))
        .and_then(|l| l.split_once('`'))
        .map(|(command, _)| command.to_string())
        .unwrap_or_else(|| panic!("{}", o.stderr));
    assert!(next.contains("--trial=stale-list"), "{next}");
    // and the run's `verify` tries it again too
    let v = b
        .run(
            None,
            &[
                "show",
                b.path("lists.sonde").to_str().unwrap(),
                "-f",
                "json",
            ],
        )
        .await;
    let doc: serde_json::Value = serde_json::from_str(&v.stdout).unwrap();
    let verify = doc["verify"].as_str().unwrap_or_default();
    assert!(
        verify.contains(" --trial=stale-list --") && !verify.contains("--same-place"),
        "{verify}"
    );
    // the same command, as every next step says it: sonde by its path when
    // none is on PATH, `-o` beside the run, its data directory (40.0: a
    // bare `sonde run` with none of them)
    assert_eq!(next, verify);
    assert!(
        next.contains(" -o ") && next.contains("--data-dir"),
        "{next}"
    );
    // its run says which keys were left out
    let shown = b
        .run(
            None,
            &[
                "show",
                b.path("trials/lists.stale-list.sonde").to_str().unwrap(),
                "--requests",
                "-f",
                "json",
            ],
        )
        .await;
    assert!(shown.stdout.contains("x-sonde-hidden"), "{}", shown.stdout);
    // and how many keys it was shown, as every listing's record does
    let doc: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
    let names = |r: &serde_json::Value| -> Vec<String> {
        r["responseHeaders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| h["name"].as_str().map(str::to_ascii_lowercase))
            .collect()
    };
    let hiding: Vec<&serde_json::Value> = doc["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| names(r).iter().any(|n| n == "x-sonde-hidden"))
        .collect();
    assert!(!hiding.is_empty());
    for r in hiding {
        assert!(names(r).iter().any(|n| n == "x-sonde-keys"), "{r:#}");
    }
    // it lists until it is shown what it wrote
    let o = b
        .run(
            Some("lists-again"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=stale-list",
                "-o",
                "again.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let t = trial(&trials(&b.path("again.sonde")), "stale-list").clone();
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(t["relisted"], 2, "{t:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_comes_late_is_passed_by_a_program_that_goes_on_from_the_last_key() {
    let b = Bench::new().await;
    for (what, code, standing) in [
        ("goes-on", 1, "broke"),
        ("remembers", 0, "survived"),
        ("strict", 0, "degraded"),
    ] {
        let file = format!("{what}.sonde");
        let args = ["run", "--policy", "allow", "--trial=late-object", "-o"];
        let o = b.run(Some(what), &[&args[..], &[&file]].concat()).await;
        assert_eq!(o.code, Some(code), "{what}: {}", o.stderr);
        let t = trial(&trials(&b.path(&file)), "late-object").clone();
        assert_eq!(t["standing"], standing, "{t:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn another_writer_between_a_look_and_a_write_and_a_file_that_comes_midway() {
    let b = Bench::new().await;
    for (what, scenario, code, standing) in [
        ("edits", "other-writer", 1, "broke"),
        ("edits-held", "other-writer", 0, "survived"),
        ("edits-stops", "other-writer", 0, "degraded"),
        ("remembers", "new-file", 0, "survived"),
        ("goes-on", "new-file", 1, "broke"),
    ] {
        let file = format!("{what}-{scenario}.sonde");
        let name = format!("--trial={scenario}");
        let args = ["run", "--policy", "allow", &name, "-o", &file];
        let o = b.run(Some(what), &args).await;
        assert_eq!(o.code, Some(code), "{what}: {}", o.stderr);
        let t = trial(&trials(&b.path(&file)), scenario).clone();
        assert_eq!(t["standing"], standing, "{what}: {t:#}");
        if scenario == "other-writer" {
            assert_eq!(t["others"], 1, "{t:#}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_runs_name_in_its_key_a_program_that_never_retries_still_broke() {
    let b = Bench::new().await;
    // the docs' own form: a place for each run, by {trial}
    let o = run_keyed(
        &b,
        "never-placed",
        "etl-{trial}",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=slowdown",
            "-o",
            "placed.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&b.path("placed.sonde"));
    let t = trial(&all, "slowdown");
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert_eq!(
        (&t["faults"], &t["retried"], &t["droppedWrites"]),
        (&1.into(), &0.into(), &1.into()),
        "its second write of the key is not the retry of its first: {t:#}"
    );
    assert!(t.get("backoffMs").is_none(), "its own sleep is no backoff");
    assert!(!o.stderr.contains("survived"), "{}", o.stderr);
    assert_eq!(
        b.store.keys("data"),
        ["etl-clean/state", "etl-slowdown/state"]
    );
    // the same with a fixed key
    let o = run_keyed(
        &b,
        "never-placed",
        "etl-fixed",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=slowdown",
            "-o",
            "fixed.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    assert_eq!(
        trial(&trials(&b.path("fixed.sonde")), "slowdown")["standing"],
        "broke"
    );
    // and one that only reads SONDE_TRIAL from its environment
    let o = b
        .run(
            Some("never-placed"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=error",
                "-o",
                "env.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&b.path("env.sonde"));
    let t = trial(&all, "error");
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert_eq!((&t["retried"], &t["droppedWrites"]), (&0.into(), &1.into()));
    assert!(
        b.store
            .keys("data")
            .contains(&"etl-error/state".to_string())
    );
    // the scenario's word standing by itself in the key (`error/state`) is
    // the key's own: the two runs write the same key, and it is matched
    let o = run_keyed(
        &b,
        "never-placed",
        "error",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=error",
            "-o",
            "word.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    assert_eq!(
        trial(&trials(&b.path("word.sonde")), "error")["standing"],
        "broke"
    );
    // a program that retries survives in a place of its own
    let o = run_keyed(
        &b,
        "placed",
        "ok-{trial}",
        &["run", "--trial", "-o", "ok.sonde"],
    )
    .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    for t in trials(&b.path("ok.sonde")) {
        assert_eq!(t["standing"], "survived", "{t:#}");
        assert_eq!(t["faults"], t["retried"], "{t:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_store_itself_refuses_in_the_clean_run_is_not_held_against_the_program() {
    let b = Bench::new().await;
    // a store without DeleteObjects: 501, clean run and trial
    b.store.state.lock().no_batch_delete = true;
    let o = b
        .run(
            Some("tolerant-batches"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=slowdown",
                "-o",
                "run.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("run.sonde"));
    let t = trial(&all, "slowdown");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(t["droppedWrites"], 0, "{t:#}");
    assert!(!o.stderr.contains("gave up on"), "{}", o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_poll_is_judged_by_its_answers_and_called_a_retry_only_when_it_is_known_to_be() {
    let b = Bench::new().await;
    // a loop that polls for a fixed time, the SDK retrying: backoff uses
    // some of the time, and nothing was given up
    let o = b
        .run(
            Some("polls-for"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=slowdown",
                "-o",
                "timed.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("timed.sonde"));
    let t = trial(&all, "slowdown");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(t["droppedReads"], 0, "{t:#}");
    assert!(!o.stderr.contains("gave up"), "{}", o.stderr);
    // a loop that polls until it has its answers, never retrying: the poll
    // after the failed one is the loop's own, and is not called a retry
    let o = b
        .run(
            Some("never-polls"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=slowdown",
                "-o",
                "counted.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("counted.sonde"));
    let t = trial(&all, "slowdown");
    assert_eq!(
        (&t["faults"], &t["retried"], &t["readAgain"]),
        (&1.into(), &0.into(), &1.into()),
        "{t:#}"
    );
    assert!(t.get("backoffMs").is_none(), "{t:#}");
    assert_eq!(t["standing"], "survived");
    assert!(o.stderr.contains("read again later"), "{}", o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_cut_short_is_read_again_or_taken_for_the_whole() {
    let b = Bench::with_big().await;
    // the SDK retries a body that stopped: the whole of it again
    let o = b
        .run(
            Some("downloads"),
            &["run", "--trial", "-o", "retries.sonde"],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("retries.sonde"));
    // chosen by itself: the clean run downloaded a body large enough
    let t = trial(&all, "cut-body");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(
        (&t["faults"], &t["retried"], &t["cut"], &t["reread"]),
        (&1.into(), &1.into(), &1.into(), &1.into()),
        "{t:#}"
    );
    assert!(o.stderr.contains("1 read again whole"), "{}", o.stderr);
    // the trial's run keeps the 200, marked as sonde's, and where it stopped
    let shown = b
        .run(
            None,
            &[
                "show",
                b.path("trials/retries.cut-body.sonde").to_str().unwrap(),
                "--requests",
                "-f",
                "json",
            ],
        )
        .await;
    let doc: serde_json::Value = serde_json::from_str(&shown.stdout).expect(&shown.stdout);
    let cut = doc["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["injected"] == "cut-body")
        .expect("the cut request");
    assert_eq!(
        (&cut["status"], &cut["responseBytes"]),
        (&200.into(), &500.into())
    );
    let header = |name: &str| {
        cut["responseHeaders"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["name"] == name)
            .map(|h| h["value"].as_str().unwrap().to_string())
    };
    assert_eq!(header("x-sonde-fault").as_deref(), Some("cut-body"));
    assert_eq!(header("x-sonde-cut-at").as_deref(), Some("500"));

    // one that takes what came, and exits as its clean run did
    let o = b
        .run(
            Some("never-downloads"),
            &[
                "run",
                "--policy",
                "allow",
                "--trial=cut-body",
                "-o",
                "never.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&b.path("never.sonde"));
    let t = trial(&all, "cut-body");
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert_eq!((&t["retried"], &t["cut"]), (&0.into(), &1.into()));
    assert_eq!(t["finding"]["where"]["kind"], "GetObject");
    assert_eq!(t["finding"]["where"]["key"], "data/big");
    assert_eq!(t["finding"]["advice"]["key"], "trial.advice.cut");
    assert!(
        o.stderr
            .contains("! broke under cut-body: 1 download cut short and the rest never read: the half was taken as the whole (exit 0, as the clean run) (at GetObject data/big)"),
        "{}",
        o.stderr
    );
    // `check` says where, in every format
    let c = b.run(None, &["check", "never.sonde"]).await;
    assert_eq!(c.code, Some(1), "{}", c.stdout);
    assert!(c.stdout.contains("at GetObject data/big"), "{}", c.stdout);
    for format in ["markdown", "github", "json"] {
        let c = b.run(None, &["check", "never.sonde", "-f", format]).await;
        assert_eq!(c.code, Some(1), "{format}: {}", c.stdout);
        // (JSON's verdicts are the table's rows: where is the finding's)
        assert!(
            format == "json" || c.stdout.contains("data/big"),
            "{format}: {}",
            c.stdout
        );
    }
}

/// `curl` that signs as the SDKs do, when this machine has one.
#[cfg(unix)]
fn curl_signs() -> bool {
    std::process::Command::new("curl")
        .args(["--aws-sigv4", "aws:amz:us-east-1:s3", "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

// (a shell script around curl: a Unix test)
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn curl_resumes_a_cut_download_rereads_it_or_keeps_the_half() {
    if !curl_signs() {
        eprintln!("skipped: no curl with --aws-sigv4 here");
        return;
    }
    let b = Bench::with_big().await;
    const CURL: &str = "curl -sS --aws-sigv4 aws:amz:us-east-1:s3 --user \"$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY\"";
    let run = |name: &'static str, flags: &'static str, then: &'static str| {
        let get =
            format!("{CURL} {flags} -o out-{name}-$SONDE_TRIAL \"$AWS_ENDPOINT_URL/data/big\"");
        let script = format!(
            "rm -f out-{name}-$SONDE_TRIAL; {get}{}",
            then.replace("AGAIN", &get)
        );
        let mut c = b.sonde(None);
        c.args(["run", "--trial=cut-body", "-o"])
            .arg(format!("{name}.sonde"))
            .args(["--", "sh", "-c", &script]);
        async move { out(c.output().await.unwrap()) }
    };
    let size = |file: &str| {
        std::fs::metadata(b.path(file))
            .map(|m| m.len())
            .unwrap_or(0)
    };

    // -C -: when the first try leaves half a file, the rest is asked for by
    // Range, from where the body stopped
    let o = run("resume", "-C -", " || AGAIN").await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("resume.sonde"));
    let t = trial(&all, "cut-body");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!((&t["cut"], &t["resumed"]), (&1.into(), &1.into()), "{t:#}");
    assert!(o.stderr.contains("1 resumed from the cut"), "{}", o.stderr);
    assert_eq!(size("out-resume-cut-body"), BIG as u64);

    // --retry alone: the whole of it again
    let o = run("again", "--retry 3 --retry-all-errors --retry-delay 0", "").await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("again.sonde"));
    let t = trial(&all, "cut-body");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!((&t["cut"], &t["reread"]), (&1.into(), &1.into()), "{t:#}");
    assert_eq!(size("out-again-cut-body"), BIG as u64);

    // no retry, and a script that does not look at curl's exit: half a file
    let o = run("half", "", "; exit 0").await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&b.path("half.sonde"));
    let t = trial(&all, "cut-body");
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert_eq!(size("out-half-cut-body"), BIG as u64 / 2);
    assert_eq!(t["finding"]["where"]["key"], "data/big");

    // no retry, and curl's own exit (18, a partial file): broke by the exit
    let o = run("fails", "", "").await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&b.path("fails.sonde"));
    let t = trial(&all, "cut-body");
    assert_eq!(
        (&t["standing"], &t["exit"]),
        (&"broke".into(), &18.into()),
        "{t:#}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_race_is_run_again_given_up_written_over_or_stops_a_fenced_writer() {
    let b = Bench::new().await;
    // reads the log again and commits the next number
    let o = run_keyed(
        &b,
        "commits",
        "t-{trial}/_delta_log",
        &["run", "--trial", "-o", "commits.sonde"],
    )
    .await;
    let all = trials(&b.path("commits.sonde"));
    // chosen by itself: the clean run wrote on a condition
    let t = trial(&all, "lost-race");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(
        (&t["faults"], &t["races"], &t["retried"]),
        (&1.into(), &1.into(), &1.into()),
        "{t:#}"
    );
    // the write it was told it lost is in no store: it read the log again,
    // found no commit there and made its own once (32.0 sent the lost write
    // on, and this writer committed again as number 2 over it)
    let keys = b.store.keys("data");
    let commits = |place: &str| -> Vec<&String> {
        let log = format!("{place}/_delta_log/");
        keys.iter().filter(|k| k.starts_with(&log)).collect()
    };
    assert_eq!(
        commits("t-lost-race"),
        [&format!("t-lost-race/_delta_log/{:020}.json", 1)],
        "{keys:?}"
    );
    assert_eq!(commits("t-clean").len(), 1, "{keys:?}");
    // (the lost answer of a conditional create is another matter: that
    // write is in the store, and its retry finds it there and takes it for
    // another's. The table then holds its commit more than once, and the verdict
    // says so)
    assert!(commits("t-lost-answer").len() > 1, "{keys:?}");
    assert_eq!(
        trial(&all, "lost-answer")["standing"],
        "broke",
        "{}",
        o.stderr
    );
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    // the 412 was sonde's: the run does not call it the store's race
    let shown = b
        .run(
            None,
            &[
                "show",
                b.path("trials/commits.lost-race.sonde").to_str().unwrap(),
                "-f",
                "json",
            ],
        )
        .await;
    assert!(!shown.stdout.contains("obs.races"), "{}", shown.stdout);

    // takes the 412 for an answer and exits 0: the commit was never made
    let o = run_keyed(
        &b,
        "never-commits",
        "n-{trial}/_delta_log",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=lost-race",
            "-o",
            "never.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&b.path("never.sonde"));
    let t = trial(&all, "lost-race");
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert_eq!(t["finding"]["where"]["kind"], "PutObject");
    assert_eq!(
        t["finding"]["where"]["key"],
        format!("data/n-lost-race/_delta_log/{:020}.json", 1)
    );
    assert_eq!(t["finding"]["advice"]["key"], "trial.advice.race");
    assert!(
        o.stderr
            .contains("lost its race: no commit followed it and nothing read back what won, and the program exited 0"),
        "{}",
        o.stderr
    );

    // writes the contested key without its condition
    let o = run_keyed(
        &b,
        "never-overwrites",
        "o-{trial}/_delta_log",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=lost-race",
            "-o",
            "over.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let all = trials(&b.path("over.sonde"));
    let t = trial(&all, "lost-race");
    assert_eq!(t["standing"], "broke", "{t:#}");
    assert!(o.stderr.contains("without a condition"), "{}", o.stderr);

    // a SlateDB writer that is fenced and stops: what the format asks
    let o = run_keyed(
        &b,
        "never-fenced",
        "db-{trial}/wal",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=lost-race",
            "-o",
            "fenced.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(0), "stopping is not breaking: {}", o.stderr);
    let all = trials(&b.path("fenced.sonde"));
    let t = trial(&all, "lost-race");
    assert_eq!(t["standing"], "survived", "{t:#}");
    assert_eq!(
        (&t["fenced"], &t["exit"]),
        (&true.into(), &3.into()),
        "{t:#}"
    );
    assert!(o.stderr.contains("fenced"), "{}", o.stderr);
    // the same stop on any other log is giving up
    let o = run_keyed(
        &b,
        "never-fenced",
        "f-{trial}/_delta_log",
        &[
            "run",
            "--policy",
            "allow",
            "--trial=lost-race",
            "-o",
            "gaveup.sonde",
        ],
    )
    .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    assert_eq!(
        trial(&trials(&b.path("gaveup.sonde")), "lost-race")["standing"],
        "broke"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scenario_named_twice_runs_once() {
    let b = Bench::new().await;
    let o = b
        .run(
            Some("retrying"),
            &[
                "run",
                "--trial=slowdown",
                "--trial=slowdown",
                "-o",
                "run.sonde",
            ],
        )
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert_eq!(trials(&b.path("run.sonde")).len(), 1);
    assert!(
        o.stderr.contains("runs once more, under the scenario."),
        "once, not twice into one file: {}",
        o.stderr
    );
    // 39.0: `--fault S` is `--trial=S`
    let o = b
        .run(
            Some("retrying"),
            &["run", "--fault", "slowdown", "-o", "gone.sonde"],
        )
        .await;
    assert_eq!(o.code, Some(64), "{}", o.stderr);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_interrupt_ends_what_the_program_started_too() {
    let b = Bench::new().await;
    let pidfile = b.path("grandchild.pid");
    let mut c = b.sonde(Some("spawns-under-trial"));
    c.env("E2E_PIDFILE", &pidfile)
        .args(["run", "--trial", "-o", "run.sonde", "--"])
        .args(the_program_command())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = c.spawn().unwrap();
    let pid = child.id().unwrap();
    for _ in 0..600 {
        if pidfile.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let grandchild = std::fs::read_to_string(&pidfile).expect("the program started its own");
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", grandchild.trim()])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    assert!(alive(), "the grandchild runs");
    // as a supervisor does: the signal to sonde alone, not to a terminal's group
    let sent = std::process::Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let o = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait_with_output())
        .await
        .expect("sonde ended the trial")
        .unwrap();
    assert_eq!(out(o).code, Some(130));
    for _ in 0..100 {
        if !alive() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!alive(), "the program's own process went with it");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_input_too_large_to_hold_is_fed_to_every_run_all_the_same() {
    use tokio::io::AsyncWriteExt;
    let b = Bench::new().await;
    let mut c = b.sonde(Some("stdin-size"));
    c.args(["run", "--trial=slowdown", "-o", "run.sonde", "--"])
        .args(the_program_command())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    // past the 8 MiB sonde keeps in memory: kept in a file for the trial
    const SIZE: usize = (9 << 20) + 5;
    let piece = vec![b'x'; 1 << 20];
    let mut left = SIZE;
    while left > 0 {
        let n = left.min(piece.len());
        stdin.write_all(&piece[..n]).await.unwrap();
        left -= n;
    }
    drop(stdin);
    let o = out(child.wait_with_output().await.unwrap());
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&b.path("run.sonde"));
    let t = trial(&all, "slowdown");
    assert_eq!(
        (&t["exit"], &t["standing"]),
        (&0.into(), &"survived".into()),
        "{t:#}"
    );
    // the trial's run wrote last: it read every byte the clean run did
    assert_eq!(
        b.store.state.lock().buckets["data"]["size"].0,
        SIZE.to_string().as_bytes()
    );
    assert_eq!(
        b.store.sent("PUT /data/size").len(),
        2,
        "clean run and trial"
    );
}

/// By default a plain run lets a program do what it would without sonde,
/// deletes too; a trial's runs refuse the deletes of what they did not make.
#[tokio::test(flavor = "multi_thread")]
async fn a_plain_run_allows_deletes_and_a_trial_refuses_them() {
    let b = Bench::new().await;
    let o = b
        .run(Some("retrying"), &["run", "--trial", "-o", "run.sonde"])
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert!(o.stderr.contains("did not break"), "{}", o.stderr);
    // another program writes over what the first wrote, on the first try
    let other = b
        .run(
            Some("retrying"),
            &["run", "--name", "other", "-o", "other.sonde"],
        )
        .await;
    assert_eq!(other.code, Some(0), "{}", other.stderr);
    // deletes go through by default
    let deletes = b
        .run(Some("batches"), &["run", "-o", "deletes.sonde"])
        .await;
    assert_eq!(deletes.code, Some(0), "{}", deletes.stderr);
    // the flag refuses them
    let flag = b
        .run(
            Some("batches"),
            &["run", "--policy", "no-delete", "-o", "flag.sonde"],
        )
        .await;
    assert_eq!(flag.code, Some(1), "{}", flag.stderr);
    let s = sonde_analysis::run::RunFile::open(&b.path("flag.sonde")).unwrap();
    let refused = s.records.iter().find(|r| r.status == Some(403)).unwrap();
    assert!(
        refused
            .rare()
            .error_body
            .as_deref()
            .is_some_and(|e| e.contains("no-delete")),
        "{refused:?}"
    );
    // and so does the project's file
    std::fs::write(b.path("sonde.toml"), "[record]\npolicy = \"no-delete\"\n").unwrap();
    let project = b
        .run(Some("batches"), &["run", "-o", "project.sonde"])
        .await;
    assert_eq!(project.code, Some(1), "{}", project.stderr);
    std::fs::write(b.path("sonde.toml"), "[record]\npolicy = \"everything\"\n").unwrap();
    let wrong = b.run(Some("retrying"), &["run", "-o", "again.sonde"]).await;
    assert_eq!(wrong.code, Some(64), "{}", wrong.stderr);
    assert!(wrong.stderr.contains("one of allow"), "{}", wrong.stderr);
}

/// The newcomer's walk: a program that rewrites its own outputs is run
/// again, and a trial is tried again, under the default policy.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_rewrites_its_own_outputs_and_a_trial_is_tried_again_under_no_delete() {
    let b = Bench::new().await;
    // a plain second run of a program that writes the same key
    for n in 0..2 {
        let o = run_keyed(&b, "key", "out/state", &["run"]).await;
        assert_eq!(o.code, Some(0), "run {n}: {}", o.stderr);
    }
    // a trial, then the same trial again: `{trial}` keys are the same each
    // time, and the second trial's clean run is not refused
    for n in 0..2 {
        let o = run_keyed(&b, "key", "t{trial}/x", &["run", "--trial"]).await;
        assert_eq!(o.code, Some(0), "trial {n}: {}", o.stderr);
        assert!(o.stderr.contains("did not break"), "{}", o.stderr);
    }
    // and a key it never wrote, there before: written over (yesterday's output)
    b.store
        .state
        .lock()
        .buckets
        .entry("data".into())
        .or_default()
        .insert("theirs".into(), (b"keep".to_vec(), "\"t\"".into()));
    let o = run_keyed(&b, "key", "theirs", &["run"]).await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert_ne!(b.store.state.lock().buckets["data"]["theirs"].0, b"keep");
}

/// A scenario the policy refused is "refused", never "broke", and is tried
/// again.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_by_the_policy_under_a_trial_is_its_own_outcome() {
    let b = Bench::new().await;
    // what the trial's run will delete is there, and not the program's
    b.store
        .state
        .lock()
        .buckets
        .entry("data".into())
        .or_default()
        .insert("etl-slowdown/lock".into(), (b"x".to_vec(), "\"x\"".into()));
    let o = b
        .run(
            Some("never-cleans"),
            &["run", "--trial=slowdown", "-o", "run.sonde"],
        )
        .await;
    assert_eq!(o.code, Some(0), "not broke: {}", o.stderr);
    let all = trials(&b.path("run.sonde"));
    let t = trial(&all, "slowdown");
    assert_eq!(t["standing"], "refused", "{t:#}");
    // its keys carry the trial's name already: not told to add it
    assert_eq!(t["finding"]["advice"]["key"], "trial.advice.policy.placed");
    assert!(o.stderr.contains("refused    slowdown"), "{}", o.stderr);
    assert!(
        o.stderr
            .contains("refused by the recording policy (no-delete)"),
        "{}",
        o.stderr
    );
    let c = b.run(None, &["check", "run.sonde"]).await;
    assert_eq!(c.code, Some(0), "{}", c.stdout);
    assert!(c.stdout.contains("refused    slowdown"), "{}", c.stdout);
}

/// Broke, changed, tried again: every scenario runs again, what broke is a
/// finding of the run, and once survived it reads fixed; each verdict says
/// what it was ("broke on …, survived since"), in `check` and `show` too.
/// (28.0 had `--again` for what broke, and the advice apart from findings.)
#[tokio::test(flavor = "multi_thread")]
async fn trying_again_reads_what_broke_fixed_and_says_it_survived_since() {
    let b = Bench::new().await;
    let o = b
        .run(
            Some("never-twice"),
            &["run", "--trial", "--name", "etl", "-o", "run.sonde"],
        )
        .await;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    // what broke is a finding: why, where, and what to change
    assert!(o.stderr.contains("! broke under "), "{}", o.stderr);
    assert!(!o.stderr.contains("--again"), "{}", o.stderr);
    let first = trials(&b.path("run.sonde"));
    let broke: Vec<String> = first
        .iter()
        .filter(|t| t["standing"] == "broke")
        .map(|t| t["scenario"].as_str().unwrap().to_string())
        .collect();
    assert!(!broke.is_empty(), "{first:#?}");
    // the program changed: it retries now, and the same command tries it
    let again = b
        .run(
            Some("retrying"),
            &["run", "--trial", "--name", "etl", "-o", "run.sonde"],
        )
        .await;
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    let now = trials(&b.path("run.sonde"));
    // every scenario its clean run calls for, what broke among them
    for s in &broke {
        assert!(
            now.iter().any(|t| t["scenario"] == s.as_str()),
            "{s}: {}",
            again.stderr
        );
    }
    // the verdicts say it: survived now, broke before
    for s in &broke {
        assert!(
            again.stderr.contains(&format!("  survived   {s}")),
            "{s}: {}",
            again.stderr
        );
    }
    assert!(
        again.stderr.contains(", survived since"),
        "{}",
        again.stderr
    );
    // check and show say it, and their JSON has the history
    let c = b.run(None, &["check", "run.sonde"]).await;
    assert_eq!(c.code, Some(0), "{}{}", c.stdout, c.stderr);
    assert!(c.stdout.contains(", survived since"), "{}", c.stdout);
    let j = b.run(None, &["check", "run.sonde", "-f", "json"]).await;
    let doc: serde_json::Value = serde_json::from_str(&j.stdout).expect(&j.stdout);
    let tried = doc["trials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["scenario"] == broke[0].as_str())
        .unwrap();
    let history = tried["history"].as_array().unwrap();
    assert_eq!(history.len(), 2, "{history:#?}");
    assert_eq!(history[1]["standing"], "survived");
    assert_eq!(history[1]["run"], "run.sonde");
    let s = b.run(None, &["show", "run.sonde"]).await;
    assert!(s.stdout.contains("Under faults:"), "{}", s.stdout);
    assert!(s.stdout.contains(", survived since"), "{}", s.stdout);
    let j = b.run(None, &["show", "run.sonde", "-f", "json"]).await;
    let doc: serde_json::Value = serde_json::from_str(&j.stdout).expect(&j.stdout);
    let fixed = doc["since"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["identity"] == format!("trial|{}", broke[0]))
        .unwrap_or_else(|| panic!("{}", doc["since"]));
    assert_eq!(fixed["state"], "fixed", "{fixed}");
    // recorded again to the same file: the verdicts are the program's, kept
    let plain = b
        .run(
            Some("retrying"),
            &["run", "--name", "etl", "-o", "run.sonde"],
        )
        .await;
    assert_eq!(plain.code, Some(0), "{}", plain.stderr);
    assert!(!sonde_analysis::trial::read_verdicts(&b.path(".")).is_empty());
    // `--again` is no flag
    let gone = b
        .run(
            Some("retrying"),
            &["run", "--again", "--name", "etl", "-o", "run.sonde"],
        )
        .await;
    assert_eq!(gone.code, Some(64), "{}", gone.stderr);
}

/// `run --demo`: the program against the built-in store, no endpoint
/// configured and no secrets; its times said indicative, once.
#[tokio::test(flavor = "multi_thread")]
async fn run_demo_records_a_program_against_the_built_in_store() {
    let dir = tempfile::tempdir().unwrap();
    let sonde = |args: &[&str], program: bool| {
        let mut c = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"));
        c.current_dir(dir.path())
            .env("SONDE_CONFIG_DIR", dir.path().join("config"))
            .env("SONDE_DATA_DIR", dir.path().join("data"))
            .env("AWS_EC2_METADATA_DISABLED", "true")
            .env_remove("AWS_ACCESS_KEY_ID")
            .env_remove("AWS_SECRET_ACCESS_KEY")
            .env_remove("AWS_PROFILE")
            .env("SONDE_E2E", "demo")
            .args(args)
            .stdin(Stdio::null());
        if program {
            c.arg("--").args(the_program_command());
        }
        c
    };
    let run = dir.path().join("demo.sonde");
    let o = out(sonde(&["run", "--demo", "-o", run.to_str().unwrap()], true)
        .output()
        .await
        .unwrap());
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    // its times said indicative, once
    assert_eq!(
        o.stderr
            .matches("the demo store's times are indicative")
            .count(),
        1,
        "{}",
        o.stderr
    );
    let shown = out(sonde(&["show", run.to_str().unwrap(), "-f", "json"], false)
        .output()
        .await
        .unwrap());
    let v: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
    assert_eq!(v["summary"]["requests"], 2, "{v}");
    assert_eq!(v["summary"]["errors"], 0, "{v}");
    // one store at a time
    for other in [&["--url", "http://127.0.0.1:9"][..], &["-e", "mine"][..]] {
        let mut args = vec!["run", "--demo"];
        args.extend_from_slice(other);
        let o = out(sonde(&args, true).output().await.unwrap());
        assert_eq!(o.code, Some(64), "{other:?}: {}", o.stderr);
    }
}

/// A boto3-like upload under a lost answer and a completion answered 500 on
/// the demo store: its completion retried is answered as S3 and moto answer
/// it (the same result), so it survives as it does on them; and aborting its
/// own upload, when it gives up, is never refused.
#[tokio::test(flavor = "multi_thread")]
async fn an_upload_under_lost_answers_survives_on_the_demo_store_as_on_s3() {
    let dir = tempfile::tempdir().unwrap();
    let sonde = |args: &[&str]| {
        let mut c = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"));
        c.current_dir(dir.path())
            .env("SONDE_CONFIG_DIR", dir.path().join("config"))
            .env("SONDE_DATA_DIR", dir.path().join("data"))
            .env("SONDE_E2E", "transfer")
            .env("E2E_BUCKET", "demo")
            .stdin(Stdio::null())
            .args(args)
            .arg("--")
            .args(the_program_command());
        c
    };
    let o = out(sonde(&[
        "run",
        "--demo",
        "--trial=lost-answer",
        "--trial=complete-500",
        "-o",
        "up.sonde",
    ])
    .output()
    .await
    .unwrap());
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let all = trials(&dir.path().join("up.sonde"));
    for name in ["lost-answer", "complete-500"] {
        assert_eq!(
            trial(&all, name)["standing"],
            "survived",
            "{name}: {}",
            o.stderr
        );
    }
    assert!(
        o.stderr.contains("The program did not break."),
        "{}",
        o.stderr
    );
    assert!(!o.stderr.contains("refused"), "{}", o.stderr);
}

/// Every trial on the demo store starts from where the clean run did: a
/// program that leaves what is there already writes it all again (47.0).
#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_skips_what_is_there_is_tried_on_the_store_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"));
    c.current_dir(dir.path())
        .env("SONDE_CONFIG_DIR", dir.path().join("config"))
        .env("SONDE_DATA_DIR", dir.path().join("data"))
        .env("SONDE_E2E", "once")
        .env("E2E_BUCKET", "demo")
        .stdin(Stdio::null())
        .args([
            "run",
            "--demo",
            "--trial=slowdown,error",
            "-o",
            "once.sonde",
        ])
        .arg("--")
        .args(the_program_command());
    let o = out(c.output().await.unwrap());
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    for t in trials(&dir.path().join("once.sonde")) {
        assert_eq!(t["standing"], "survived", "{t:#}");
        assert!(t["faults"].as_u64() > Some(0), "{t:#}");
    }
}

/// Keys the store holds under `data`.
fn keys(b: &Bench) -> Vec<String> {
    let s = b.store.state.lock();
    s.buckets["data"].keys().cloned().collect()
}

/// A program is killed after each of its writes and run again, and run
/// twice at once: what it leaves is held against what it leaves alone, and
/// what those runs wrote is removed, but for what they left wrong.
#[tokio::test]
async fn a_programs_data_after_a_crash_and_of_two_copies_is_held_against_its_clean_runs() {
    let run = async |program: &'static str| {
        let b = Bench::new().await;
        let o = run_keyed(
            &b,
            program,
            "etl-{trial}",
            &["run", "--trial=crash,two-copies", "-o", "r.sonde"],
        )
        .await;
        let t = trials(&b.path("r.sonde"));
        (b, o, t)
    };
    let (safe, counts, marks, stops) = tokio::join!(
        run("data-safe"),
        run("data-counts"),
        run("data-marks"),
        run("data-stops"),
    );
    // written again as it was: the same data, but for one object that is
    // another each time, which a lost row would not be told by (44.0); run
    // again after a kill it did all of it itself, so that one is its own (46.2)
    let (b, o, t) = safe;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    for (s, standing, untold) in [("crash", "survived", 0), ("two-copies", "unclear", 1)] {
        let t = trial(&t, s);
        assert_eq!(t["standing"], standing, "{t}");
        assert_eq!(
            (
                &t["data"]["objects"],
                &t["data"]["varying"],
                &t["data"]["untold"]
            ),
            (&6.into(), &1.into(), &untold.into()),
            "{t}"
        );
    }
    assert_eq!(trial(&t, "crash")["data"]["tried"], 6);
    assert!(
        o.stderr.contains("killed after each of its 6 writes"),
        "{}",
        o.stderr
    );
    // only the clean run's own place is left
    let left = keys(&b);
    assert!(left.iter().all(|k| k.starts_with("etl-clean/")), "{left:?}");

    // counted twice, and one output more
    let (b, o, t) = counts;
    assert_eq!(o.code, Some(1), "{}", o.stderr);
    let crash = trial(&t, "crash");
    assert_eq!(crash["standing"], "broke", "{crash}");
    assert_eq!(
        (&crash["data"]["tried"], &crash["data"]["writes"]),
        (&8.into(), &12.into())
    );
    let wrong = crash["data"]["wrong"].as_array().unwrap();
    assert!(
        wrong.iter().any(|w| w["different"] == 1 && w["extra"] == 1),
        "{crash}"
    );
    assert!(
        wrong
            .iter()
            .all(|w| w["missing"] == 0 && w["after"]["kind"] == "PutObject"),
        "{crash}"
    );
    // (a total both add to may come out right by the way they fall)
    assert_ne!(trial(&t, "two-copies")["standing"], "survived");
    assert!(o.stderr.contains("If-Match"), "{}", o.stderr);
    // kept to look at, and said where
    assert!(
        o.stderr.contains("kept to look at, under crash-"),
        "{}",
        o.stderr
    );
    assert!(keys(&b).iter().any(|k| k.starts_with("etl-crash-")));
    // tried again as said
    assert!(
        o.stderr.contains("--trial=crash,two-copies"),
        "{}",
        o.stderr
    );

    // marked done before it is: never written
    let (_, _, t) = marks;
    let crash = trial(&t, "crash");
    assert_eq!(crash["standing"], "broke", "{crash}");
    let wrong = crash["data"]["wrong"].as_array().unwrap();
    assert_eq!(wrong.len(), 4, "{crash}");
    assert!(
        wrong
            .iter()
            .all(|w| w["missing"] == 1 && w["key"] == "data/etl-{trial}/out/{n}"),
        "{crash}"
    );

    // whole, and it fails: degraded
    let (_, o, t) = stops;
    let crash = trial(&t, "crash");
    assert_eq!(crash["standing"], "degraded", "{crash}");
    assert_eq!(crash["data"]["wrong"][0]["exit"], 3, "{crash}");
    assert!(o.stderr.contains("degraded under"), "{}", o.stderr);
}

/// A request refused for good (48.0): passed over, the program ends well
/// without its data, and broke; a program that stops at it survived.
#[tokio::test]
async fn a_program_that_passes_over_a_refused_write_broke_and_one_that_stops_survived() {
    let run = async |program: &'static str| {
        let b = Bench::new().await;
        let args = ["run", "--trial=denied", "-o", "r.sonde"];
        let o = run_keyed(&b, program, "etl-{trial}", &args).await;
        let t = trial(&trials(&b.path("r.sonde")), "denied").clone();
        (o, t)
    };
    let ((over, t), (says, told), (stops, s)) =
        tokio::join!(run("passes-over"), run("says-it"), run("stops-at-it"));
    assert_eq!(over.code, Some(1), "{}", over.stderr);
    assert_eq!(t["standing"], "broke", "{t}");
    let wrong = &t["data"]["wrong"][0];
    assert_eq!(
        (&wrong["missing"], &wrong["refused"]),
        (&1.into(), &"PutObject".into()),
        "{t}"
    );
    // (it went on as well, and said so: 50.0)
    assert_eq!(says.code, Some(0), "{}", says.stderr);
    assert_eq!(told["standing"], "told", "{told}");
    assert_eq!(stops.code, Some(0), "{}", stops.stderr);
    assert_eq!(s["standing"], "survived", "{s}");
    assert_eq!(s["data"]["stopped"], s["data"]["tried"], "{s}");
}

/// What the trials of the data wrote goes however they end: a clean run
/// that fails, an upload with no part, a Ctrl-C.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn what_the_trials_of_the_data_wrote_is_removed_however_they_end() {
    let args = ["run", "--trial=crash", "-o", "r.sonde"];
    let b = Bench::new().await;
    let o = run_keyed(&b, "data-fails", "etl-{trial}", &args).await;
    assert!(o.stderr.contains("not tried"), "{}", o.stderr);
    let left = keys(&b);
    assert!(left.iter().all(|k| k.starts_with("etl-clean/")), "{left:?}");
    // (the clean run's own four: the user's)
    assert_eq!(b.store.state.lock().open_uploads(), 4);

    let b = Bench::new().await;
    let mut c = b.sonde(Some("data-slow"));
    c.args(args)
        .arg("--")
        .args(the_program_command())
        .arg("E2E_KEY=etl-{trial}")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = c.spawn().unwrap();
    for _ in 0..1200 {
        if keys(&b).iter().any(|k| k.starts_with("etl-crash-1")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let sent = std::process::Command::new("kill")
        .args(["-INT", &child.id().unwrap().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let o = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait_with_output())
        .await
        .expect("sonde ended the trial")
        .unwrap();
    assert_eq!(out(o).code, Some(130));
    let left = keys(&b);
    assert!(left.iter().all(|k| k.starts_with("etl-clean/")), "{left:?}");
}

/// A small text that a run again made too large to read is not the clean
/// run's: never "survived" for want of reading it.
#[tokio::test]
async fn a_small_text_grown_past_what_is_read_is_another() {
    let b = Bench::new().await;
    let o = run_keyed(
        &b,
        "data-grows",
        "etl-{trial}",
        &["run", "--trial=crash", "-o", "r.sonde"],
    )
    .await;
    let t = trials(&b.path("r.sonde"));
    let crash = trial(&t, "crash");
    assert_eq!(crash["standing"], "broke", "{crash} {}", o.stderr);
    assert_eq!(crash["data"]["wrong"][0]["different"], 1, "{crash}");
}

/// Without a place for each run, what one crash left would be the next's
/// start: refused when asked for, not tried otherwise.
#[tokio::test]
async fn a_crash_is_not_tried_where_runs_share_a_place() {
    let b = Bench::new().await;
    let o = run_keyed(
        &b,
        "data-safe",
        "etl",
        &["run", "--trial=crash", "-o", "r.sonde"],
    )
    .await;
    assert_eq!(o.code, Some(64), "{}", o.stderr);
    assert!(o.stderr.contains("a place of its own"), "{}", o.stderr);
    let o = run_keyed(&b, "data-safe", "etl", &["run", "--trial", "-o", "r.sonde"]).await;
    assert!(
        o.stderr.contains("not tried without a place"),
        "{}",
        o.stderr
    );
    assert!(
        trials(&b.path("r.sonde"))
            .iter()
            .all(|t| t["data"].is_null())
    );
}

/// `[data]` of sonde.toml: where more is right, and what is not tried.
#[tokio::test]
async fn a_project_says_what_of_its_data_is_right() {
    let b = Bench::new().await;
    std::fs::write(
        b.path("sonde.toml"),
        "[data]\ntwo-copies = false\nignore = [\"total\"]\nmay-repeat = [\"out/\"]\n",
    )
    .unwrap();
    let o = run_keyed(
        &b,
        "data-counts",
        "etl-{trial}",
        &["run", "--trial", "-o", "r.sonde"],
    )
    .await;
    let t = trials(&b.path("r.sonde"));
    assert_eq!(trial(&t, "crash")["standing"], "survived", "{}", o.stderr);
    assert!(t.iter().all(|t| t["scenario"] != "two-copies"));
}

/// What an agent claims of a run (50.0): its facts held to the recording,
/// and with `--prove` the trial it names run. Nothing is kept of an answer
/// that is none, and with nobody to answer the case is only printed.
#[tokio::test]
async fn what_a_program_prints_is_kept_in_its_run_without_its_secrets_and_given_to_an_agent() {
    let b = Bench::new().await;
    let sh = |text: &str| match cfg!(windows) {
        true => vec!["cmd".to_string(), "/c".into(), text.into()],
        false => vec!["sh".to_string(), "-c".into(), text.into()],
    };
    // (a request, so that there is a run: without one nothing is kept)
    let prints = async |args: &[&str], text: &str| {
        let mut c = b.sonde(Some("data-marks"));
        c.env("SAID", "x").args(["run", "--force"]).args(args);
        let me = the_program_command().join(" ");
        let all = format!("{text} && {me} E2E_KEY=out-{{trial}}");
        out(c.arg("--").args(sh(&all)).output().await.unwrap())
    };
    let secret = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
    let text = format!("echo rows 12&& echo aws_secret_access_key={secret}&& echo oops 1>&2");
    let o = prints(&["-o", "p.sonde"], &text).await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    // the program's own output is as it was: what is masked is what is kept
    assert!(o.stdout.contains("rows 12"), "{}", o.stdout);
    assert!(o.stdout.contains(secret), "{}", o.stdout);
    assert!(o.stderr.contains("oops"), "{}", o.stderr);
    let run = sonde_analysis::run::RunFile::open(&b.path("p.sonde")).unwrap();
    let kept: Vec<&str> = run.logs.iter().map(|l| l.text.as_str()).collect();
    assert!(kept.iter().any(|l| l.contains("rows 12")), "{kept:?}");
    assert!(kept.iter().any(|l| l.contains("oops")), "{kept:?}");
    assert!(!kept.iter().any(|l| l.contains("wJalr")), "{kept:?}");
    let case = b.run(None, &["review", "p.sonde"]).await;
    assert!(case.stdout.contains("rows 12"), "{}", case.stdout);
    assert!(!case.stdout.contains("wJalr"), "{}", case.stdout);
    assert!(case.stderr.contains("of output"), "{}", case.stderr);

    // none of it, when it is not to be kept: by the option, and by the project
    let none = |file: &str| {
        let run = sonde_analysis::run::RunFile::open(&b.path(file)).unwrap();
        assert!(!run.records.is_empty());
        run.logs.is_empty()
    };
    let o = prints(&["-o", "n.sonde", "--no-output"], "echo rows 12").await;
    assert!(o.stdout.contains("rows 12"), "{}", o.stdout);
    assert!(none("n.sonde"));
    std::fs::write(b.path("sonde.toml"), "[record]\noutput = false\n").unwrap();
    prints(&["-o", "c.sonde"], "echo rows 12").await;
    assert!(none("c.sonde"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_follows_its_claims_to_the_program_as_changed_and_waits_only_so_long() {
    let b = Bench::new().await;
    // (in a folder of its own: what is done already is not done again)
    for (file, key) in [("r.sonde", "etl-{trial}"), ("later.sonde", "etl2-{trial}")] {
        let o = run_keyed(&b, "data-marks", key, &["run", "-o", file]).await;
        assert_eq!(o.code, Some(0), "{}", o.stderr);
    }
    let run = sonde_analysis::run::RunFile::open(&b.path("r.sonde")).unwrap();
    let put = run
        .records
        .iter()
        .find(|r| r.kind == "PutObject")
        .unwrap()
        .id;
    let later = sonde_analysis::run::RunFile::open(&b.path("later.sonde")).unwrap();
    let put_later = later
        .records
        .iter()
        .find(|r| r.kind == "PutObject")
        .unwrap()
        .id;
    let fact = serde_json::json!({"is": "unconditional", "write": put});
    let now = serde_json::json!({"is": "unconditional", "write": put_later});
    let claim = serde_json::json!({"title": "It\n writes over what is there", "requests": [put], "facts": [fact]});
    let write = |v: serde_json::Value| std::fs::write(b.path("a.json"), v.to_string()).unwrap();
    // nothing was said of it yet
    let since = ["review", "later.sonde", "--since", "r.sonde", "-f", "json"];
    assert_ne!(b.run(None, &since).await.code, Some(0));
    write(serde_json::json!({"claims": [claim]}));
    let o = b
        .run(None, &["review", "r.sonde", "--answer", "a.json"])
        .await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    assert!(o.stdout.contains("It writes over"), "{}", o.stdout);
    let followed = async |args: &[&str]| {
        let o = b.run(None, &[&since[..], args].concat()).await;
        assert_eq!(o.code, Some(0), "{}", o.stderr);
        let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
        v["review"]["since"]["claims"][0].clone()
    };
    // no recording tells whether a write should have had a condition; an agent does, held to its facts
    assert_eq!(followed(&[]).await["now"], "unknown");
    write(
        serde_json::json!({"claims": [], "before": [{"claim": 1, "now": "still", "facts": [now]}]}),
    );
    let still = followed(&["--answer", "a.json"]).await;
    assert_eq!(
        (&still["now"], &still["by"]),
        (&"still".into(), &"agent".into())
    );
    write(
        serde_json::json!({"claims": [], "before": [{"claim": 1, "now": "gone",
        "facts": [{"is": "failed", "request": put_later}]}]}),
    );
    assert_eq!(followed(&["--answer", "a.json"]).await["now"], "unknown");

    // the code of a run from elsewhere, in a folder the user names
    std::fs::create_dir(b.path("src")).unwrap();
    let not = b
        .run(None, &["review", "r.sonde", "--code", "nowhere"])
        .await;
    assert_ne!(not.code, Some(0));
    // (a folder relative to where sonde stands: 51.0 read nothing in it, and said nothing)
    let mut run = sonde_analysis::run::RunFile::open(&b.path("r.sonde")).unwrap();
    for r in &mut run.records {
        let place = reqlog::Header::new("x-sonde-caller", "etl.py:1 main");
        r.lists_mut().request_headers.push(place);
    }
    sonde_analysis::import::save(&run, &b.path("placed.sonde")).unwrap();
    std::fs::write(b.path("src/etl.py"), "put_it_there()\n").unwrap();
    let args = ["review", "placed.sonde", "--code", "src"];
    let o = b.run(None, &args).await;
    assert!(o.stdout.contains("put_it_there()"), "{}", o.stdout);
    let both = ["review", "r.sonde", "--code", "src", "--redact"];
    assert_eq!(b.run(None, &both).await.code, Some(64));
    let slow = match cfg!(windows) {
        true => "ping -n 30 127.0.0.1",
        false => "sleep 30",
    };
    let began = std::time::Instant::now();
    let late = ["review", "r.sonde", "--with", slow, "--timeout", "1"];
    let o = b.run(None, &late).await;
    assert_ne!(o.code, Some(0));
    assert!(began.elapsed().as_secs() < 20, "{}", o.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claim_is_held_to_the_run_and_proven_by_the_trial_it_names() {
    let b = Bench::new().await;
    let args = ["run", "-o", "r.sonde"];
    let o = run_keyed(&b, "data-marks", "etl-{trial}", &args).await;
    assert_eq!(o.code, Some(0), "{}", o.stderr);
    let run = sonde_analysis::run::RunFile::open(&b.path("r.sonde")).unwrap();
    let of = |what: &str| {
        let is = |k: &str| k.ends_with(what);
        let mut all = run.records.iter().filter(|r| r.kind == "PutObject");
        let r = all.find(|r| r.key.as_deref().is_some_and(is)).unwrap();
        r.id
    };
    let (mark, out) = (of("mark/2"), of("out/2"));

    let case = b.run(None, &["review", "r.sonde"]).await;
    assert_eq!(case.code, Some(0), "{}", case.stderr);
    assert!(
        case.stdout.contains(&format!("#{mark} ")),
        "{}",
        case.stdout
    );
    assert!(case.stderr.contains("went nowhere"), "{}", case.stderr);
    let hidden = b.run(None, &["review", "r.sonde", "--redact"]).await;
    assert!(!hidden.stdout.contains("mark/2"), "{}", hidden.stdout);

    let answer = serde_json::json!({"claims": [{
        "title": "an item said done before it is stored is passed over after a crash",
        "requests": [mark, out],
        "facts": [{"is": "after", "first": mark, "then": out}],
        "trial": "crash",
    }]});
    std::fs::write(b.path("a.json"), answer.to_string()).unwrap();
    let held = ["review", "r.sonde", "--answer", "a.json", "-f", "json"];
    let first = async |more: &[&str]| {
        let o = b
            .sonde(Some("data-marks"))
            .args([&held[..], more].concat())
            .output()
            .await
            .unwrap();
        let o = self::out(o);
        assert_eq!(o.code, Some(0), "{}", o.stderr);
        let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
        (v["review"]["claims"][0].clone(), o.stderr)
    };
    let (said, _) = first(&[]).await;
    assert_eq!(said["standing"], "evidence", "{said}");
    assert_eq!(said["trial"], "crash", "{said}");
    let (proven, how) = first(&["--prove"]).await;
    assert_eq!(proven["standing"], "proven", "{proven}\n{how}");
    assert!(proven["trial"].is_null(), "{proven}");

    std::fs::write(b.path("none.json"), "It looks fine to me.").unwrap();
    let none = b
        .run(None, &["review", "r.sonde", "--answer", "none.json"])
        .await;
    assert_ne!(none.code, Some(0));
    assert!(none.stderr.contains("not the JSON"), "{}", none.stderr);
    let shown = b.run(None, &["show", "r.sonde"]).await;
    assert!(shown.stdout.contains("1 proven"), "{}", shown.stdout);
    let gone = b
        .run(None, &["review", "r.sonde", "--with", "no-such-agent-here"])
        .await;
    assert!(gone.stderr.contains("cannot start"), "{}", gone.stderr);
    let alone = b.run(None, &["review", "r.sonde", "--prove"]).await;
    assert_eq!(alone.code, Some(64), "{}", alone.stderr);
}
