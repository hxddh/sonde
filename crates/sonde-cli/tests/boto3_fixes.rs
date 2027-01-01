//! The boto3 fixes sonde prints, run for real: a small program with the
//! pattern under `sonde run --demo`, then the same program with sonde's fix
//! pasted in as `show -f json` gives it, run again: the finding gone, the
//! fault survived. Needs python3 with boto3: skipped without, unless
//! SONDE_BOTO3 is set (CI's record job, which installs it).

use std::path::Path;
use std::process::Command;

use serde_json::Value;

const PRELUDE: &str =
    "import boto3, os, sys, threading, time\ns3 = boto3.client(\"s3\")\nb = \"demo\"\n";

fn boto3() -> bool {
    let ok = Command::new("python3")
        .args(["-c", "import boto3"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("SONDE_BOTO3").is_none(),
            "no python3 with boto3"
        );
        eprintln!("skipped: no python3 with boto3 here");
    }
    ok
}

fn sonde(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_sonde"));
    c.current_dir(dir)
        .env("SONDE_CONFIG_DIR", dir.join("config"))
        .env("SONDE_DATA_DIR", dir.join("data"));
    for k in ["AWS_PROFILE", "AWS_ENDPOINT_URL", "AWS_ENDPOINT_URL_S3"] {
        c.env_remove(k);
    }
    c
}

/// `program` (`name`.py) under `sonde run --demo` with `args`; its `show -f
/// json`.
fn run(dir: &Path, name: &str, program: &str, args: &[&str]) -> Value {
    run_by("python3", dir, name, program, args)
}

/// … by another Python than the PATH's.
fn run_by(python: &str, dir: &Path, name: &str, program: &str, args: &[&str]) -> Value {
    std::fs::write(dir.join(format!("{name}.py")), program).unwrap();
    // a file a run: the first run's, then its fix's
    let file = (1..)
        .map(|n| format!("{name}.{n}.sonde"))
        .find(|f| !dir.join(f).exists())
        .unwrap();
    let o = sonde(dir)
        .args(["run", "--demo", "--name", name, "-o", &file])
        .args(args)
        .args(["--", python, &format!("{name}.py")])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stderr);
    let shown = sonde(dir)
        .args(["show", &file, "-f", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&shown.stdout).unwrap_or_else(|e| panic!("{e}: {said}"))
}

/// The fix the run's diagnosis of `kind` prints for boto3.
fn fix(j: &Value, kind: &str) -> String {
    j["diagnoses"]
        .as_array()
        .and_then(|ds| ds.iter().find(|d| d["kind"] == kind))
        .and_then(|d| d["members"][0]["fix"]["code"].as_str())
        .unwrap_or_else(|| panic!("no {kind} with a fix: {j}"))
        .to_string()
}

fn kinds(j: &Value) -> Vec<String> {
    j["diagnoses"]
        .as_array()
        .map(|ds| ds.iter().map(|d| d["kind"].to_string()).collect())
        .unwrap_or_default()
}

fn standing(j: &Value) -> String {
    j["trials"][0]["standing"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

/// A body cut short raises as boto3 reads it: the fix reads the rest.
#[test]
fn a_body_cut_short_is_read_to_its_end_by_the_fix() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let put = "k = \"fx/big\"\ndata = os.urandom(256 * 1024)\ns3.put_object(Bucket=b, Key=k, Body=data)\n";
    let bad = format!(
        "{PRELUDE}{put}body = s3.get_object(Bucket=b, Key=k)[\"Body\"].read()\nassert body == data\n"
    );
    let j = run(t.path(), "cut", &bad, &["--trial=cut-body"]);
    assert_eq!(standing(&j), "broke", "{j}");
    let fixed = format!("{PRELUDE}{put}{}\nassert body == data\n", fix(&j, "trial"));
    let j = run(t.path(), "cut", &fixed, &["--trial=cut-body"]);
    assert_eq!(standing(&j), "survived", "{fixed}\n{j}");
}

/// A first byte 10 s late: the fix's timeout cuts it short and sends it
/// again, well before the stall ends.
#[test]
fn a_stalled_first_byte_is_sent_again_by_the_fixs_timeout() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let rest = "s3.put_object(Bucket=b, Key=\"k\", Body=b\"x\" * 1000)\nassert len(s3.get_object(Bucket=b, Key=\"k\")[\"Body\"].read()) == 1000\n";
    let j = run(
        t.path(),
        "stall",
        &format!("{PRELUDE}{rest}"),
        &["--trial=slow-first-byte"],
    );
    assert_eq!(standing(&j), "degraded", "{j}");
    let fixed = format!("{PRELUDE}{}\n{rest}", fix(&j, "trial"));
    let j = run(t.path(), "stall", &fixed, &["--trial=slow-first-byte"]);
    assert_eq!(standing(&j), "survived", "{fixed}\n{j}");
    let wall = j["trials"][0]["wallMs"].as_f64().unwrap();
    assert!(wall < 8000.0, "the stall was waited out: {wall} ms");
}

/// A program that never sends a request again: the fix turns boto3's
/// retries on, and a 503 SlowDown is survived.
#[test]
fn retries_turned_on_as_the_fix_says_survive_a_slowdown() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let never = "import boto3\nfrom botocore.config import Config\ns3 = boto3.client(\"s3\", config=Config(retries={\"total_max_attempts\": 1}))\nb = \"demo\"\n";
    let rest = "s3.put_object(Bucket=b, Key=\"k\", Body=b\"x\")\n";
    let j = run(
        t.path(),
        "retry",
        &format!("{never}{rest}"),
        &["--trial=slowdown"],
    );
    assert_eq!(standing(&j), "broke", "{j}");
    let fixed = format!("import boto3\n{}\nb = \"demo\"\n{rest}", fix(&j, "trial"));
    let j = run(t.path(), "retry", &fixed, &["--trial=slowdown"]);
    assert_eq!(standing(&j), "survived", "{fixed}\n{j}");
}

/// Keys deleted one by one: the fix deletes them a thousand a request, and
/// a key the store did not delete (in `Errors`, not raised) is not passed
/// over in silence.
#[test]
fn deletes_in_batches_as_the_fix_says_and_a_key_not_deleted_raises() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let put = "keys = [f\"tmp/{i}\" for i in range(40)]\nfor k in keys:\n    s3.put_object(Bucket=b, Key=k, Body=b\"x\")\n";
    let bad = format!("{PRELUDE}{put}for k in keys:\n    s3.delete_object(Bucket=b, Key=k)\n");
    let j = run(t.path(), "deletes", &bad, &[]);
    let code = fix(&j, "obs.deletes");
    let fixed = format!(
        "{PRELUDE}{put}{code}\nassert \"Contents\" not in s3.list_objects_v2(Bucket=b, Prefix=\"tmp/\")\n"
    );
    let j = run(t.path(), "deletes", &fixed, &[]);
    assert!(
        !kinds(&j).contains(&"\"obs.deletes\"".into()),
        "{fixed}\n{j}"
    );
    // the store's answer names a key it did not delete
    let indented: String = code.lines().map(|l| format!("    {l}\n")).collect();
    let stubbed = format!(
        "import boto3, sys\nfrom botocore.stub import Stubber\n\
         s3 = boto3.client(\"s3\", region_name=\"us-east-1\", aws_access_key_id=\"x\", aws_secret_access_key=\"x\")\n\
         stub = Stubber(s3)\n\
         stub.add_response(\"delete_objects\", {{\"Errors\": [{{\"Key\": \"a\", \"Code\": \"AccessDenied\", \"Message\": \"no\"}}]}})\n\
         stub.activate()\nb, keys = \"demo\", [\"a\", \"b\"]\ntry:\n{indented}except Exception as e:\n    print(\"raised\", e)\nelse:\n    sys.exit(\"a key not deleted was passed over\")\n"
    );
    let o = Command::new("python3")
        .args(["-c", &stubbed])
        .output()
        .unwrap();
    assert!(
        o.status.success() && String::from_utf8_lossy(&o.stdout).contains("raised"),
        "{stubbed}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A key polled every fifth of a second until its writer writes it: the fix
/// backs off, asks fewer times, and sees the key soon after it is there.
#[test]
fn a_poll_backs_off_as_the_fix_says_and_is_not_much_later() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let writer = "k = \"jobs/run-1/_SUCCESS\"\nthreading.Timer(1.5, lambda: s3.put_object(Bucket=b, Key=k, Body=b\"\")).start()\n";
    let bad = format!(
        "{PRELUDE}{writer}while True:\n    try:\n        s3.head_object(Bucket=b, Key=k)\n        break\n    except s3.exceptions.ClientError:\n        time.sleep(0.2)\n"
    );
    let j = run(t.path(), "poll", &bad, &[]);
    let before = j["run"]["programMs"].as_f64().unwrap();
    // (the program's own deadline, which the fix keeps: 39.0)
    let fixed = format!(
        "{PRELUDE}{writer}deadline = 30\n{}\n",
        fix(&j, "obs.polled")
    );
    let j = run(t.path(), "poll", &fixed, &[]);
    assert!(
        !kinds(&j).contains(&"\"obs.polled\"".into()),
        "{fixed}\n{j}"
    );
    let after = j["run"]["programMs"].as_f64().unwrap();
    assert!(
        after < before + 2500.0,
        "{after} ms, {before} ms before: the fix waits too long"
    );
}

/// `before`, `bad` and `after` run for real, then `before`, the fix of
/// `kind` and `after`, on a store `far` ms away: the finding is gone, `after`'s
/// own assertions hold of what is left in the store, and the requests are
/// said, before and after.
fn mended(kind: &str, far: &str, before: &str, bad: &str, after: &str) -> (Value, Value, String) {
    let t = tempfile::tempdir().unwrap();
    let far = ["--latency", far];
    let was = run(
        t.path(),
        "job",
        &format!("{PRELUDE}{before}{bad}{after}"),
        &far,
    );
    assert_eq!(was["run"]["exitCode"], 0, "{was}");
    let code = fix(&was, kind);
    let fixed = format!("{PRELUDE}{before}{code}\n{after}");
    let now = run(t.path(), "job", &fixed, &far);
    assert_eq!(now["run"]["exitCode"], 0, "{fixed}\n{now}");
    assert!(
        !kinds(&now).contains(&format!("\"{kind}\"")),
        "{fixed}\n{now}"
    );
    (was, now, code)
}

fn requests(j: &Value) -> u64 {
    j["summary"]["requests"].as_u64().unwrap()
}

/// What every program below ends with: each key of `want` holds its bytes.
const HELD: &str = "from concurrent.futures import ThreadPoolExecutor as Eight\nread = lambda k: s3.get_object(Bucket=b, Key=k)[\"Body\"].read()\nassert dict(zip(want, Eight(8).map(read, want))) == want\n";

/// A folder listed two keys a page: a page of a thousand, as the fix says,
/// answers the same keys.
#[test]
fn a_folder_is_listed_in_full_pages_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = "p = \"in/\"\nall = [f\"in/{i:03}\" for i in range(60)]\nfor k in all:\n    s3.put_object(Bucket=b, Key=k, Body=b\"x\")\n";
    let bad = "keys = []\nfor page in s3.get_paginator(\"list_objects_v2\").paginate(Bucket=b, Prefix=p, PaginationConfig={\"PageSize\": 2}):\n    keys += [o[\"Key\"] for o in page[\"Contents\"]]\n";
    let (was, now, _) = mended("obs.pages", "10", put, bad, "assert keys == all, keys\n");
    assert_eq!(requests(&was) - requests(&now), 29, "{now}");
}

/// Objects read whole to be written elsewhere: the store copies them, and
/// what is there is what was.
#[test]
fn a_copy_is_left_to_the_store_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = "want = {f\"dst/{i}\": bytes([i]) * 1_000_000 for i in range(8)}\nfor key, body in want.items():\n    s3.put_object(Bucket=b, Key=key.replace(\"dst\", \"src\"), Body=body)\n";
    let bad = "for key in want:\n    s3.put_object(Bucket=b, Key=key, Body=s3.get_object(Bucket=b, Key=key.replace(\"dst\", \"src\"))[\"Body\"].read())\n";
    let t = tempfile::tempdir().unwrap();
    let was = run(
        t.path(),
        "copies",
        &format!("{PRELUDE}{put}{bad}{HELD}"),
        &[],
    );
    let code: String = fix(&was, "obs.copied")
        .lines()
        .map(|l| format!("    {l}\n"))
        .collect();
    let fixed = format!(
        "{PRELUDE}{put}for key in want:\n    k = key.replace(\"dst\", \"src\")\n{code}{HELD}"
    );
    let now = run(t.path(), "copies", &fixed, &[]);
    assert_eq!(now["run"]["exitCode"], 0, "{fixed}\n{now}");
    assert!(!kinds(&now).contains(&"\"obs.copied\"".into()), "{now}");
    assert_eq!(requests(&was) - requests(&now), 8, "{now}");
}

/// Objects opened to learn their size and not read: a HEAD says it, and the
/// range beside it is the bytes asked for.
#[test]
fn a_size_is_asked_with_a_head_as_the_fix_says() {
    if !boto3() {
        return;
    }
    // (larger than what the sockets hold on a busy machine: what is in them was sent)
    let put = "sizes = {f\"in/{i}\": 16_000_000 + i for i in range(6)}\nfor k, n in sizes.items():\n    s3.put_object(Bucket=b, Key=k, Body=b\"y\" * n)\nstart, end = 10, 19\n";
    let bad = "for k, n in sizes.items():\n    assert s3.get_object(Bucket=b, Key=k)[\"ContentLength\"] == n\n";
    let t = tempfile::tempdir().unwrap();
    let was = run(t.path(), "size", &format!("{PRELUDE}{put}{bad}"), &[]);
    let code: String = fix(&was, "obs.unread")
        .lines()
        .map(|l| format!("    {l}\n"))
        .collect();
    let fixed = format!(
        "{PRELUDE}{put}for k, n in sizes.items():\n{code}    assert size == n and part == b\"y\" * 10\n"
    );
    let now = run(t.path(), "size", &fixed, &[]);
    assert_eq!(now["run"]["exitCode"], 0, "{fixed}\n{now}");
    assert!(!kinds(&now).contains(&"\"obs.unread\"".into()), "{now}");
}

/// The same bytes written again and again: the fix writes what differs, and
/// a write that does differ is made.
#[test]
fn the_same_bytes_are_written_once_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let round = |write: &str| {
        format!(
            "want = {{}}\nfor r in range(6):\n    for i in range(10):\n        key, body = f\"state/{{i}}\", bytes([i, r // 5]) * 50_000\n        want[key] = body\n        {write}\n"
        )
    };
    let bad = round("s3.put_object(Bucket=b, Key=key, Body=body)");
    let t = tempfile::tempdir().unwrap();
    let was = run(t.path(), "again", &format!("{PRELUDE}{bad}{HELD}"), &[]);
    let code = fix(&was, "obs.rewritten");
    let fixed = format!("{PRELUDE}{code}\n{}{HELD}", round("write(key, body)"));
    let now = run(t.path(), "again", &fixed, &[]);
    assert_eq!(now["run"]["exitCode"], 0, "{fixed}\n{now}");
    assert!(!kinds(&now).contains(&"\"obs.rewritten\"".into()), "{now}");
    // (the first round, and the last, whose bytes are others)
    assert_eq!(requests(&was) - requests(&now), 40, "{now}");
}

/// What replaces objects is written before they are deleted, and a marker
/// once what it speaks for is there: the fix's order leaves the same store.
#[test]
fn an_order_no_crash_falls_into_is_the_fixs() {
    if !boto3() {
        return;
    }
    let put = "keys = [f\"in/{i:02}\" for i in range(20)]\nfor k in keys:\n    s3.put_object(Bucket=b, Key=k, Body=k.encode() * 200)\nwant = bodies = {\"in/merged\": b\"\".join(s3.get_object(Bucket=b, Key=k)[\"Body\"].read() for k in keys)}\n";
    let bad = "s3.delete_objects(Bucket=b, Delete={\"Objects\": [{\"Key\": k} for k in keys]})\nfor key, body in bodies.items():\n    s3.put_object(Bucket=b, Key=key, Body=body)\n";
    let only = format!(
        "{HELD}assert [o[\"Key\"] for o in s3.list_objects_v2(Bucket=b, Prefix=\"in/\")[\"Contents\"]] == [\"in/merged\"]\n"
    );
    let (was, now, _) = mended("obs.deletedfirst", "5", put, bad, &only);
    assert_eq!(requests(&was), requests(&now), "{now}");
    let put = "prefix = \"out/\"\nwant = bodies = {f\"out/{i}\": bytes([i]) * 50_000 for i in range(16)}\n";
    let bad = "with Eight(4) as pool:\n    for key, body in bodies.items():\n        pool.submit(s3.put_object, Bucket=b, Key=key, Body=body)\n    s3.put_object(Bucket=b, Key=\"out/_SUCCESS\", Body=b\"\")\n";
    let bad = format!("from concurrent.futures import ThreadPoolExecutor as Eight\n{bad}");
    let there = format!("{HELD}s3.head_object(Bucket=b, Key=\"out/_SUCCESS\")\n");
    let (was, now, _) = mended("obs.earlymarker", "5", put, &bad, &there);
    assert_eq!(requests(&was), requests(&now), "{now}");
}

/// An object replaced again and again while it is read in ranges: read as
/// the fix says, each reading is of one version.
#[test]
fn an_object_replaced_as_it_is_read_is_of_one_version_with_the_fix() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    // (replaced by the program itself once a range of it was answered, so that
    // each replacement comes midway: a second thread's may come between readings)
    let program = |read: &str, held: &str| {
        format!(
            r#"{PRELUDE}size, chunk = 2 << 20, 512 << 10
key = "prices.bin"
def publish(n):
    s3.put_object(Bucket=b, Key=key, Body=bytes([n]) * size)
publish(0)
got = []
def replace(**_):
    got.append(1)
    if len(got) in (2, 12, 22):
        publish(len(got))
s3.meta.events.register("after-call.s3.GetObject", replace)
{read}
for _ in range(10):
    whole = read_whole(key, chunk)
    assert len(whole) == size
    {held}
assert len(got) > 22
"#
        )
    };
    let bad = "def read_whole(key, chunk):\n    return b\"\".join(s3.get_object(Bucket=b, Key=key, Range=f\"bytes={at}-{at + chunk - 1}\")[\"Body\"].read() for at in range(0, size, chunk))";
    let was = run(
        t.path(),
        "mixed",
        &program(bad, "pass"),
        &["--latency", "15"],
    );
    let code = fix(&was, "obs.mixedread");
    let fixed = program(&code, "assert len(set(whole)) == 1");
    let now = run(t.path(), "mixed", &fixed, &["--latency", "15"]);
    assert_eq!(now["run"]["exitCode"], 0, "{fixed}\n{now}");
    assert!(!kinds(&now).contains(&"\"obs.mixedread\"".into()), "{now}");
}

/// A prefix with its slash takes its own folder alone.
#[test]
fn a_prefix_with_its_slash_takes_its_own_folder_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = "p = \"tmp/job-1\"\nfor j in (1, 2, 10):\n    for i in range(6):\n        s3.put_object(Bucket=b, Key=f\"tmp/job-{j}/{i}\", Body=b\"x\")\n";
    let bad = "keys = [o[\"Key\"] for o in s3.list_objects_v2(Bucket=b, Prefix=p)[\"Contents\"]]\n";
    let clean = "s3.delete_objects(Bucket=b, Delete={\"Objects\": [{\"Key\": k} for k in keys]})\nleft = s3.list_objects_v2(Bucket=b, Prefix=\"tmp/\")[\"KeyCount\"]\nassert left == (12 if p.endswith(\"/\") else 6), left\n";
    mended("obs.siblings", "5", put, bad, clean);
}

/// A listing is gone through to its last page.
#[test]
fn a_listing_is_gone_through_to_its_last_page_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = "from concurrent.futures import ThreadPoolExecutor\np = \"in/\"\nlist(ThreadPoolExecutor(16).map(lambda i: s3.put_object(Bucket=b, Key=f\"in/{i:04}\", Body=b\"x\"), range(1040)))\n";
    let bad = "keys = [o[\"Key\"] for o in s3.list_objects_v2(Bucket=b, Prefix=p)[\"Contents\"]]\n";
    let sum = "for k in keys[-60:]:\n    s3.get_object(Bucket=b, Key=k)[\"Body\"].read()\nprint(len(keys))\n";
    let (was, now, _) = mended("obs.firstpage", "1", put, bad, sum);
    assert_eq!(requests(&now) - requests(&was), 1, "{now}");
}

/// What a listing says of each object needs no HEAD.
#[test]
fn what_a_listing_says_is_not_asked_again_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = "p = \"in/\"\nfor i in range(30):\n    s3.put_object(Bucket=b, Key=f\"in/{i:02}\", Body=b\"x\" * i)\n";
    let bad = "found = {}\nfor o in s3.list_objects_v2(Bucket=b, Prefix=p)[\"Contents\"]:\n    h = s3.head_object(Bucket=b, Key=o[\"Key\"])\n    found[o[\"Key\"]] = h[\"ContentLength\"], h[\"LastModified\"], h[\"ETag\"]\n";
    let said = "assert [n for n, _, _ in found.values()] == list(range(30))\n";
    let (was, now, _) = mended("obs.headlisted", "5", put, bad, said);
    assert_eq!(requests(&was) - requests(&now), 30, "{now}");
}

/// What was done is remembered, not the last key: a file that comes late is
/// found wherever its name sorts (47.0).
#[test]
fn a_file_that_comes_late_is_found_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = r#"p = "in/"
def arrive(names):
    for n in names:
        s3.put_object(Bucket=b, Key=p + n, Body=b"x")
arrive(["08-a", "08-b", "09-a"])
keys = [o["Key"] for o in s3.list_objects_v2(Bucket=b, Prefix=p)["Contents"]]
arrive(["08-c", "08-d", "10-a"])
"#;
    let bad = "new = [o[\"Key\"] for o in s3.list_objects_v2(Bucket=b, Prefix=p, StartAfter=keys[-1])[\"Contents\"]]\n";
    let after = r#"for k in new:
    s3.get_object(Bucket=b, Key=k)["Body"].read()
if "done" in globals():
    assert sorted(new) == ["in/08-c", "in/08-d", "in/10-a"], new
"#;
    mended("obs.latekeys", "5", put, bad, after);
}

/// What a longer write before left is deleted once the new parts are there.
#[test]
fn what_a_longer_write_left_is_gone_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = r#"prefix = "t/day=1/"
for i in range(9):
    s3.put_object(Bucket=b, Key=f"{prefix}part-{i:03}", Body=b"old")
bodies = {f"{prefix}part-{i:03}": b"new" for i in range(5)}
"#;
    let bad = "for k, v in bodies.items():\n    s3.put_object(Bucket=b, Key=k, Body=v)\n";
    let after = r#"there = [o["Key"] for o in s3.list_objects_v2(Bucket=b, Prefix=prefix)["Contents"]]
read = {s3.get_object(Bucket=b, Key=k)["Body"].read() for k in there}
if "left" in globals():
    assert (len(there), read) == (5, {b"new"}), there
"#;
    mended("obs.leftover", "5", put, bad, after);
}

/// A copy onto itself that changes one thing keeps the rest.
#[test]
fn a_copy_that_replaces_keeps_what_the_object_had_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = r#"k = "site/a.css"
s3.put_object(Bucket=b, Key=k, Body=b"x", ContentType="text/css", ContentEncoding="gzip", Metadata={"by": "kim"})
"#;
    let bad = "s3.copy_object(Bucket=b, Key=k, CopySource={\"Bucket\": b, \"Key\": k}, MetadataDirective=\"REPLACE\", CacheControl=\"max-age=60\")\n";
    let after = r#"h = s3.head_object(Bucket=b, Key=k)
if "kept" in globals():
    assert (h["ContentType"], h["ContentEncoding"], h["Metadata"]) == ("text/css", "gzip", {"by": "kim"}), h
    assert h["CacheControl"] == "max-age=31536000", h
"#;
    mended("obs.metalost", "5", put, bad, after);
}

/// Small objects go to STANDARD.
#[test]
fn small_objects_leave_the_cold_class_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = "bodies = {f\"cold/{i:02}\": b\"x\" * 900 for i in range(12)}\n";
    let bad = "for k, v in bodies.items():\n    s3.put_object(Bucket=b, Key=k, Body=v, StorageClass=\"STANDARD_IA\")\n";
    let after = "for k, v in bodies.items():\n    assert s3.get_object(Bucket=b, Key=k)[\"Body\"].read() == v\n";
    mended("obs.coldsmall", "5", put, bad, after);
}

/// A chunk filled a step at a time is read once and written once, and holds
/// the same.
#[test]
fn a_chunk_is_written_once_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let put = r#"step = 16 << 10
keys = ["a.zarr/c/0"]
s3.put_object(Bucket=b, Key=keys[0], Body=bytes(12 * step))
def fill(data, n):
    return data[:n * step] + b"1" * step + data[(n + 1) * step:]
def changed(data):
    for n in range(12):
        data = fill(data, n)
    return data
"#;
    let bad = r#"for n in range(12):
    data = s3.get_object(Bucket=b, Key=keys[0])["Body"].read()
    s3.put_object(Bucket=b, Key=keys[0], Body=fill(data, n))
"#;
    let after =
        "assert s3.get_object(Bucket=b, Key=keys[0])[\"Body\"].read() == b\"1\" * 12 * step\n";
    let (was, now, _) = mended("obs.piecemeal", "20", put, bad, after);
    assert_eq!(requests(&was) - requests(&now), 22, "{now}");
}

/// A log written whole for each line: written as the fix says, it reads the
/// same, and each byte went up once.
#[test]
fn a_log_that_grows_sends_each_line_once_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let lines = "lines = [bytes([65 + i % 26]) * 40_000 for i in range(30)]\n";
    let bad = format!(
        "{PRELUDE}{lines}log = b\"\"\nfor l in lines:\n    log += l\n    s3.put_object(Bucket=b, Key=\"run.log\", Body=log)\n"
    );
    let was = run(t.path(), "log", &bad, &[]);
    let code = fix(&was, "obs.growing");
    let fixed = format!(
        "{PRELUDE}{lines}{code}\nfor l in lines:\n    append(\"run/\", l)\nassert read_all(\"run/\") == b\"\".join(lines)\n"
    );
    let now = run(t.path(), "log", &fixed, &[]);
    assert_eq!(now["run"]["exitCode"], 0, "{fixed}\n{now}");
    assert!(!kinds(&now).contains(&"\"obs.growing\"".into()), "{now}");
}

/// Keys written round after round with other bytes each time: eight at once
/// within a round leave each key's last write standing, five times over.
#[test]
fn keys_written_in_rounds_keep_their_last_write_as_the_fix_says() {
    if !boto3() {
        return;
    }
    let made = "written = [{f\"state/{i}\": bytes([r, i]) * 50_000 for i in range(10)} for r in range(6)]\nwant = written[-1]\n";
    let bad = "for bodies in written:\n    for k, body in bodies.items():\n        s3.put_object(Bucket=b, Key=k, Body=body)\n";
    let (was, now, code) = mended("obs.serial", "10", made, bad, HELD);
    assert!(code.contains("a round at a time"), "{code}");
    assert_eq!(requests(&was), requests(&now), "{now}");
}

/// A file's parts sent one after another by boto3's transfer: the fix is
/// the transfer's own setting, and the object is the file.
#[test]
fn a_transfers_parts_go_at_once_as_the_fix_says() {
    if !boto3() {
        return;
    }
    // (an older boto3 does not say which requests are a transfer's; CI's
    // record job runs this with the newest)
    let says = "import boto3; assert [int(n) for n in boto3.__version__.split('.')[:2]] >= [1, 38]";
    let says = Command::new("python3").args(["-c", says]).status().unwrap();
    if !says.success() {
        assert!(std::env::var_os("SONDE_BOTO3").is_none(), "an old boto3");
        eprintln!("skipped: this boto3 does not say what its transfers send");
        return;
    }
    let made = "from boto3.s3.transfer import TransferConfig\npath, k = \"big.bin\", \"big\"\ndata = os.urandom(60 << 20)\nopen(path, \"wb\").write(data)\n";
    let bad = "s3.upload_file(path, b, k, Config=TransferConfig(multipart_threshold=5 << 20, multipart_chunksize=5 << 20, max_concurrency=1, use_threads=False))\n";
    let after = "assert s3.get_object(Bucket=b, Key=k)[\"Body\"].read() == data\n";
    let (_, _, code) = mended("obs.serial", "40", made, bad, after);
    assert!(code.contains("TransferConfig"), "{code}");
}

/// A Python with aiobotocore (`SONDE_AIOBOTOCORE`; it holds botocore back,
/// so CI's is one of its own), or none: skipped.
fn aio() -> Option<String> {
    let set = std::env::var("SONDE_AIOBOTOCORE").ok();
    let python = set.clone().unwrap_or("python3".into());
    let there = Command::new(&python)
        .args(["-c", "import aiobotocore"])
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(there || set.is_none(), "no aiobotocore in {python}");
    if !there {
        eprintln!("skipped: no python3 with aiobotocore here");
    }
    there.then_some(python)
}

/// `body` in an asyncio program whose client is `s3`.
fn awaited(body: &str) -> String {
    let body: String = body.lines().map(|l| format!("        {l}\n")).collect();
    format!(
        "import asyncio\nfrom aiobotocore.session import get_session\nb = \"demo\"\nkeys = [f\"a/{{i}}\" for i in range(40)]\nbodies = {{k: k.encode() * 9000 for k in keys}}\nasync def main():\n    async with get_session().create_client(\"s3\") as s3:\n{body}asyncio.run(main())\n"
    )
}

/// aiobotocore's client is awaited: its fix is asyncio's, and runs.
#[test]
fn an_asyncio_program_gets_a_fix_it_can_run() {
    let Some(python) = aio() else { return };
    let write = "for k in keys:\n    await s3.put_object(Bucket=b, Key=k, Body=bodies[k])\n";
    let read = "results = []\nfor k in keys:\n    obj = await s3.get_object(Bucket=b, Key=k)\n    results.append(await obj[\"Body\"].read())\n";
    let held = "assert results == [bodies[k] for k in keys]\n";
    let t = tempfile::tempdir().unwrap();
    let go = |body: &str| {
        run_by(
            &python,
            t.path(),
            "aio",
            &awaited(body),
            &["--latency", "10"],
        )
    };
    let was = go(&format!("{write}{read}{held}"));
    let codes: Vec<&str> = was["diagnoses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["kind"] == "obs.serial")
        .filter_map(|d| d["members"][0]["fix"]["code"].as_str())
        .collect();
    assert_eq!(codes.len(), 2, "{was}");
    // (what it writes, then what it reads: whichever is said first)
    let of = |what: &str| *codes.iter().find(|c| c.contains(what)).unwrap();
    let fixed = format!("{}\n{}\n{held}", of("put_object"), of("get_object"));
    let now = go(&fixed);
    assert_eq!(now["run"]["exitCode"], 0, "{fixed}\n{now}");
    assert!(!kinds(&now).contains(&"\"obs.serial\"".into()), "{now}");
    assert_eq!(requests(&was), requests(&now), "{now}");
}

/// … and a body cut short is read to its end by asyncio's fix too.
#[test]
fn an_asyncio_body_cut_short_is_read_to_its_end_by_the_fix() {
    let Some(python) = aio() else { return };
    let t = tempfile::tempdir().unwrap();
    let go = |body: &str| {
        let cut = ["--trial=cut-body"];
        run_by(&python, t.path(), "aiocut", &awaited(body), &cut)
    };
    let put = "import os\nk, data = \"fx/big\", os.urandom(256 * 1024)\nawait s3.put_object(Bucket=b, Key=k, Body=data)\n";
    let bad = "obj = await s3.get_object(Bucket=b, Key=k)\nbody = await obj[\"Body\"].read()\n";
    let j = go(&format!("{put}{bad}assert body == data\n"));
    assert_eq!(standing(&j), "broke", "{j}");
    let fixed = format!("{put}{}\nassert body == data\n", fix(&j, "trial"));
    let j = go(&fixed);
    assert_eq!(standing(&j), "survived", "{fixed}\n{j}");
}

/// A client made for each request: the time that takes is said as its own
/// (46.1), and a program that makes one has little of it.
#[test]
fn the_time_making_clients_takes_is_said() {
    if !boto3() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let ms = |name: &str, program: &str| {
        let j = run(t.path(), name, &format!("{PRELUDE}{program}"), &[]);
        assert_eq!(j["run"]["exitCode"], 0, "{j}");
        j["why"]["whole"]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["state"] == "client")
            .map_or(0.0, |p| p["ms"].as_f64().unwrap())
    };
    let one = ms(
        "one",
        "for i in range(15):\n    s3.put_object(Bucket=b, Key=f\"k/{i}\", Body=b\"x\")\n",
    );
    let each = ms(
        "each",
        "for i in range(15):\n    boto3.session.Session().client(\"s3\").put_object(Bucket=b, Key=f\"k/{i}\", Body=b\"x\")\n",
    );
    assert!(each > one * 4.0 && each > 100.0, "one {one}, each {each}");
}
