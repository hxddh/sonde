//! The CLI's contract: what each command prints on stdout, in which
//! format, and the exit codes docs/cli.md promises.

use std::path::Path;
use std::process::{Command, Output};

fn sonde(dirs: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(args)
        .env("SONDE_CONFIG_DIR", dirs.join("config"))
        .env("SONDE_DATA_DIR", dirs.join("data"))
        .no_aws(dirs)
        .output()
        .unwrap()
}

/// A sonde.toml whose `[check]` holds `lines`, for `--config` (36.0: the
/// budget and the tolerance are sonde.toml's alone, no flag).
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

/// No AWS configuration of the machine's: no credentials in the
/// environment, no `~/.aws` files, no instance role.
trait NoAws {
    fn no_aws(&mut self, dirs: &Path) -> &mut Self;
}

impl NoAws for Command {
    fn no_aws(&mut self, dirs: &Path) -> &mut Self {
        for k in [
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "AWS_PROFILE",
            "AWS_REGION",
            "AWS_DEFAULT_REGION",
            "AWS_ENDPOINT_URL",
            "AWS_ENDPOINT_URL_S3",
            "AWS_WEB_IDENTITY_TOKEN_FILE",
            "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
            "AWS_CONTAINER_CREDENTIALS_FULL_URI",
        ] {
            self.env_remove(k);
        }
        // and sonde on PATH, as installed: a command sonde prints runs
        // `sonde` (not on PATH, it names this binary by its path)
        let bin = Path::new(env!("CARGO_BIN_EXE_sonde")).parent().unwrap();
        let path = std::env::join_paths(std::iter::once(bin.to_path_buf()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))
        .unwrap();
        self.env("AWS_CONFIG_FILE", dirs.join("aws-config"))
            .env("AWS_SHARED_CREDENTIALS_FILE", dirs.join("aws-credentials"))
            .env("AWS_EC2_METADATA_DISABLED", "true")
            .env("PATH", path)
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// `sonde` alone says where to start, in three lines: the tour, a real
/// run, where to read more.
#[test]
fn sonde_alone_prints_where_to_start() {
    let t = tempfile::tempdir().unwrap();
    let o = sonde(t.path(), &[]);
    assert_eq!(o.status.code(), Some(0));
    let lines: Vec<String> = stdout(&o).lines().map(String::from).collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].starts_with("sonde run --demo "));
    assert!(lines[1].starts_with("sonde run -- <your command> "));
    assert!(lines[2].contains("docs"));
}

#[test]
fn a_mistake_in_the_command_is_a_usage_error_and_help_is_not() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(
        sonde(t.path(), &["no-such-command"]).status.code(),
        Some(64)
    );
    assert_eq!(
        sonde(t.path(), &["check", "--max-requests", "5"])
            .status
            .code(),
        Some(64)
    );
    let help = sonde(t.path(), &["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).contains("Usage"));
    // the usage of a missing argument names what is required, not the
    // directories the environment gives (20.0 named them as required)
    let missing = sonde(t.path(), &["bucket", "size"]);
    assert_eq!(missing.status.code(), Some(64));
    assert!(
        stderr(&missing).contains("Usage: sonde bucket size --bucket <BUCKET>\n"),
        "{}",
        stderr(&missing)
    );
}

#[test]
fn completions_and_man_pages_are_written_and_never_listed() {
    let t = tempfile::tempdir().unwrap();
    for (shell, says) in [
        ("bash", "_sonde()"),
        ("zsh", "#compdef sonde"),
        ("fish", "complete -c sonde"),
        ("powershell", "Register-ArgumentCompleter"),
    ] {
        let o = sonde(t.path(), &["completions", shell]);
        assert_eq!(o.status.code(), Some(0), "{shell}");
        let text = stdout(&o);
        assert!(text.contains(says), "{shell}: {text}");
        assert!(text.contains("replay"), "{shell}");
        // neither generator is a command they complete
        for word in [
            "'completions'",
            "\"completions\"",
            " completions ",
            "'man'",
            " man ",
        ] {
            assert!(!text.contains(word), "{shell} completes {word}");
        }
    }
    assert_eq!(
        sonde(t.path(), &["completions", "tcsh"]).status.code(),
        Some(64)
    );
    let man = t.path().join("man/man1");
    let o = sonde(t.path(), &["man", man.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0));
    let page = std::fs::read_to_string(man.join("sonde.1")).unwrap();
    assert!(page.starts_with(".ie \\n(.g .ds Aq"), "{page}");
    assert!(page.contains("sonde\\-run(1)"), "{page}");
    assert!(man.join("sonde-run.1").exists() && man.join("sonde-endpoints-test.1").exists());
    assert!(!man.join("sonde-man.1").exists() && !man.join("sonde-completions.1").exists());
    // neither is a command the help lists
    let help = stdout(&sonde(t.path(), &["--help"]));
    assert!(
        !help.contains("completions") && !help.contains("  man "),
        "{help}"
    );
}

#[test]
fn help_lists_the_commands_by_what_they_are_for() {
    let t = tempfile::tempdir().unwrap();
    let help = stdout(&sonde(t.path(), &["--help"]));
    let at = |what: &str| {
        help.find(what)
            .unwrap_or_else(|| panic!("no {what:?} in:\n{help}"))
    };
    // each heading, then its commands, each with its own line
    for (heading, first, last) in [
        ("Record:", "\n  run ", "\n  import "),
        ("Read a run:", "\n  runs ", "\n  share "),
        ("Buckets:", "\n  bucket ", "\n  endpoints "),
    ] {
        assert!(at(heading) < at(first) && at(first) < at(last), "{help}");
    }
    assert!(at("\n  import ") < at("Read a run:"), "{help}");
    assert!(
        help.contains("run        Run a command with its S3 requests recorded"),
        "{help}"
    );
    assert!(
        at("Options:") < at("--config-dir") && at("--config-dir") < at("--version"),
        "{help}"
    );
    // what sonde is now, not what it was before it recorded anything
    assert!(
        help.starts_with("See what your software does to S3"),
        "{help}"
    );
    // a command's own help is clap's, as before
    let run = stdout(&sonde(t.path(), &["run", "--help"]));
    assert!(run.contains("Usage: sonde run"), "{run}");
    // (no flag named that is gone: `--again` went in 31.0)
    assert!(!run.contains("--again"), "{run}");
}

#[test]
fn the_demo_records_a_run_that_every_command_reads() {
    let t = tempfile::tempdir().unwrap();
    let demo = sonde(t.path(), &["run", "--demo"]);
    assert_eq!(
        demo.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&demo.stderr)
    );
    // the whole loop on stdout: a finding, its line of code, its fix, and
    // the job fixed, measured against the prediction
    let out = stdout(&demo);
    for said in [
        "checked with HEAD and then read with GET",
        "    at export.py:18 read_reports (3 requests)",
        "    fix for boto3:",
        "The same job with that fix",
    ] {
        assert!(out.contains(said), "no {said:?} in {out}");
    }
    // the tour's last word is the user's own program
    assert!(
        out.lines()
            .last()
            .unwrap()
            .starts_with("next: `sonde run -e demo -- <command>`"),
        "{out}"
    );
    let last = out.lines().rev().nth(1).unwrap();
    // its own requests saved, and the time its plan said it saves
    assert!(
        last.starts_with("  ✓ fixed")
            && last.contains(" fewer requests (")
            && last.ends_with(" attributed)"),
        "{out}"
    );
    // and the requests the fix took away took about the time predicted,
    // while those it kept took about as long as before (31.0 played the job
    // on fixed beats: 300 ms saved where 63 were predicted). Each request's
    // own time, kind by kind: the run's waiting moves with the runner (a
    // macOS runner's 19 ms saved where 65 were predicted, all noise)
    let ms = |t: &str| -> f64 {
        let (n, unit) = t.trim().split_once(' ').unwrap();
        let n: f64 = n.parse().unwrap();
        if unit.starts_with("ms") {
            n
        } else {
            n * 1000.0
        }
    };
    let predicted = ms(last
        .rsplit(" fewer requests (")
        .next()
        .unwrap()
        .trim_end_matches(" attributed)"));
    let by_kind = |run: &str| -> std::collections::BTreeMap<String, (usize, f64)> {
        let o = sonde(t.path(), &["show", run, "--requests", "-f", "json"]);
        let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        let mut kinds = std::collections::BTreeMap::new();
        for r in j["requests"].as_array().unwrap() {
            let k: &mut (usize, f64) = kinds
                .entry(r["kind"].as_str().unwrap().to_string())
                .or_default();
            k.0 += 1;
            k.1 += r["latencyMs"].as_f64().unwrap();
        }
        kinds
    };
    let runs = tour_runs(t.path());
    let (after, before) = (by_kind(&runs[0]), by_kind(&runs[1]));
    let (mut removed, mut was, mut now) = (0.0, 0.0, 0.0);
    for (kind, &(n, took)) in &before {
        let (m, kept) = after.get(kind).copied().unwrap_or_default();
        if m < n {
            removed += took / n as f64 * (n - m) as f64;
        } else {
            (was, now) = (was + took, now + kept);
        }
    }
    assert!(
        now > was * 0.5 && now < was * 2.0,
        "the kinds kept: {was} ms before, {now} ms after: {out}"
    );
    assert!(
        removed > predicted * 0.5 && removed < predicted * 2.0,
        "removed {removed} ms, predicted {predicted} ms: {out}"
    );
    // the job it names is there, the line it names holds the HEAD
    let job = std::fs::read_to_string(t.path().join("data/tour/export.py")).unwrap();
    assert!(
        job.lines().nth(17).unwrap().contains("s3.head_object"),
        "{job}"
    );

    // the newest run is the fixed one: no finding left
    let json = sonde(t.path(), &["show", "--requests", "-f", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(v["requests"].as_array().unwrap().len(), 9);
    assert!(v["diagnoses"].as_array().unwrap().is_empty(), "{v}");

    let table = stdout(&sonde(t.path(), &["runs"]));
    assert!(
        table.starts_with("run   ") && table.contains("recorded") && table.contains("trials"),
        "{table}"
    );
    let rows = runs_json(t.path());
    assert_eq!(rows.len(), 2, "{rows:?}");
    let name = rows[0]["name"].as_str().unwrap().to_string();
    assert!(
        rows[1]["name"].as_str().unwrap().contains("-tour.sonde"),
        "the first run"
    );

    // a run by its name alone
    let by_name = sonde(t.path(), &["show", name.trim_end_matches(".sonde")]);
    assert_eq!(by_name.status.code(), Some(0));
    assert!(stdout(&by_name).contains("9 requests"));

    // the same run against itself: no change
    let path = t.path().join("data/runs").join(&name);
    let p = path.to_str().unwrap();
    let same = stdout(&sonde(t.path(), &["show", p, "--since", p]));
    let block = &same[same.find("\nsince ").unwrap_or_else(|| panic!("{same}"))..];
    assert!(
        block.contains("requests 9 (no change) · waiting"),
        "{block}"
    );
    // (no "0%" change said; "within 10% and 50 ms" is the room, said once)
    assert!(
        !block.contains(" 0%") && !block.contains("(0%") && !block.contains("-0%"),
        "{block}"
    );
}

#[test]
fn the_demo_reads_as_operations_not_as_a_list_of_requests() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    let first = tour_first(t.path());
    let out = stdout(&sonde(t.path(), &["show", &first, "--all"]));
    // what sonde reads from requests: the lookups are an operation, not four
    // lines. The job is played in real time, and lookups are one burst while
    // no more than a quarter of a second apart (`episode::BURST`), three or
    // more of them: a runner that stalls between two reads them in the
    // stretches its stalls leave (a Windows runner read `3 lookups`, a stall
    // between the first and the second). The burst's rule is held on times of
    // its own in `crates/analysis`; here, that the demo reads as its times say.
    let mut bursts: Vec<usize> = Vec::new();
    let mut last: Option<chrono::DateTime<chrono::Utc>> = None;
    let file = t.path().join("data/runs").join(format!("{first}.sonde"));
    let text = std::io::read_to_string(flate2::read::MultiGzDecoder::new(
        std::fs::File::open(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display())),
    ))
    .unwrap();
    for line in text.lines().skip(1) {
        let r: serde_json::Value = serde_json::from_str(line).unwrap();
        let lookup = r["method"] == "HEAD"
            && r["status"] == 404
            && r["key"].as_str().is_some_and(|k| k.starts_with("tour/"));
        if !lookup {
            continue;
        }
        let time: chrono::DateTime<chrono::Utc> = r["time"].as_str().unwrap().parse().unwrap();
        match last {
            Some(l) if (time - l).num_milliseconds() <= 250 => *bursts.last_mut().unwrap() += 1,
            _ => bursts.push(1),
        }
        last = Some(time);
    }
    assert_eq!(bursts.iter().sum::<usize>(), 4, "four lookups in {text}");
    let grouped: Vec<usize> = bursts.iter().copied().filter(|n| *n >= 3).collect();
    for n in &grouped {
        let said = format!("{n} lookups in demo/tour/, none found");
        assert!(
            out.contains(&said),
            "no {said:?} (bursts {bursts:?}) in:\n{out}"
        );
    }
    if grouped.is_empty() {
        assert!(
            !out.contains("lookups in demo/tour/"),
            "bursts {bursts:?}:\n{out}"
        );
    }
    // 12 requests, each burst one operation
    let operations = 12 - grouped.iter().map(|n| n - 1).sum::<usize>();
    let said = format!("12 requests ({operations} operations) from boto3 1.35");
    assert!(
        out.contains(&said),
        "no {said:?} (bursts {bursts:?}) in:\n{out}"
    );
    for line in [
        // the costs of a few requests are under a cent: their shares, in the table
        "cost",
        "3 objects under demo/reports/ were checked with HEAD and then read with GET",
    ] {
        assert!(out.contains(line), "no {line:?} in:\n{out}");
    }
}

#[test]
fn a_probe_run_named_on_the_command_line_is_not_held_to_read_only_mode() {
    let t = tempfile::tempdir().unwrap();
    // read-only is the default; the run starts (and fails here on the connection, not refused)
    let args = [
        "--url",
        "http://127.0.0.1:9",
        "endpoints",
        "test",
        "adhoc",
        "--probes",
        "scratch",
    ];
    let o = sonde(t.path(), &args);
    assert_ne!(o.status.code(), Some(77), "{}", stderr(&o));
    assert_ne!(o.status.code(), Some(64), "{}", stderr(&o));
}

#[test]
fn check_holds_a_run_to_its_programs_baseline() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    // no baseline yet, and nothing else to hold the run to: nothing is
    // checked, a mistake as with `--baseline none`, said with the program
    // it is of (37.0: it passed, and a regression in CI's new data folder
    // with it)
    let first = sonde(t.path(), &["check", "--baseline", "auto"]);
    let err = String::from_utf8_lossy(&first.stderr).into_owned();
    assert_eq!(first.status.code(), Some(64), "{err}");
    assert!(err.contains("no baseline yet for program `"), "{err}");
    assert!(err.contains("nothing checked"), "{err}");
    assert_eq!(
        sonde(
            t.path(),
            &["check", "--baseline", "none", "--config", &budget("")]
        )
        .status
        .code(),
        Some(64)
    );
    // with a budget, the budget is what decides
    let over = sonde(
        t.path(),
        &[
            "check",
            "--baseline",
            "auto",
            "--config",
            &budget("max-requests = 1"),
        ],
    );
    assert_eq!(over.status.code(), Some(1));
    assert!(
        stdout(&over).contains("over budget (no baseline yet)"),
        "{}",
        stdout(&over)
    );
    // said in every format: a comment, an annotation, a field
    let within = budget("max-requests = 100000");
    let md = sonde(
        t.path(),
        &[
            "check",
            "--baseline",
            "auto",
            "-f",
            "markdown",
            "--config",
            &within,
        ],
    );
    assert_eq!(md.status.code(), Some(0));
    assert!(
        stdout(&md).contains("> ⚠️ no baseline yet for program"),
        "{}",
        stdout(&md)
    );
    let gh = sonde(
        t.path(),
        &[
            "check",
            "--baseline",
            "auto",
            "-f",
            "github",
            "--config",
            &within,
        ],
    );
    assert_eq!(gh.status.code(), Some(0));
    assert!(
        stdout(&gh).starts_with("::warning title=sonde check::no baseline yet"),
        "{}",
        stdout(&gh)
    );
    let json = sonde(
        t.path(),
        &[
            "check",
            "--baseline",
            "auto",
            "-f",
            "json",
            "--config",
            &within,
        ],
    );
    let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert!(v["noBaseline"].is_string(), "{v}");
    assert!(v["since"].is_null() && v["reason"].is_null(), "{v}");
    // nothing at all to hold it to is still a mistake in the command
    assert_eq!(sonde(t.path(), &["check"]).status.code(), Some(64));
    let set = sonde(
        t.path(),
        &[
            "check",
            "--set-baseline",
            "--config",
            &budget("max-requests = 100"),
        ],
    );
    assert_eq!(
        set.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    assert!(!sonde_analysis::program::baselines(&t.path().join("data/runs")).is_empty());
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    // the mechanism, not this machine's timing: two runs of the demo may differ by more than 10% in waiting
    let c = sonde(
        t.path(),
        &[
            "check",
            "--baseline",
            "auto",
            "--config",
            &budget("tolerance = 200.0"),
            "-f",
            "json",
        ],
    );
    let v: serde_json::Value = serde_json::from_slice(&c.stdout).unwrap();
    assert_eq!(c.status.code(), Some(0), "{v}");
    // its figures rounded as `show -f json` rounds them (31.0: a cost of
    // 0.00017760000000000052)
    rounded_as_show(&v, "");
    assert!(
        v["check"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["against"] == "baseline")
    );
    // over a budget is exit 1
    assert_eq!(
        sonde(
            t.path(),
            &["check", "--config", &budget("max-requests = 5")]
        )
        .status
        .code(),
        Some(1)
    );
    // the baseline survives pruning
    let pruned = sonde(t.path(), &["runs", "prune", "--keep", "0", "--yes"]);
    assert_eq!(pruned.status.code(), Some(0), "{}", stderr(&pruned));
    assert_eq!(runs_json(t.path()).len(), 1);
}

/// 38.0's `bucket` wrote in a style of its own: `Why so big:`, `•`,
/// `Lifecycle: The bucket …`, and `100000` in its tables.
#[test]
fn bucket_writes_as_run_and_show_do() {
    let t = tempfile::tempdir().unwrap();
    let o = sonde(
        t.path(),
        &["bucket", "size", "-e", "demo", "-b", "demo-large"],
    );
    let said = stdout(&o);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(said.contains("current             100,000"), "{said}");
    assert!(said.contains("\nwhy so big:\n  · "), "{said}");
    let o = sonde(t.path(), &["bucket", "uploads", "-e", "demo", "-b", "demo"]);
    assert!(
        stdout(&o).contains("\nlifecycle: the bucket has no"),
        "{}",
        stdout(&o)
    );
}

/// 38.0: a pruned run's command as typed (a secret perhaps) stayed in
/// `.commands.jsonl` until the next `sonde runs`.
#[test]
fn prune_lets_go_of_a_deleted_runs_typed_command() {
    let t = tempfile::tempdir().unwrap();
    let o = sonde(
        t.path(),
        &["run", "-e", "demo", "--", "true", "--password=hunter2"],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let kept = t.path().join("data/runs/.commands.jsonl");
    assert!(std::fs::read_to_string(&kept).unwrap().contains("hunter2"));
    let o = sonde(t.path(), &["runs", "prune", "--keep", "0", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(
        !std::fs::read_to_string(&kept)
            .unwrap_or_default()
            .contains("hunter2")
    );
}

/// Every fraction in `v` as `show -f json` writes it: a time (`…Ms`, `ms`)
/// to a tenth of a millisecond, any other figure to 6 significant digits.
fn rounded_as_show(v: &serde_json::Value, key: &str) {
    match v {
        serde_json::Value::Object(m) => m.iter().for_each(|(k, x)| rounded_as_show(x, k)),
        serde_json::Value::Array(a) => a.iter().for_each(|x| rounded_as_show(x, key)),
        serde_json::Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().unwrap();
            let r = if key.ends_with("Ms") || key == "ms" {
                (f * 10.0).round() / 10.0
            } else {
                format!("{f:.5e}").parse().unwrap()
            };
            assert_eq!(f, r, "{key}: {f}");
        }
        _ => {}
    }
}

#[test]
fn show_by_splits_the_operations_table_and_names_the_sdk() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    let o = sonde(t.path(), &["show", "--by", "kind"]);
    assert_eq!(o.status.code(), Some(0));
    let out = stdout(&o);
    let lines: Vec<&str> = out.lines().collect();
    // the head line names the SDK; then one table, split
    assert!(lines[1].contains(" from boto3 "), "{out}");
    assert!(
        lines[2].starts_with("kind") && lines[2].contains("p99") && lines[2].contains("cost"),
        "{out}"
    );
    assert!(lines.iter().any(|l| l.starts_with("HeadObject")), "{out}");
    // the summary's head line names it too
    let summary = stdout(&sonde(t.path(), &["show"]));
    assert!(summary.contains(" from boto3 "), "{summary}");
    // a dimension it does not know (nor the SDK, which the head line
    // names, nor the status, which the error lines count), and a flag it
    // would ignore
    for by in ["bucket", "sdk", "status"] {
        let o = sonde(t.path(), &["show", "--by", by]);
        assert_eq!(o.status.code(), Some(64), "{by}");
        assert!(
            stderr(&o).contains("not one of kind, prefix, size, caller, key"),
            "{}",
            stderr(&o)
        );
    }
    assert_eq!(
        sonde(t.path(), &["show", "--by", "size", "--requests"])
            .status
            .code(),
        Some(64)
    );
}

#[test]
fn a_shared_page_of_two_runs_is_their_comparison() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    let mut names: Vec<String> = std::fs::read_dir(t.path().join("data/runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".sonde"))
        .collect();
    names.sort();
    let page = t.path().join("page.html");
    let o = sonde(
        t.path(),
        &["share", &names[0], &names[1], "-o", page.to_str().unwrap()],
    );
    // a build without the viewer says how to make it, and leaves no file
    if stderr(&o).contains("no web viewer") {
        assert_ne!(o.status.code(), Some(0));
        assert!(!page.exists());
    } else {
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        let html = std::fs::read_to_string(&page).unwrap();
        // one file: the viewer and the run, the run before it compared first
        // (gzipped in base64, 38.0)
        let doc = sonde_analysis::share::page_document(html.as_bytes()).unwrap();
        assert!(doc.starts_with(b"{\"compare\":{\"change\":"));
        assert!(!html.contains("<\\/script") && html.matches("</script>").count() >= 3);
    }
    // 39.0: the run before is share's first of two (a run, `auto`, a URL);
    // `--baseline` is gone
    assert_eq!(
        sonde(t.path(), &["share", &names[1], "--baseline", &names[0]])
            .status
            .code(),
        Some(64)
    );
    let o = sonde(
        t.path(),
        &[
            "share",
            "auto",
            &names[1],
            "-o",
            page.to_str().unwrap(),
            "--force",
        ],
    );
    assert!(stderr(&o).contains("no baseline yet"), "{}", stderr(&o));
    // the link a comment ends with is CI's: SONDE_REPORT_URL, which the
    // Action sets (no flag carries it)
    assert_eq!(
        sonde(t.path(), &["check", "--report-url", "https://x"])
            .status
            .code(),
        Some(64)
    );
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args([
            "check",
            &names[1],
            "--baseline",
            &names[0],
            // the demo store's times are not meaningful (a loaded runner doubles them): the
            // comment's shape is under test here, not a verdict on its waiting
            "--config",
            &budget("tolerance = 1000.0"),
            "-f",
            "markdown",
        ])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .env("SONDE_REPORT_URL", "https://x.test/r")
        .no_aws(t.path())
        .output()
        .unwrap();
    let md = stdout(&o);
    assert_eq!(o.status.code(), Some(0), "{md}");
    assert!(md.contains("**Against the baseline**"), "{md}");
    assert!(md.contains("[The report](https://x.test/r)"), "{md}");
}

/// The demo store's times are not meaningful (`run --demo` says so): no
/// row of `check` holds a demo run's waiting, to a budget or a baseline.
#[test]
fn a_demo_run_is_never_held_to_its_waiting() {
    let t = tempfile::tempdir().unwrap();
    for _ in 0..2 {
        assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    }
    let rows = runs_json(t.path());
    let (newest, older) = (
        rows[0]["name"].as_str().unwrap(),
        rows[1]["name"].as_str().unwrap(),
    );
    let c = sonde(
        t.path(),
        &[
            "check",
            newest,
            "--baseline",
            older,
            "--config",
            &budget("max-waiting = 0\ntolerance = 0.0"),
            "-f",
            "json",
        ],
    );
    let doc: serde_json::Value = serde_json::from_str(&stdout(&c)).unwrap();
    let rows = doc["check"]["rows"].as_array().unwrap();
    assert!(rows.iter().all(|v| v["what"] != "waiting"), "{doc:#}");
    assert!(rows.iter().any(|v| v["what"] == "requests"), "{doc:#}");
    assert!(
        stderr(&c).contains("its times are not meaningful, so max-waiting is not checked"),
        "{}",
        stderr(&c)
    );
    // held to its waiting alone: nothing checked, and no mistake (a demo in CI
    // with a sonde.toml that sets max-waiting passes)
    let c = sonde(
        t.path(),
        &["check", newest, "--config", &budget("max-waiting = 0")],
    );
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    assert!(
        stdout(&c).contains("nothing checked: a demo run's waiting is not held to a limit"),
        "{}",
        stdout(&c)
    );
}

#[test]
fn check_names_the_run_it_judged_and_says_by_how_much_it_failed() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    let rows = runs_json(t.path());
    let name = rows[0]["name"].as_str().unwrap();
    let c = sonde(
        t.path(),
        &["check", "--config", &budget("max-requests = 6")],
    );
    assert_eq!(c.status.code(), Some(1));
    let out = stdout(&c);
    let first = out.lines().next().unwrap();
    assert!(
        first.starts_with(&format!("run {name} · recorded 20")),
        "{out}"
    );
    // 9 requests against 6
    let fail = out.lines().find(|l| l.starts_with("over")).unwrap();
    assert!(
        fail.contains("requests") && fail.trim_end().ends_with("+50%"),
        "{out}"
    );

    // against itself no warning is new, and the row says so (a baseline
    // always holds the run to no new warning)
    let same = sonde(t.path(), &["check", "--baseline", name]);
    let out = stdout(&same);
    assert_eq!(same.status.code(), Some(0), "{out}");
    assert!(out.contains(&format!("against run {name}")), "{out}");
    assert!(out.contains("new warnings  0"), "{out}");
}

#[test]
fn a_baseline_set_alone_succeeds_by_name_or_relative_path() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    let dir = t.path().join("data/runs");
    let name = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|n| n.ends_with(".sonde"))
        .unwrap();
    // from inside the runs directory, by a relative path
    let set = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["check", &name, "--set-baseline"])
        .current_dir(&dir)
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .output()
        .unwrap();
    assert_eq!(
        set.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    // a baseline named, not a path
    let by_name = sonde(
        t.path(),
        &["check", "--baseline", name.trim_end_matches(".sonde")],
    );
    assert_eq!(
        by_name.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&by_name.stderr)
    );
    // what goes to a file has no colour in it
    assert!(!stdout(&sonde(t.path(), &["show"])).contains('\u{1b}'));
}

#[test]
fn a_projects_sonde_toml_is_its_budget_and_markdown_is_a_pr_comment() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    let cfg = t.path().join("sonde.toml");
    // the budget kept with the code: too few requests allowed
    std::fs::write(&cfg, "[check]\nmax-requests = 1\nmax-waiting = \"60s\"\n").unwrap();
    let c = sonde(
        t.path(),
        &["check", "--config", cfg.to_str().unwrap(), "-f", "markdown"],
    );
    assert_eq!(
        c.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&c.stderr)
    );
    let md = stdout(&c);
    assert!(md.starts_with("### sonde: over budget"), "{md}");
    // (the table's columns line up as text: cells are padded)
    let cells = md
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        cells.contains("| **over** +800% | requests | 9 | ≤ 1 |"),
        "{md}"
    );
    // a row that passed is not repeated in a comment
    assert!(!cells.contains("| within |"), "{md}");
    // a mistake in the file says where
    std::fs::write(&cfg, "[check]\nmax-requets = 1\n").unwrap();
    let c = sonde(t.path(), &["check", "--config", cfg.to_str().unwrap()]);
    assert_ne!(c.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&c.stderr).contains("sonde.toml"));
}

#[test]
fn check_init_writes_a_budget_the_run_passes_and_github_annotates_it() {
    let t = tempfile::tempdir().unwrap();
    let run = job_run(t.path());
    let cfg = t.path().join("sonde.toml");
    let c = sonde(
        t.path(),
        &[
            "check",
            run.to_str().unwrap(),
            "--init",
            "--config",
            cfg.to_str().unwrap(),
        ],
    );
    assert_eq!(
        c.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&c.stderr)
    );
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(
        text.contains("[check]") && text.contains("baseline = \"auto\""),
        "{text}"
    );
    // a demo run's finding by its times alone is not written to be held
    // (34.5.0 wrote it, then said to tighten it)
    assert!(!text.contains("obs.serial"), "{text}");
    // the run it was made from passes it
    let c = sonde(
        t.path(),
        &["check", "--config", cfg.to_str().unwrap(), "-f", "github"],
    );
    assert_eq!(c.status.code(), Some(0), "{}", stdout(&c));
    assert!(
        stdout(&c).contains("sonde: within budget"),
        "{}",
        stdout(&c)
    );
    // never over a file there is
    let again = sonde(
        t.path(),
        &["check", "--init", "--config", cfg.to_str().unwrap()],
    );
    assert_eq!(again.status.code(), Some(64));
    // a budget it is past: an error annotation on the run
    std::fs::write(&cfg, "[check]\nmax-requests = 1\n").unwrap();
    let c = sonde(
        t.path(),
        &["check", "--config", cfg.to_str().unwrap(), "-f", "github"],
    );
    assert_eq!(c.status.code(), Some(1));
    assert!(
        stdout(&c).contains("::error title=sonde check::requests"),
        "{}",
        stdout(&c)
    );
}

#[test]
fn a_gzipped_log_is_imported_and_its_odd_lines_are_counted() {
    use std::io::Write;
    let t = tempfile::tempdir().unwrap();
    let log = concat!(
        "79a5 lake [06/Feb/2026:00:00:38 +0000] 192.0.2.3 - 3E57 REST.GET.OBJECT t/a \"GET /lake/t/a HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
        "79a5 lake [06/Feb/2026:00:00:41 +0000] - AmazonS3 5E57 S3.EXPIRE.OBJECT t/old - \"-\" - - - 4096 - - \"-\" \"-\" - x - - - - - - -\n",
        "79a5 lake [06/Feb/2026:00:00:44 +0000] 192.0.2.3 arn:aws\n",
    );
    let file = t.path().join("2026-02-06.log.gz");
    let mut gz = flate2::write::GzEncoder::new(
        std::fs::File::create(&file).unwrap(),
        flate2::Compression::default(),
    );
    gz.write_all(log.as_bytes()).unwrap();
    gz.finish().unwrap();
    let out = t.path().join("out.sonde");
    let o = sonde(
        t.path(),
        &[
            "import",
            file.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(
        err.contains("1 request from an S3 server access log"),
        "{err}"
    );
    assert!(err.contains("1 line could not be read"), "{err}");
    assert!(
        err.contains("1 line left out: the store's own work"),
        "{err}"
    );
    assert!(out.is_file());
}

#[test]
fn a_folder_of_logs_is_imported_as_one_run() {
    let t = tempfile::tempdir().unwrap();
    let logs = t.path().join("lake-logs");
    std::fs::create_dir_all(logs.join("2026-02-06")).unwrap();
    let line = |second: u32, id: &str, key: &str| {
        format!(
            r#"79a5 lake [06/Feb/2026:00:00:{second:02} +0000] 192.0.2.3 arn:aws:iam::1:user/etl {id} REST.GET.OBJECT {key} "GET /lake/{key} HTTP/1.1" 200 - 4096 4096 12 10 "-" "aws-sdk-java/2.21" - xyz= SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -"#
        )
    };
    // named out of time order: the run is in time order all the same
    std::fs::write(logs.join("2026-02-06/b"), line(1, "A1", "t/one")).unwrap();
    std::fs::write(logs.join("2026-02-06/a"), line(2, "A2", "t/two")).unwrap();
    std::fs::write(logs.join("c"), line(3, "A3", "t/three")).unwrap();
    std::fs::write(logs.join("notes.txt"), "kept by hand").unwrap();
    let out = t.path().join("logs.sonde");
    let o = sonde(
        t.path(),
        &[
            "import",
            logs.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(
        err.contains("3 requests from 3 files of S3 server access log"),
        "{err}"
    );
    assert!(
        err.contains("1 file left out:") && err.contains("notes.txt: not an S3"),
        "{err}"
    );
    let shown = stdout(&sonde(
        t.path(),
        &["show", out.to_str().unwrap(), "--requests"],
    ));
    let at = |k: &str| shown.find(k).unwrap_or_else(|| panic!("no {k} in {shown}"));
    assert!(
        at("t/one") < at("t/two") && at("t/two") < at("t/three"),
        "{shown}"
    );
    // named by the store the log is of, not by the folder it was in
    assert!(shown.contains("to s3.amazonaws.com"), "{shown}");

    // a folder with nothing in it is nothing to import: bad data
    let none = t.path().join("none");
    std::fs::create_dir(&none).unwrap();
    assert_eq!(
        sonde(t.path(), &["import", none.to_str().unwrap()])
            .status
            .code(),
        Some(65)
    );
}

/// 21.0 wrote five formats, a different set per command: now text and
/// json everywhere, and check's two for CI.
#[test]
fn every_command_writes_text_and_json_and_refuses_another_format() {
    let t = tempfile::tempdir().unwrap();
    // refused before anything is asked of a store: none of these has one to ask
    for args in [
        &["bucket", "size", "-b", "b", "-f", "markdown"][..],
        &["bucket", "uploads", "-b", "b", "-f", "csv"],
        &["endpoints", "test", "--probes", "scratch", "-f", "markdown"],
        &["endpoints", "list", "-f", "table"],
        &["runs", "-f", "github"],
        &["show", "-f", "markdown"],
        &["replay", "x.sonde", "-f", "csv"],
        &[
            "check",
            "--config",
            &budget("max-requests = 1"),
            "-f",
            "csv",
        ],
    ] {
        let o = sonde(t.path(), args);
        let err = stderr(&o);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {err}");
        assert!(err.contains("invalid value"), "{args:?}: {err}");
        assert!(o.stdout.is_empty(), "{args:?}: {}", stdout(&o));
    }
    // a command that writes only what a person reads has no -f at all
    for args in [
        &["bucket", "abort-uploads", "-b", "b", "-f", "json"][..],
        &["bucket", "lifecycle", "-b", "b", "-f", "text"],
        &["runs", "prune", "--keep", "5", "-f", "json"],
        &["endpoints", "add", "x", "http://x", "-f", "json"],
    ] {
        let o = sonde(t.path(), args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).contains("unexpected argument"), "{args:?}");
    }
    for (args, says) in [
        (&["runs", "prune", "--help"][..], None),
        (&["endpoints", "add", "--help"], None),
        (
            &["endpoints", "test", "--help"],
            Some("written: text or json ["),
        ),
        (&["runs", "--help"], Some("written: text or json [")),
        (
            &["bucket", "uploads", "--help"],
            Some("written: text or json ["),
        ),
        (
            &["check", "--help"],
            Some("written: text, json, markdown (a pull request's comment) or github"),
        ),
    ] {
        let help = stdout(&sonde(t.path(), args));
        match says {
            None => assert!(!help.contains("--format"), "{args:?}: {help}"),
            Some(s) => assert!(help.contains(s), "{args:?}: {help}"),
        }
    }
    // what each does write is still written
    let list = sonde(t.path(), &["endpoints", "list", "-f", "json"]);
    assert_eq!(list.status.code(), Some(0));
    assert!(
        stdout(&list).trim_start().starts_with('['),
        "{}",
        stdout(&list)
    );
}

#[test]
fn a_flag_that_would_do_nothing_is_a_usage_error() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    // a baseline set, and held to it
    assert_eq!(
        sonde(
            t.path(),
            &[
                "check",
                "--set-baseline",
                "--config",
                &budget("max-requests = 100000")
            ]
        )
        .status
        .code(),
        Some(0)
    );
    let o = sonde(
        t.path(),
        &[
            "check",
            "--baseline",
            "auto",
            "--config",
            &budget("tolerance = 5.0"),
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // what 21.0 had and 22.0 does not is no flag
    for args in [
        &["check", "--max-cost", "1"][..],
        &["check", "--max-p95", "1s"],
        &["check", "--no-new-warnings"],
        &["share", "--html"],
        &["share", "--otlp"],
        &["share", "--serve"],
        &["import", "s3://b/p", "--follow"],
        &["runs", "prune", "--keep", "1", "--confirm", "1"],
        // nor what 29.0 took out: sonde's own pace, a cached scan, the link a
        // comment ends with (SONDE_REPORT_URL)
        &["--rate", "5", "runs"],
        &["--concurrency", "2", "runs"],
        &["bucket", "size", "-b", "b", "--cached"],
        &["bucket", "size", "-b", "b", "--no-multipart"],
        &["check", "--max-requests", "1", "--report-url", "https://x"],
        // nor 36.0's budget flags (sonde.toml's `[check]` is the budget) and
        // `show --app`
        &["check", "--max-waiting", "2s"],
        &["check", "--max-errors", "0"],
        &["check", "--max-transfer", "1GiB"],
        &["check", "--baseline", "auto", "--tolerance", "5"],
        &["show", "--app"],
    ] {
        let o = sonde(t.path(), args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("unexpected argument") || stderr(&o).contains("unknown option"),
            "{args:?}: {}",
            stderr(&o)
        );
    }
}

/// 29.0 folded commands into others: `compare` into `show --since` and
/// `replay`, `proxy` into `run --listen`, `probe` into `endpoints test
/// --probes`, `endpoints import` into `endpoints add --profile`.
#[test]
fn a_command_folded_into_another_is_no_command() {
    let t = tempfile::tempdir().unwrap();
    for args in [
        &["compare"][..],
        &["proxy"],
        &["probe", "list"],
        &["endpoints", "import"],
    ] {
        let o = sonde(t.path(), args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("unrecognized subcommand"),
            "{args:?}: {}",
            stderr(&o)
        );
    }
}

/// `run --listen` serves until stopped, with no command; a command or a
/// trial with it is a mistake, as is an address other machines reach
/// without --allow-remote (the demo store may be served: `--demo`).
#[test]
fn run_listen_takes_no_command_and_stays_on_loopback() {
    let t = tempfile::tempdir().unwrap();
    for args in [
        &["run", "--listen", "--", "true"][..],
        &["run", "--listen", "--trial"],
        &["run", "--allow-remote", "--", "true"],
        &[
            "run",
            "--listen",
            "0.0.0.0:9000",
            "--url",
            "http://127.0.0.1:9",
        ],
    ] {
        let o = sonde(t.path(), args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
    }
    let o = sonde(
        t.path(),
        &[
            "run",
            "--listen",
            "0.0.0.0:9000",
            "--url",
            "http://127.0.0.1:9",
        ],
    );
    assert!(stderr(&o).contains("--allow-remote"), "{}", stderr(&o));
    assert!(runs_in(t.path()) == 0, "nothing recorded");
}

#[cfg(unix)]
#[test]
fn run_exits_as_a_shell_would_when_a_signal_ends_the_program() {
    let t = tempfile::tempdir().unwrap();
    // the program sends nothing: the endpoint is never called
    let o = sonde(
        t.path(),
        &[
            "--url",
            "http://127.0.0.1:9",
            "run",
            "--",
            "sh",
            "-c",
            "kill -TERM $$",
        ],
    );
    assert_eq!(
        o.status.code(),
        Some(143),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    // the run that failed is kept as one: compared with nothing
    let s = sonde(t.path(), &["show"]);
    assert!(
        stdout(&s).contains("the run failed (exit 143); not compared"),
        "{}",
        stdout(&s)
    );
    // and listed with its exit, not as a clean run
    let listed = sonde(t.path(), &["runs", "-f", "json"]);
    let doc: serde_json::Value = serde_json::from_str(&stdout(&listed)).unwrap();
    assert_eq!(doc[0]["exit"], 143, "{doc}");
    let table = stdout(&sonde(t.path(), &["runs"]));
    let (head, row) = (table.lines().next().unwrap(), table.lines().nth(2).unwrap());
    let at = head.find("exit").expect("an exit column");
    assert!(row[at..].starts_with("143"), "{table}");
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// The name of the tour's newest run (its fixed run, the one a command
/// without one takes).
fn demo_run(dirs: &Path) -> String {
    assert_eq!(sonde(dirs, &["run", "--demo"]).status.code(), Some(0));
    tour_runs(dirs)[0].clone()
}

/// `show -f json` is the answer an agent reads, lean: each diagnosis
/// carries what to change and where (its text, its callers as file, line and
/// function, the fix for the run's SDK alone, what it saves), the command
/// that records it again; no display phrases, no operation ids, times to a
/// tenth of a millisecond, and no `since` for a program's first run.
#[test]
fn show_json_is_lean_and_each_diagnosis_names_what_to_change_and_where() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    // the tour's first run: the job before its fix
    let name = tour_runs(t.path())[1].clone();
    let shown = sonde(t.path(), &["show", &name, "-f", "json"]);
    assert_eq!(shown.status.code(), Some(0), "{}", stderr(&shown));
    let text = stdout(&shown);
    let j: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(j.get("operations").is_none(), "only with --all");
    assert_eq!(j["verify"], "sonde run --demo");
    // with no sonde on PATH, this binary by its path (37.0: `sonde`, which
    // then failed with 127)
    let bare = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["show", &name, "-f", "json"])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .env("PATH", t.path().join("nothing-here"))
        .output()
        .unwrap();
    let b: serde_json::Value = serde_json::from_slice(&bare.stdout).unwrap();
    // quoted where the path needs it (Windows' `D:\a\…`)
    let v = b["verify"].as_str().unwrap_or_default();
    assert!(
        v.trim_start_matches('"')
            .starts_with(env!("CARGO_BIN_EXE_sonde"))
            && v.ends_with(" run --demo"),
        "{v} {}",
        stderr(&bare)
    );
    let d = &j["diagnoses"][0];
    assert_eq!(d["kind"], "obs.headget", "{d}");
    // each member says what, where and its fix; the headline's not twice
    // (36.0: also as the diagnosis's `text`, `at` and `fix`)
    let m = &d["members"][0];
    assert!(
        m["text"]
            .as_str()
            .is_some_and(|t| t.contains("checked with HEAD")),
        "{d}"
    );
    assert_eq!(m["at"][0]["file"], "export.py", "{d}");
    assert!(m["at"][0]["line"].as_u64().is_some(), "{d}");
    assert_eq!(m["at"][0]["function"], "read_reports", "{d}");
    assert!(m["at"][0].get("place").is_none(), "{d}");
    assert_eq!(m["fix"]["sdk"], "python", "{d}");
    assert!(m["fix"]["code"].is_string(), "{d}");
    assert!(d["savesMs"].is_number(), "{d}");
    for gone in ["text", "at", "fix", "savingText", "also", "simulated"] {
        assert!(d.get(gone).is_none(), "{gone}: {d}");
    }
    // the figures behind the app's panes, and how it was recorded, are --all's
    for gone in [
        "signals",
        "waiting",
        "time",
        "ledger",
        "whatIf",
        "cost",
        "operationsTotal",
    ] {
        assert!(j.get(gone).is_none(), "{gone}: {text}");
    }
    assert!(j["run"].get("url").is_none(), "{}", j["run"]);
    // compact on a pipe: one line
    assert_eq!(text.trim_end().lines().count(), 1, "{text}");
    // no join to make: the findings, their places and display phrases are --all's
    for gone in ["findings", "serial", "saving", "rest"] {
        assert!(d.get(gone).is_none(), "{gone}: {d}");
    }
    assert!(j.get("findings").is_none(), "{text}");
    for gone in ["\"phrases\"", "\"impact\"", "\"kinds\"", "\"sumMs\""] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
    // a level, as `check` holds warnings: a diagnosis's alone (35.0)
    let diagnoses = j["diagnoses"].as_array().unwrap();
    assert_eq!(text.matches("\"level\"").count(), diagnoses.len(), "{text}");
    assert!(
        diagnoses
            .iter()
            .all(|d| d["level"] == "warn" || d["level"] == "info")
    );
    // a program's first run: nothing to compare, and where sonde looked
    assert!(j["since"].is_null(), "{}", j["since"]);
    assert!(
        j["sinceMissing"]
            .as_str()
            .is_some_and(|w| w.starts_with("no run before of this program in ")),
        "{text}"
    );
    // a time to a tenth of a millisecond, a figure to six digits
    fn walk(v: &serde_json::Value, key: &str, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => m.iter().for_each(|(k, x)| walk(x, k, out)),
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, key, out)),
            serde_json::Value::Number(n) if n.is_f64() => {
                let shown = n.to_string();
                let digits = shown.trim_start_matches(['-', '0', '.']).replace('.', "");
                let digits = digits.split(['e', 'E']).next().unwrap_or("").len();
                let tenth = shown.split_once('.').is_none_or(|(_, f)| f.len() <= 1);
                let ms = key.ends_with("Ms") || key == "ms";
                if (ms && !tenth) || (!ms && digits > 6) {
                    out.push(format!("{key}: {shown}"));
                }
            }
            _ => {}
        }
    }
    let mut long = Vec::new();
    walk(&j, "", &mut long);
    assert!(long.is_empty(), "{long:?}");
    // --all: the findings whole (every SDK's fix, every operation), and
    // each diagnosis's by place
    let all: serde_json::Value =
        serde_json::from_slice(&sonde(t.path(), &["show", &name, "--all", "-f", "json"]).stdout)
            .unwrap();
    assert!(all["findings"][0]["fixes"].as_array().unwrap().len() > 1);
    assert_eq!(
        all["findings"][0]["operationsTotal"],
        all["findings"][0]["operations"].as_array().unwrap().len()
    );
    assert_eq!(all["diagnoses"][0]["findings"][0], 0);
    assert_eq!(
        all["operations"].as_array().unwrap().len() as u64,
        all["operationsTotal"].as_u64().unwrap()
    );
    // the fixed run against it: its finding fixed, what it saved beside
    // what was predicted, said in one place (`since.findings`)
    let fixed = tour_runs(t.path())[0].clone();
    let j: serde_json::Value =
        serde_json::from_slice(&sonde(t.path(), &["show", &fixed, "-f", "json"]).stdout).unwrap();
    let f = &j["since"]["findings"][0];
    assert_eq!(f["state"], "fixed", "{}", j["since"]);
    // its own requests saved, beside the time its plan predicted; the
    // run's time is the run's, said once in the change
    assert!(f["savedRequests"].as_u64().unwrap() > 0, "{f}");
    assert!(f["predicted"]["ms"].as_f64().unwrap() > 0.0, "{f}");
    assert!(
        f.get("saved").is_none() && f.get("withinNoise").is_none(),
        "{f}"
    );
    assert!(j["since"]["change"]["wallMs"].is_array(), "{}", j["since"]);
    let change = &j["since"]["change"];
    for gone in ["findings", "resolved", "appeared", "latency"] {
        assert!(change.get(gone).is_none(), "{gone}: {change}");
    }
}

/// A run recorded here with `-o` is this machine's, as one in the runs
/// folder is: `show -f json` reads its callers' lines, the agent's loop
/// (`run -o before.sonde`, then `show before.sonde`). Only while the file is
/// the one it wrote: a copy elsewhere, another file put at its path, or a
/// runs folder that lost its index reads none.
#[test]
fn a_run_recorded_with_o_has_its_lines_read_while_it_is_the_file_it_wrote() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    let job = t.path().join("job");
    let out = t.path().join("out");
    std::fs::create_dir_all(&job).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::copy(t.path().join("data/tour/export.py"), job.join("job.py")).unwrap();
    let before = out.join("before.sonde");
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--demo", "-o"])
        .arg(&before)
        .arg("--")
        .arg(env!("CARGO_BIN_EXE_sonde"))
        .args(["demo-job", "job.py"])
        .current_dir(&job)
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // its next step names the command that writes the next file beside
    // it: the same command again would find this one there (refused, 64)
    let next = stderr(&o)
        .lines()
        .find(|l| l.starts_with("next: make the change above"))
        .unwrap_or_default()
        .to_string();
    assert!(next.contains("then run `sonde run -e demo"), "{next}");
    assert!(next.contains("before-2.sonde"), "{next}");
    let code = |file: &Path| -> Option<String> {
        let j: serde_json::Value = serde_json::from_str(&stdout(&sonde(
            t.path(),
            &["show", file.to_str().unwrap(), "-f", "json"],
        )))
        .unwrap();
        j["diagnoses"][0]["members"][0]["at"][0]["code"]
            .as_str()
            .map(str::to_string)
    };
    assert!(
        code(&before).is_some_and(|c| c.contains("head_object")),
        "its lines"
    );
    // a copy of it elsewhere is anyone's
    let copy = out.join("copy.sonde");
    std::fs::copy(&before, &copy).unwrap();
    assert_eq!(code(&copy), None, "a copy");
    // another file at its path: the same run's text, written again
    let kept = std::fs::read(&before).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut flate2::read::MultiGzDecoder::new(&kept[..]), &mut text)
        .unwrap();
    std::fs::write(&before, text).unwrap();
    assert_eq!(code(&before), None, "another file at its path");
    std::fs::write(&before, &kept).unwrap();
    assert!(code(&before).is_some(), "the file it wrote, back");
    // listed from where `sonde runs` is typed (40.0: its whole path, ~200
    // columns); `-f json` keeps it whole
    let runs = |here: &Path, json: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_sonde"));
        c.arg("runs");
        if json {
            c.args(["-f", "json"]);
        }
        let o = c
            .current_dir(here)
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .output()
            .unwrap();
        stdout(&o)
    };
    let whole = before.to_string_lossy().into_owned();
    let listed = runs(&out, false);
    assert!(
        listed.lines().any(|l| l.starts_with("before.sonde ")),
        "{listed}"
    );
    assert!(!listed.contains(&whole), "{listed}");
    let listed = runs(t.path(), false);
    let rel = format!("out{}before.sonde ", std::path::MAIN_SEPARATOR);
    assert!(listed.lines().any(|l| l.starts_with(&rel)), "{listed}");
    let json: serde_json::Value = serde_json::from_str(&runs(&out, true)).unwrap();
    assert!(
        json.as_array().unwrap().iter().any(|r| r["name"]
            .as_str()
            .is_some_and(|n| Path::new(n).is_absolute() && n.ends_with("before.sonde"))),
        "{json}"
    );
    // no index to say so: no run elsewhere is this machine's
    let index = t.path().join("data/runs/.index.jsonl");
    std::fs::rename(&index, t.path().join("index")).unwrap();
    assert_eq!(code(&before), None, "no index");
}

/// A program run again says what changed, not its whole plan again: each
/// finding fixed with what it saved, each still open on a line with its line
/// of code, a new one in full; `sonde show` has the whole plan.
#[test]
fn a_run_again_says_only_what_changed() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    let tour = t.path().join("data/tour");
    let run = |job: &str| {
        std::fs::copy(tour.join(job), t.path().join("job.py")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(["run", "--demo", "--name", "job", "--"])
            .arg(env!("CARGO_BIN_EXE_sonde"))
            .args(["demo-job", "job.py"])
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        stderr(&o)
    };
    let plan = ["    fix for boto3:", "kind ", "    saving: "];
    // a program's first run: the whole plan
    let first = run("export.py");
    for said in plan {
        assert!(first.contains(said), "no {said:?} in:\n{first}");
    }
    // again, unchanged: each finding still open, a line each with its code line
    let again = run("export.py");
    for not in plan {
        assert!(!again.contains(not), "{not:?} in:\n{again}");
    }
    assert!(again.contains("since the run before"), "{again}");
    assert!(again.contains("  · open   "), "{again}");
    assert!(again.contains(" (at job.py:"), "{again}");
    assert!(again.contains("(the whole plan: sonde show)"), "{again}");
    // where its time went, once (38.0): its own line, or the limit's when the
    // program's own work is what limits it, or each part of its bar (52.0)
    assert!(
        again.contains("= waiting for the store ")
            || again.contains("limited by your program's own work"),
        "{again}"
    );
    // fixed: what it saved, and nothing of the plan
    let fixed = run("export-fixed.py");
    assert!(fixed.contains("  ✓ fixed  "), "{fixed}");
    // (the fix changes how the job reads, not what it leaves: nothing is said of that)
    assert!(!fixed.contains("than the run before"), "{fixed}");
    for not in plan {
        assert!(!fixed.contains(not), "{not:?} in:\n{fixed}");
    }
    // undone: new again, in full as the plan says it
    let undone = run("export.py");
    assert!(undone.contains("  ! new    "), "{undone}");
    assert!(undone.contains("    fix for boto3:"), "{undone}");
    assert!(!undone.contains("kind "), "{undone}");
    assert!(
        undone.split_whitespace().count() * 2 < first.split_whitespace().count() * 3,
        "{undone}"
    );
    // show: the whole plan
    let shown = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["show"])
        .current_dir(t.path())
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .output()
        .unwrap();
    let shown = stdout(&shown);
    for said in plan {
        assert!(shown.contains(said), "no {said:?} in:\n{shown}");
    }
}

/// The runs listed, newest first (`runs -f json`).
fn runs_json(dirs: &Path) -> Vec<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(&stdout(&sonde(dirs, &["runs", "-f", "json"])))
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

/// The tour's runs by name, newest first.
fn tour_runs(dirs: &Path) -> Vec<String> {
    let listed: serde_json::Value =
        serde_json::from_str(&stdout(&sonde(dirs, &["runs", "-f", "json"]))).unwrap();
    listed
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            r["name"]
                .as_str()
                .unwrap()
                .trim_end_matches(".sonde")
                .to_string()
        })
        .collect()
}

/// The newest tour's first run: the job before its fix, with its finding.
fn tour_first(dirs: &Path) -> String {
    tour_runs(dirs)[1].clone()
}

const A_LOG_LINE: &str = "79a5 lake [06/Feb/2031:00:00:38 +0000] 192.0.2.3 - 3E57 REST.GET.OBJECT t/a \"GET /lake/t/a HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n";

#[test]
fn every_command_takes_a_run_by_its_name_and_says_where_it_looked() {
    let t = tempfile::tempdir().unwrap();
    let name = demo_run(t.path());
    // since a run by name, as show and check take one
    let c = sonde(t.path(), &["show", &name, "--since", &name]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    assert!(stdout(&c).contains("(no change)"), "{}", stdout(&c));
    // a replay opens it too (and stops at the confirmation: nothing is sent)
    let r = sonde(
        t.path(),
        &[
            "--url",
            "http://127.0.0.1:9",
            "--path-style",
            "replay",
            &name,
            "-e",
            "adhoc",
        ],
    );
    // a dry run: what it would send, where, and how to send it
    assert_eq!(r.status.code(), Some(4), "{}", stderr(&r));
    assert!(stderr(&r).contains("Replay 9 requests"), "{}", stderr(&r));
    assert!(
        stderr(&r).contains("run again with --yes"),
        "{}",
        stderr(&r)
    );
    // a name that is no run is said, with where it was looked for
    for args in [
        vec!["show", name.as_str(), "--since", "nosuch"],
        vec![
            "replay",
            "nosuch",
            "-e",
            "adhoc",
            "--url",
            "http://127.0.0.1:9",
        ],
        vec!["show", "nosuch"],
        vec!["check", "nosuch", "--config", &budget("max-requests = 1")],
        vec!["share", "nosuch"],
    ] {
        let o = sonde(t.path(), &args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("no run nosuch") && stderr(&o).contains("runs"),
            "{args:?}: {}",
            stderr(&o)
        );
    }
    let o = sonde(t.path(), &["import", "nosuchdir"]);
    assert_eq!(o.status.code(), Some(64));
    assert!(stderr(&o).contains("nosuchdir"), "{}", stderr(&o));
}

/// An OpenTelemetry trace: the SDK's S3 calls are the run, each where the
/// program made it; the spans of anything else are said to be left out.
#[test]
fn an_imported_trace_is_its_s3_calls_where_the_program_made_them() {
    let t = tempfile::tempdir().unwrap();
    let trace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../analysis/tests/import/otlp.json");
    let out = t.path().join("trace.sonde");
    let o = sonde(
        t.path(),
        &[
            "import",
            trace.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let err = stderr(&o);
    assert!(err.contains("9 requests"), "{err}");
    assert!(err.contains("2 spans left out"), "{err}");
    assert!(!err.contains("s3://BUCKET"), "{err}");
    let shown = stdout(&sonde(t.path(), &["show", out.to_str().unwrap()]));
    assert!(shown.contains("etl.py:19"), "{shown}");
}

/// A trace by the stable RPC conventions (`OTEL_SEMCONV_STABILITY_OPT_IN=rpc`:
/// `rpc.system.name`, a qualified `rpc.method`, no `rpc.service`) is its S3
/// calls as the old conventions' was; one of no S3 call says why it is empty.
#[test]
fn a_trace_by_the_stable_rpc_conventions_is_its_s3_calls() {
    let t = tempfile::tempdir().unwrap();
    let span = |name: &str, method: &str, system: &str| {
        format!(
            r#"{{"name":"{name}","startTimeUnixNano":"1767225600000000000","endTimeUnixNano":"1767225600002000000","attributes":[{{"key":"rpc.system.name","value":{{"stringValue":"{system}"}}}},{{"key":"rpc.method","value":{{"stringValue":"{method}"}}}},{{"key":"aws.s3.bucket","value":{{"stringValue":"lake"}}}},{{"key":"aws.extended_request_id","value":{{"stringValue":"id2"}}}}]}}"#
        )
    };
    let doc = |spans: &[String]| {
        format!(
            r#"{{"resourceSpans":[{{"resource":{{"attributes":[]}},"scopeSpans":[{{"spans":[{}]}}]}}]}}"#,
            spans.join(",")
        )
    };
    let stable = t.path().join("stable.json");
    std::fs::write(
        &stable,
        doc(&[
            span("S3/GetObject", "S3/GetObject", "aws-api"),
            span("S3/GetPart", "com.amazonaws.s3.GetPart", "aws-api"),
            span("DynamoDB/GetItem", "DynamoDB/GetItem", "aws-api"),
        ]),
    )
    .unwrap();
    let out = t.path().join("stable.sonde");
    let o = sonde(
        t.path(),
        &[
            "import",
            stable.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let err = stderr(&o);
    assert!(err.contains("2 requests"), "{err}");
    assert!(err.contains("1 span left out"), "{err}");
    // none of S3's: said, with what sonde reads as one
    let none = t.path().join("none.json");
    std::fs::write(&none, doc(&[span("x", "S3/GetObject", "grpc")])).unwrap();
    let o = sonde(t.path(), &["import", none.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(65), "{}", stderr(&o));
    let err = stderr(&o);
    assert!(
        err.contains("1 span left out, none an AWS SDK's call to S3"),
        "{err}"
    );
}

/// 20.0 compared two imports of one log as "two different programs" and
/// then "the same … findings", with a waiting `show` says is not known.
#[test]
fn two_imports_compare_without_contradicting_themselves() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("access.log");
    std::fs::write(&log, A_LOG_LINE.repeat(3)).unwrap();
    let (a, b) = (t.path().join("a.sonde"), t.path().join("b.sonde"));
    for f in [&a, &b] {
        let o = sonde(
            t.path(),
            &["import", log.to_str().unwrap(), "-o", f.to_str().unwrap()],
        );
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    }
    let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
    let text = stdout(&sonde(t.path(), &["show", b, "--since", a]));
    assert!(text.contains("not two runs of one program"), "{text}");
    assert!(
        text.contains("requests 3 (no change) · waiting — (not known) · cost"),
        "{text}"
    );
    let doc: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", b, "--since", a, "-f", "json"],
    )))
    .unwrap();
    assert_eq!(doc["since"]["change"]["waitingKnown"], false, "{doc}");
}

#[test]
fn the_newest_run_is_the_newest_recording_not_an_import() {
    let t = tempfile::tempdir().unwrap();
    let name = demo_run(t.path());
    // an import made later, and of a later time
    let log = t.path().join("later.log");
    std::fs::write(&log, A_LOG_LINE).unwrap();
    let o = sonde(t.path(), &["import", log.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // its summary on stderr, as `run` says its own (27.0: on stdout)
    assert_eq!(stdout(&o), "");
    assert!(stderr(&o).contains("1 request"), "{}", stderr(&o));
    let shown = sonde(t.path(), &["show", "-f", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(v["summary"]["requests"], 9, "the demo's, not the import's");
    let checked = sonde(
        t.path(),
        &["check", "--config", &budget("max-requests = 100")],
    );
    assert!(stdout(&checked).contains(&name), "{}", stdout(&checked));
    // the import is still a run, read by its name
    let named = sonde(t.path(), &["show", "later", "-f", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&named.stdout).unwrap();
    assert_eq!(v["summary"]["requests"], 1);
    // and the list says what each holds
    let list = stdout(&sonde(t.path(), &["runs"]));
    assert!(list.contains("requests") && list.contains("took") && list.contains("errors"));
    let rows: serde_json::Value =
        serde_json::from_slice(&sonde(t.path(), &["runs", "-f", "json"]).stdout).unwrap();
    let demo = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"].as_str().unwrap().starts_with(&name))
        .unwrap();
    assert_eq!(demo["requests"], 9);
    assert!(demo["seconds"].is_number() && demo["errors"].is_number());
}

#[test]
fn what_a_command_cannot_do_is_said_with_what_does_it() {
    let t = tempfile::tempdir().unwrap();
    // flags and commands of earlier versions are unknown, as any other
    for args in [
        vec!["--log-out", "x.har", "endpoints", "list"],
        vec!["run", "--no-delete", "--", "true"],
        vec!["run", "--read-only", "--", "true"],
        vec!["run", "--allow-writes", "--", "true"],
        vec!["share", "--json"],
        vec!["export"],
        vec!["demo"],
        vec!["watch"],
        vec!["replay", "x.sonde", "--replay", "e"],
        vec!["diff", "a.sonde", "b.sonde"],
        vec!["du", "-b", "b"],
        vec!["mpu", "scan", "-b", "b"],
        vec!["bucket", "scan", "-b", "b"],
        vec!["replay", "x.sonde", "-e", "e", "--in-place"],
    ] {
        let o = sonde(t.path(), &args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("unexpected argument")
                || stderr(&o).contains("unrecognized subcommand")
                || stderr(&o).contains("unknown option"),
            "{args:?}: {}",
            stderr(&o)
        );
    }
    // no endpoint: how to add one, both ways
    let o = sonde(t.path(), &["run", "--", "true"]);
    let e = stderr(&o);
    assert!(
        e.contains("sonde endpoints add") && e.contains("--url URL") && e.contains("-e demo"),
        "{e}"
    );
    // a time on the command line reads as sonde.toml's does (of a run on a
    // store: a demo run's waiting is held to nothing)
    run_of(
        t.path(),
        "timed.sonde",
        "python etl.py",
        "2026-11-09T02:00:00Z",
    );
    let o = sonde(
        t.path(),
        &[
            "check",
            "--config",
            &budget("max-waiting = \"2s\""),
            "-f",
            "json",
        ],
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["check"]["rows"][0]["limit"], 2000.0, "{v}");
    assert_eq!(
        sonde(
            t.path(),
            &["check", "--config", &budget("max-waiting = \"soon\"")]
        )
        .status
        .code(),
        Some(64)
    );
    // a run without a failure says so, when only failures are asked for
    let o = sonde(t.path(), &["show", "--errors", "--requests"]);
    let shown = stdout(&o);
    if !shown.contains(" 5") && !shown.contains("ERR") {
        assert!(shown.contains("no errors"), "{shown}");
    }
}

#[test]
fn a_clean_run_asked_for_its_errors_says_there_are_none() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("clean.log");
    std::fs::write(&log, A_LOG_LINE).unwrap();
    let out = t.path().join("clean.sonde");
    let o = sonde(
        t.path(),
        &["import", log.to_str().unwrap(), "-o", out.to_str().unwrap()],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // (one request is one operation: said once)
    assert!(stderr(&o).contains("1 request from"), "{}", stderr(&o));
    assert!(!stderr(&o).contains("operation"), "{}", stderr(&o));
    for flags in [vec!["--errors"], vec!["--errors", "--requests"]] {
        let mut args = vec!["show", out.to_str().unwrap()];
        args.extend(flags);
        let shown = stdout(&sonde(t.path(), &args));
        assert!(shown.contains("no errors: none of its"), "{shown}");
    }
}

#[test]
fn a_commands_help_lists_the_formats_it_writes_and_the_options_it_uses() {
    let t = tempfile::tempdir().unwrap();
    let help = |cmd: &[&str]| {
        let mut args = cmd.to_vec();
        args.push("--help");
        stdout(&sonde(t.path(), &args))
    };
    let show = help(&["show"]);
    assert!(show.contains("The format written: text or json"), "{show}");
    assert!(!show.contains("csv") && !show.contains("github"), "{show}");
    assert!(help(&["check"]).contains("markdown") && help(&["check"]).contains("github"));
    assert!(help(&["bucket", "size"]).contains("text or json"));
    // the options of every command under their own heading
    let run = help(&["run"]);
    let at = |text: &str, what: &str| {
        text.find(what)
            .unwrap_or_else(|| panic!("no {what}: {text}"))
    };
    assert!(
        at(&run, "Global options:") < at(&run, "--url <URL>"),
        "{run}"
    );
    assert!(at(&run, "--trial") < at(&run, "Global options:"), "{run}");
    // and a command that reads a file is not offered a store
    for cmd in ["show", "runs", "check", "share"] {
        let h = help(&[cmd]);
        assert!(h.contains("--data-dir"), "{cmd}: {h}");
        assert!(!h.contains("--url"), "{cmd}: {h}");
    }
    // (still taken where it was always taken: it is hidden, not gone)
    assert_eq!(
        sonde(t.path(), &["runs", "--region", "eu-west-1"])
            .status
            .code(),
        Some(0)
    );
}

#[test]
fn check_init_leaves_the_limits_of_time_for_a_person_to_set() {
    let t = tempfile::tempdir().unwrap();
    let run = job_run(t.path());
    let cfg = t.path().join("sonde.toml");
    let c = sonde(
        t.path(),
        &[
            "check",
            run.to_str().unwrap(),
            "--init",
            "--config",
            cfg.to_str().unwrap(),
        ],
    );
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let text = std::fs::read_to_string(&cfg).unwrap();
    let waiting = text
        .lines()
        .find(|l| l.contains("max-waiting"))
        .expect("the line is there");
    assert!(waiting.starts_with("# max-waiting = "), "{waiting}");
    assert!(waiting.contains("measured"), "{waiting}");
    // what follows from the others is no limit of its own
    assert!(
        !text.contains("max-p95") && !text.contains("max-cost"),
        "{text}"
    );
    // the requests and errors are limits of their own besides the
    // program's baseline (37.0: a CI without the baseline holds them; 36.0
    // wrote neither, and its first CI run passed whatever it did; 38.0:
    // 12 requests and 10% of room, rounded up)
    assert!(
        text.contains("\nmax-requests = 14\n") && text.contains("\nmax-errors = 0\n"),
        "{text}"
    );
    assert!(text.contains("baseline = \"auto\""), "{text}");
    // the file it wrote is one sonde reads
    let c = sonde(t.path(), &["check", "--config", cfg.to_str().unwrap()]);
    assert_eq!(c.status.code(), Some(0), "{}{}", stdout(&c), stderr(&c));
    // and one it does not read is a configuration error, as documented
    std::fs::write(&cfg, "[check]\nmax-request = 3\n").unwrap();
    let c = sonde(t.path(), &["check", "--config", cfg.to_str().unwrap()]);
    assert_eq!(c.status.code(), Some(64), "{}", stderr(&c));
    assert!(stderr(&c).contains("sonde.toml"), "{}", stderr(&c));
}

/// The tour's job as a program's run (`job`, the app's demo): written with
/// `-o` beside it, where it is.
fn job_run(dirs: &Path) -> std::path::PathBuf {
    demo_run(dirs);
    std::fs::copy(dirs.join("data/tour/export.py"), dirs.join("job.py")).unwrap();
    let file = dirs.join("job.sonde");
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--demo", "-o"])
        .arg(&file)
        .arg("--")
        .arg(env!("CARGO_BIN_EXE_sonde"))
        .args(["demo-job", "job.py"])
        .current_dir(dirs)
        .env("SONDE_CONFIG_DIR", dirs.join("config"))
        .env("SONDE_DATA_DIR", dirs.join("data"))
        .no_aws(dirs)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    file
}

/// The demo's run, and where it is.
fn demo_file(dirs: &Path) -> std::path::PathBuf {
    let name = demo_run(dirs);
    dirs.join("data/runs").join(format!("{name}.sonde"))
}

/// A recorded run of `command` in the runs folder, made of a
/// fixture's requests.
/// The folder [`sonde`] runs in, as a run's `cwd` says it.
fn here() -> String {
    std::env::current_dir()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn run_of(dirs: &Path, name: &str, command: &str, created: &str) -> std::path::PathBuf {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../analysis/tests/fixtures/sdk-python.sonde");
    let text = std::fs::read_to_string(fixture).unwrap();
    let (header, records) = text.split_once('\n').unwrap();
    let mut header: serde_json::Value = serde_json::from_str(header).unwrap();
    header["command"] = command.into();
    header["created"] = created.into();
    // recorded where `sonde` runs: the run a command takes when none is named
    header["cwd"] = here().into();
    let dir = dirs.join("data/runs");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, format!("{header}\n{records}")).unwrap();
    file
}

/// With nothing configured and no store named, a recording from a script
/// (no terminal on stdin or stdout: an agent, CI) is refused, never sent to
/// the AWS account the default chain finds (36.0; on a terminal it goes there,
/// said); with `-f json` on another command, its error as JSON.
#[test]
fn with_no_endpoint_a_run_from_a_script_is_refused_and_names_the_stores() {
    let t = tempfile::tempdir().unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--", "true"])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .env("AWS_ACCESS_KEY_ID", "AKIDEXAMPLE")
        .env("AWS_SECRET_ACCESS_KEY", "secret")
        .env("AWS_REGION", "eu-west-1")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    let e = stderr(&o);
    for named in ["-e demo", "-e NAME", "--url URL"] {
        assert!(e.contains(named), "{named}: {e}");
    }
    // a store named: recorded as before
    let o = sonde(t.path(), &["run", "--demo", "--", "true"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // the same refusal's kind, as JSON, where JSON is asked for
    let o = sonde(t.path(), &["show", "none.sonde", "-f", "json"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(j["error"]["code"], "no-such-run", "{j}");
    assert!(j["error"]["hint"].is_string(), "{j}");
}

/// A run of no request is a program whose S3 client went around sonde:
/// `check` fails it, against a baseline or a budget, and `run` says so.
#[test]
fn nothing_reached_sonde_fails_the_check_and_run_says_so() {
    let t = tempfile::tempdir().unwrap();
    let base = run_of(
        t.path(),
        "base.sonde",
        "python etl.py",
        "2026-11-01T10:00:00Z",
    );
    let header = std::fs::read_to_string(&base).unwrap();
    let empty = t.path().join("data/runs/empty.sonde");
    std::fs::write(&empty, format!("{}\n", header.lines().next().unwrap())).unwrap();
    let base = base.to_string_lossy().into_owned();
    let empty = empty.to_string_lossy().into_owned();
    for args in [
        vec!["check", &empty, "--baseline", &base],
        vec!["check", &empty, "--config", &budget("max-requests = 100")],
        vec!["check", &empty, "--baseline", &base, "-f", "markdown"],
    ] {
        let o = sonde(t.path(), &args);
        assert_eq!(o.status.code(), Some(1), "{args:?}: {}", stdout(&o));
        assert!(
            stdout(&o).contains("nothing reached sonde"),
            "{}",
            stdout(&o)
        );
        assert!(stderr(&o).contains("recorded no request"), "{}", stderr(&o));
    }
    let gh = sonde(
        t.path(),
        &[
            "check",
            &empty,
            "--config",
            &budget("max-errors = 0"),
            "-f",
            "github",
        ],
    );
    assert_eq!(gh.status.code(), Some(1));
    assert!(stdout(&gh).starts_with("::error title=sonde check::nothing reached sonde"));
    let json = sonde(
        t.path(),
        &[
            "check",
            &empty,
            "--config",
            &budget("max-errors = 0"),
            "-f",
            "json",
        ],
    );
    let doc: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        (doc["passed"].as_bool(), doc["check"]["empty"].as_bool()),
        (Some(false), Some(true))
    );
    // no figures to hold another run to
    let set = sonde(t.path(), &["check", &empty, "--set-baseline"]);
    assert_eq!(set.status.code(), Some(64));
    let ran = sonde(t.path(), &["run", "--demo", "--", "true"]);
    assert!(
        stderr(&ran).contains("Nothing reached sonde"),
        "{}",
        stderr(&ran)
    );
}

/// `sonde check | head`: the reader gone before a line is written, the
/// command still ends with its own exit code, not 0.
#[cfg(unix)]
#[test]
fn an_exit_code_survives_a_closed_pipe() {
    let t = tempfile::tempdir().unwrap();
    demo_file(t.path());
    let closed = |args: &[&str]| {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(args)
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!err.contains("panicked"), "{err}");
        o.status.code()
    };
    for _ in 0..3 {
        assert_eq!(
            closed(&["check", "--config", &budget("max-requests = 5")]),
            Some(1)
        );
        assert_eq!(
            closed(&[
                "check",
                "--config",
                &budget("max-requests = 5"),
                "-f",
                "json"
            ]),
            Some(1)
        );
        assert_eq!(closed(&["show", "--all"]), Some(0));
        assert_eq!(closed(&["show", "-f", "json"]), Some(0));
    }
}

#[test]
fn runs_are_listed_from_what_was_counted_in_the_folders_index() {
    let t = tempfile::tempdir().unwrap();
    let file = demo_file(t.path());
    // counted when it was recorded: in the folder's one index, with all else
    // kept beside the runs (a program's findings too): no other file there
    let counted = || sonde_analysis::index::get(&file).counted.is_some();
    assert!(counted());
    let beside: Vec<String> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| !n.ends_with(".sonde"))
        .collect();
    assert_eq!(beside.len(), 2, "{beside:?}");
    assert!(
        beside
            .iter()
            .all(|n| n == ".index.jsonl" || n == ".index.lock"),
        "{beside:?}"
    );
    let listed: serde_json::Value =
        serde_json::from_str(&stdout(&sonde(t.path(), &["runs", "-f", "json"]))).unwrap();
    assert_eq!(listed[0]["requests"], 9, "{listed}");
    assert_eq!(listed[0]["program"], "tour");
    assert!(listed[0]["seconds"].as_f64().unwrap() > 0.0);
    // one that is missing is made by the listing
    sonde_analysis::index::set(&file, sonde_analysis::index::Change::NoCounted);
    assert!(!counted());
    assert!(stdout(&sonde(t.path(), &["runs"])).contains("tour"));
    assert!(counted());
    // nothing past the newest five: said, not silence
    let kept = sonde(t.path(), &["runs", "prune", "--keep", "5", "--yes"]);
    assert!(
        stdout(&kept).contains("nothing to remove: 2 runs here"),
        "{}",
        stdout(&kept)
    );
    assert!(file.is_file());
    assert_eq!(kept.status.code(), Some(0));
    // a trial's file, named for the run: --yes deletes it, so the dry run says it
    let trial = file.with_file_name("trials").join(format!(
        "{}.latency.sonde",
        file.file_stem().unwrap().to_string_lossy()
    ));
    std::fs::create_dir_all(trial.parent().unwrap()).unwrap();
    std::fs::write(&trial, "x").unwrap();
    // a dry run that would delete: 4, and nothing deleted
    let dry = sonde(t.path(), &["runs", "prune", "--keep", "0"]);
    assert_eq!(dry.status.code(), Some(4), "{}", stdout(&dry));
    // (as the platform writes a path: `trials\NAME` on Windows)
    let named = format!(
        "  with trials{}{}",
        std::path::MAIN_SEPARATOR,
        trial.file_name().unwrap().to_string_lossy()
    );
    assert!(stdout(&dry).contains(&named), "{}", stdout(&dry));
    assert!(trial.is_file());
    assert!(
        stderr(&dry).contains("run again with --yes"),
        "{}",
        stderr(&dry)
    );
    assert!(file.is_file());
    // removed, and what was counted of it with it
    let gone = sonde(t.path(), &["runs", "prune", "--keep", "0", "--yes"]);
    assert!(stdout(&gone).contains("deleted "), "{}", stdout(&gone));
    assert!(stdout(&gone).contains(&named), "{}", stdout(&gone));
    assert!(!file.exists() && !counted() && !trial.exists());
}

#[test]
fn a_run_with_a_line_no_record_could_be_is_bad_data_to_every_reader() {
    let t = tempfile::tempdir().unwrap();
    let file = run_of(
        t.path(),
        "bad.sonde",
        "python etl.py",
        "2026-11-01T10:00:00Z",
    );
    let text = std::fs::read_to_string(&file).unwrap();
    let (header, records) = text.split_once('\n').unwrap();
    std::fs::write(&file, format!("{header}\n{{\"id\": \"x\"}}\n{records}")).unwrap();
    // show refuses it as bad data, not as an operation that failed
    let shown = sonde(t.path(), &["show", "bad"]);
    assert_eq!(shown.status.code(), Some(65), "{}", stderr(&shown));
    assert!(stderr(&shown).contains("line 2: "), "{}", stderr(&shown));
    for args in [
        &["check", "bad", "--config", &budget("max-requests = 100")][..],
        &["show", "bad", "--since", "bad"],
    ] {
        assert_eq!(sonde(t.path(), args).status.code(), Some(65), "{args:?}");
    }
    // and the list says so, rather than listing it as a run that reads
    let listed = sonde(t.path(), &["runs", "-f", "json"]);
    let rows: serde_json::Value = serde_json::from_str(&stdout(&listed)).unwrap();
    assert!(
        rows[0]["unreadable"]
            .as_str()
            .unwrap()
            .starts_with("line 2: "),
        "{rows}"
    );
    let table = sonde(t.path(), &["runs"]);
    assert!(
        stderr(&table).contains("bad.sonde is not a run: line 2: "),
        "{}",
        stderr(&table)
    );
}

#[test]
fn show_since_says_the_kinds_it_leaves_out_and_waiting_as_show_does() {
    let t = tempfile::tempdir().unwrap();
    run_of(t.path(), "a.sonde", "python etl.py", "2026-11-01T10:00:00Z");
    let b = run_of(t.path(), "b.sonde", "python etl.py", "2026-11-01T11:00:00Z");
    // the second run made one upload part fewer
    let text = std::fs::read_to_string(&b).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    let part = lines
        .iter()
        .position(|l| l.contains("\"UploadPart\""))
        .unwrap();
    lines.remove(part);
    std::fs::write(&b, lines.join("\n") + "\n").unwrap();
    let out = sonde(t.path(), &["show", "b", "--since", "a"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let text = stdout(&out);
    let text = &text[text.find("\nsince a").unwrap_or_else(|| panic!("{text}"))..];
    assert!(text.contains("UploadPart"), "{text}");
    // ten kinds, one changed: the nine others are said, not dropped
    assert!(
        text.contains("… and 9 more kinds of request, unchanged"),
        "{text}"
    );
    // a kind's waiting is its share of the run's, as show's table says it
    let json: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", "b", "--since", "a", "-f", "json"],
    )))
    .unwrap();
    let shown: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", "a", "--all", "-f", "json"],
    )))
    .unwrap();
    let kinds = shown["waiting"]["byKind"].as_array().unwrap();
    for g in json["since"]["change"]["groups"].as_array().unwrap() {
        let s = kinds
            .iter()
            .find(|k| k["kind"] == g["kind"] && k["missed"] == g["missed"])
            .unwrap();
        assert_eq!(g["waitingMs"][0], s["waitedMs"], "{g} {s}");
    }
}

#[test]
fn a_compressed_run_cut_short_is_read_up_to_its_cut() {
    use std::io::Write;
    let t = tempfile::tempdir().unwrap();
    let file = run_of(
        t.path(),
        "cut.sonde",
        "python etl.py",
        "2026-11-01T10:00:00Z",
    );
    let text = std::fs::read(&file).unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&text).unwrap();
    let whole = gz.finish().unwrap();
    std::fs::write(&file, &whole[..whole.len() * 3 / 4]).unwrap();
    let shown = sonde(t.path(), &["show", "cut"]);
    assert_eq!(shown.status.code(), Some(0), "{}", stderr(&shown));
    assert!(
        stderr(&shown).contains("its compressed text stops short"),
        "{}",
        stderr(&shown)
    );
}

#[test]
fn a_long_command_is_cut_in_its_middle_to_fit_the_terminal() {
    let t = tempfile::tempdir().unwrap();
    let long = format!(
        "python /srv/jobs/etl/load.py --table warehouse.events {}--day 2026-11-10",
        "--partition p ".repeat(12)
    );
    run_of(t.path(), "long.sonde", &long, "2026-11-10T02:00:00Z");
    let narrow = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .arg("runs")
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .env("COLUMNS", "120")
        .output()
        .unwrap();
    let table = stdout(&narrow);
    let row = table.lines().find(|l| l.starts_with("long.sonde")).unwrap();
    assert!(
        row.chars().count() <= 120,
        "{} columns:\n{table}",
        row.chars().count()
    );
    // the program by its key, as `-f json`'s `program` (34.7.0: its command)
    assert!(row.contains(" load "), "{row}");
    // its command whole as JSON
    let piped = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["runs", "-f", "json"])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .env_remove("COLUMNS")
        .output()
        .unwrap();
    assert!(stdout(&piped).contains(&long), "{}", stdout(&piped));
}

#[test]
fn a_trials_run_is_found_by_its_name() {
    let t = tempfile::tempdir().unwrap();
    let file = demo_file(t.path());
    let trials = file.with_file_name("trials");
    std::fs::create_dir_all(&trials).unwrap();
    std::fs::copy(&file, trials.join("run.slowdown.sonde")).unwrap();
    for name in [
        "run.slowdown",
        "run.slowdown.sonde",
        "trials/run.slowdown.sonde",
    ] {
        let o = sonde(t.path(), &["show", name]);
        assert_eq!(o.status.code(), Some(0), "{name}: {}", stderr(&o));
        assert!(stdout(&o).contains("9 requests"), "{name}");
    }
}

#[test]
fn show_writes_only_what_failed_as_json_too_and_the_ends_of_a_long_run() {
    let t = tempfile::tempdir().unwrap();
    // 2,400 requests a second apart, every hundredth refused
    let mut log = String::new();
    for i in 0..2400 {
        let (status, code) = if i % 100 == 7 {
            ("403", "AccessDenied")
        } else {
            ("200", "-")
        };
        log.push_str(&format!(
            "79a5 lake [06/Feb/2031:{:02}:{:02}:{:02} +0000] 192.0.2.3 - ID{i} REST.PUT.OBJECT t/k{i} \"PUT /lake/t/k{i} HTTP/1.1\" {status} {code} - 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
            i / 3600,
            i / 60 % 60,
            i % 60
        ));
    }
    let file = t.path().join("day.log");
    std::fs::write(&file, log).unwrap();
    let out = t.path().join("day.sonde");
    let o = sonde(
        t.path(),
        &[
            "import",
            file.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let out = out.to_str().unwrap();
    // only what failed, in every format
    let failed: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", out, "--errors", "--requests", "-f", "json"],
    )))
    .unwrap();
    assert_eq!(failed["requests"].as_array().unwrap().len(), 24);
    assert_eq!(failed["operations"].as_array().unwrap().len(), 24);
    assert_eq!(
        failed["summary"]["requests"], 2400,
        "the summary is of the run"
    );
    let all: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", out, "--requests", "-f", "json"],
    )))
    .unwrap();
    assert_eq!(all["requests"].as_array().unwrap().len(), 2400);
    // the requests only when asked for
    let lean: serde_json::Value =
        serde_json::from_str(&stdout(&sonde(t.path(), &["show", out, "-f", "json"]))).unwrap();
    assert!(lean.get("requests").is_none() && lean["diagnoses"].is_array());
    // its operations every one with --all
    let whole: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", out, "--all", "-f", "json"],
    )))
    .unwrap();
    assert_eq!(
        whole["operations"].as_array().unwrap().len() as u64,
        whole["operationsTotal"].as_u64().unwrap()
    );
    assert_eq!(all["requests"][7]["status"], 403);
    // a long run: its first and last hundred, and how many are between
    let shown = stdout(&sonde(t.path(), &["show", out, "--requests"]));
    assert!(
        shown.contains("… 2,200 requests between these: `--all` prints them"),
        "{}",
        &shown[..shown.len().min(2000)]
    );
    let has = |k: &str| {
        shown
            .lines()
            .any(|l| l.split_whitespace().any(|w| w.ends_with(k)))
    };
    assert!(has("t/k99") && has("t/k2300") && !has("t/k1200"), "{shown}");
    // the summary is always there, each figure once
    assert_eq!(shown.matches("2,400 requests").count(), 1, "{shown}");
    assert!(shown.contains("PutObject"));
    let whole = stdout(&sonde(t.path(), &["show", out, "--all"]));
    assert!(whole.contains("t/k1200 ") && !whole.contains("between these"));
    // its times are a log's, to the second: said, with what is not known
    assert!(shown.contains("its times are to the second"), "{shown}");
    assert!(!shown.contains("at once at most"), "{shown}");
}

#[test]
fn a_baseline_holds_a_program_whose_argument_changes_between_runs() {
    let t = tempfile::tempdir().unwrap();
    let monday = run_of(
        t.path(),
        "monday.sonde",
        "python etl.py --date 2026-11-09",
        "2026-11-09T02:00:00Z",
    );
    let tuesday = run_of(
        t.path(),
        "tuesday.sonde",
        "python etl.py --date 2026-11-10",
        "2026-11-10T02:00:00Z",
    );
    let set = sonde(
        t.path(),
        &["check", monday.to_str().unwrap(), "--set-baseline"],
    );
    assert_eq!(set.status.code(), Some(0), "{}", stderr(&set));
    // the next day's run is the same program, `etl`: Monday's baseline holds it
    let c = sonde(
        t.path(),
        &[
            "check",
            tuesday.to_str().unwrap(),
            "--baseline",
            "auto",
            "--config",
            &budget("max-requests = 100"),
            "-f",
            "json",
        ],
    );
    let err = stderr(&c);
    assert_eq!(c.status.code(), Some(0), "{err}");
    assert!(!err.contains("no baseline yet"), "{err}");
    let doc: serde_json::Value = serde_json::from_str(&stdout(&c)).unwrap();
    assert_eq!(doc["passed"], true, "{doc}");
    assert!(doc["noBaseline"].is_null(), "{doc}");
    // held to it by name: over it is "over its baseline", not "over budget"
    let c = sonde(
        t.path(),
        &[
            "check",
            tuesday.to_str().unwrap(),
            "--baseline",
            monday.to_str().unwrap(),
            "--config",
            &budget("tolerance = 0.0"),
            "-f",
            "github",
        ],
    );
    assert!(
        stdout(&c).contains("sonde: within its baseline"),
        "{}",
        stdout(&c)
    );
    // `check --init` names the program its file is for, as what its command
    // runs: a run with another argument is still that program's
    let cfg = t.path().join("sonde.toml");
    let init = sonde(
        t.path(),
        &[
            "check",
            tuesday.to_str().unwrap(),
            "--init",
            "--config",
            cfg.to_str().unwrap(),
        ],
    );
    assert_eq!(init.status.code(), Some(0), "{}", stderr(&init));
    let text = std::fs::read_to_string(&cfg).unwrap();
    let (name, runs) = (
        text.lines().find(|l| l.starts_with("name = ")).unwrap(),
        text.lines().find(|l| l.starts_with("runs = ")).unwrap(),
    );
    assert_eq!(
        name.trim_start_matches("name = "),
        runs.trim_start_matches("runs = "),
        "{text}"
    );
}

#[test]
fn a_check_of_trials_alone_has_no_failed_budget_inside_it() {
    let t = tempfile::tempdir().unwrap();
    let file = run_of(
        t.path(),
        "run.sonde",
        "python etl.py",
        "2026-11-09T02:00:00Z",
    );
    // a verdict kept in the folder's index
    let broke: Vec<sonde_analysis::trial::Trial> = serde_json::from_str(
        r#"[{"scenario":"slowdown","about":"503 SlowDown","standing":"broke","exit":1,"cleanExit":0,
            "faults":2,"retried":0,"droppedReads":0,"droppedWrites":2,"attempts":1,"requests":10,
            "cleanRequests":13,"leftUploads":0,"wroteTwice":0,"reasons":["exited 1"]}]"#,
    )
    .unwrap();
    sonde_analysis::trial::save(&file, &broke).unwrap();
    let c = sonde(t.path(), &["check", file.to_str().unwrap(), "-f", "json"]);
    assert_eq!(c.status.code(), Some(1), "{}{}", stdout(&c), stderr(&c));
    let doc: serde_json::Value = serde_json::from_str(&stdout(&c)).unwrap();
    assert_eq!(doc["passed"], false, "{doc}");
    assert_eq!(doc["check"]["rows"], serde_json::json!([]));
    assert_eq!(
        doc["check"]["passed"], true,
        "nothing was checked: nothing failed there"
    );
}

#[cfg(unix)]
#[test]
fn spark_submit_is_given_s3as_endpoint_and_tls_its_certificate() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    // a spark-submit that says what it was given
    let bin = t.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let said = t.path().join("said.txt");
    let fake = bin.join("spark-submit");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"arg $a\"; done > {0}\n\
             echo \"url $AWS_ENDPOINT_URL\" >> {0}\necho \"ca $AWS_CA_BUNDLE\" >> {0}\n\
             echo \"py $PYSPARK_SUBMIT_ARGS\" >> {0}\n",
            said.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = sonde(
        t.path(),
        &[
            "--url",
            "http://127.0.0.1:9",
            "run",
            "--tls",
            "--",
            fake.to_str().unwrap(),
            "--master",
            "local[2]",
            "job.py",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stderr(&o).contains("is given its endpoint with --conf spark.hadoop.fs.s3a.*"));
    let said = std::fs::read_to_string(&said).unwrap();
    let args: Vec<&str> = said
        .lines()
        .filter_map(|l| l.strip_prefix("arg "))
        .collect();
    // sonde's settings first, the command's own after them, as it gave them
    assert_eq!(args[0], "--conf");
    assert!(
        args[1].starts_with("spark.hadoop.fs.s3a.endpoint=http://127.0.0.1:"),
        "{said}"
    );
    assert!(args.contains(&"spark.hadoop.fs.s3a.path.style.access=true"));
    assert_eq!(&args[args.len() - 3..], ["--master", "local[2]", "job.py"]);
    assert!(!said.contains("secret.key"), "no key on a command line");
    // the SDKs get TLS and a bundle; the JVM the plain endpoint beside it
    assert!(said.contains("url https://127.0.0.1:"), "{said}");
    let ca = said.lines().find_map(|l| l.strip_prefix("ca ")).unwrap();
    assert!(
        std::fs::read_to_string(ca)
            .unwrap()
            .contains("BEGIN CERTIFICATE")
    );
    assert!(said.contains("py --conf spark.hadoop.fs.s3a.endpoint=http://"));
    let key = t.path().join("data/tls/key.pem");
    assert_eq!(
        std::fs::metadata(key).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn the_help_lists_eleven_commands_at_most() {
    let t = tempfile::tempdir().unwrap();
    let help = stdout(&sonde(t.path(), &["--help"]));
    let listed: Vec<&str> = help
        .lines()
        .filter(|l| l.starts_with("  ") && !l.trim_start().starts_with('-'))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|n| *n != "help")
        .collect();
    assert!(listed.len() <= 11, "{listed:?}");
}

/// The fix loop on recorded runs of one boto3 program: `show` says each
/// finding's saving, line and fix, and the change since the run before
/// (or since the run named with `--since`).
#[test]
fn a_fix_is_confirmed_with_what_it_saved_and_an_undone_one_is_new_again() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("data/runs");
    std::fs::create_dir_all(&dir).unwrap();
    let runs = [
        "etl-1-base",
        "etl-2-again",
        "etl-3-no-head",
        "etl-4-no-small",
        "etl-5-undone",
    ];
    for r in runs {
        let from = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../analysis/tests/fixtures")
            .join(format!("{r}.sonde"));
        // recorded where `sonde` runs, so that `show` alone takes them
        let mut text = String::new();
        std::io::Read::read_to_string(
            &mut flate2::read::MultiGzDecoder::new(std::fs::File::open(from).unwrap()),
            &mut text,
        )
        .unwrap();
        let (header, records) = text.split_once('\n').unwrap();
        let mut header: serde_json::Value = serde_json::from_str(header).unwrap();
        header["cwd"] = here().into();
        let mut gz = flate2::write::GzEncoder::new(
            std::fs::File::create(dir.join(format!("{r}.sonde"))).unwrap(),
            flate2::Compression::default(),
        );
        std::io::Write::write_all(&mut gz, format!("{header}\n{records}").as_bytes()).unwrap();
        gz.finish().unwrap();
    }
    let shown: Vec<String> = runs
        .iter()
        .map(|r| stdout(&sonde(t.path(), &["show", r])))
        .collect();
    // the head line names the SDK; where the time went; the first diagnosis
    // its saving (time of the run), line and fix; the others a line each
    let first = &shown[0];
    assert!(
        first.contains("91 requests (73 operations) from boto3 1.44 to moto"),
        "{first}"
    );
    for said in [
        // what limits it, first
        "\n  limited by round trips one after another: 65% of the run's time in 91 requests, about one at a time (median 3.3 ms)\n  first request to last 739 ms",
        "  first request to last 739 ms: your program's own 250 ms (34%) · waiting on the store 489 ms (91 requests, median 3.3 ms)",
        // dropping the HEADs first, the GETs left sent at once with it (36.0:
        // one chain of every line's requests, "85 requests … 8 at once")
        "· 20 objects under etl-bucket/run/in/ were checked with HEAD and then read with GET: the GET alone answers both\n    saving: ≈121 ms of 739 ms attributed (16%)",
        "    also: and send the other 20 requests 8 at once",
        "    at etl.py:19 <module> (20 requests)",
        "    fix for boto3:",
        "      obj = s3.get_object(Bucket=b, Key=k)",
        // each loop of its own line and shape of key, a finding of its own
        "· 18 requests like etl-bucket/run/out/small-0.bin ran one after another for 137 ms",
        "· 11 requests like etl-bucket/run/in/part-009.json ran one after another for 55 ms",
        // what it adds after those above it (35.0: alone, 50 ms)
        " · ≈9.7 ms of 739 ms attributed (1%) after the changes above (at etl.py:33 <module>)",
    ] {
        assert!(first.contains(said), "no {said:?} in:\n{first}");
    }
    // findings first, then one table: no other table by default
    assert!(first.find("saving:").unwrap() < first.find("operations  ").unwrap());
    assert!(
        // (the time line's "waiting on the store" alone: no comparison's)
        !first.contains("first byte") && first.matches("waiting on").count() == 1,
        "{first}"
    );
    assert!(!first.contains("since the run before"), "{first}");
    assert!(!first.contains("time (attributed)"), "{first}");
    // with --all, who in the program sent what, and where the slowest went
    let all = stdout(&sonde(t.path(), &["show", runs[0], "--all"]));
    for said in [
        "caller              requests  bytes                time (attributed)  errors  findings",
        "etl.py:29 <module>  7         24.0 MiB ↑ 611 B ↓   164 ms",
        "etl.py:22 <module>  20        40.0 KiB ↓           68 ms                      2",
        "  the slowest 5 requests (",
    ] {
        assert!(all.contains(said), "no {said:?} in:\n{all}");
    }
    assert!(shown[1].contains("since the run before (etl-1-base)"));
    let third = &shown[2];
    assert!(
        third.contains("✓ fixed  20 objects under etl-bucket/run/in/ were checked with HEAD and then read with GET: the GET alone answers both · 20 fewer requests ("),
        "{third}"
    );
    assert!(third.contains("  requests 91 → 71 (-22%)"), "{third}");
    // the run's time said once, for the run: the two runs before it took
    // 397 ms apart (two runs that far apart differ within 2.46 times that),
    // so what it moved by is not told from that
    assert!(
        third.contains("since the run before (etl-2-again) · time ")
            && third.contains(" · its runs vary by 975 ms: within noise"),
        "{third}"
    );
    assert!(
        shown[3].contains("✓ fixed  6 files under 5 MiB"),
        "{}",
        shown[3]
    );
    assert!(
        shown[4].contains("! new    20 objects under etl-bucket/run/in/ were checked"),
        "{}",
        shown[4]
    );

    // show alone: the newest run against the one before, an undone fix new again
    let c = stdout(&sonde(t.path(), &["show"]));
    assert!(c.contains("since the run before (etl-4-no-small)"), "{c}");
    assert!(c.contains("! new    6 files under 5 MiB"), "{c}");
    // since a run named: the kinds that moved too
    let c = stdout(&sonde(
        t.path(),
        &["show", "etl-3-no-head", "--since", "etl-2-again"],
    ));
    assert!(c.contains("since etl-2-again · time "), "{c}");
    assert!(c.contains("✓ fixed  20 objects"), "{c}");
    assert!(c.contains("  HeadObject "), "{c}");
    let j: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &[
            "show",
            "etl-3-no-head",
            "--since",
            "etl-2-again",
            "-f",
            "json",
        ],
    )))
    .unwrap();
    let fixed = &j["since"]["findings"][0];
    assert_eq!(fixed["state"], "fixed", "{j}");
    assert_eq!(fixed["predicted"]["requests"], 20);
    assert_eq!(fixed["savedRequests"], 20);
    assert!(j["since"]["change"].get("findings").is_none(), "{j}");
    // a program's first run has nothing before it
    let none = sonde(t.path(), &["show", "etl-1-base"]);
    assert_eq!(none.status.code(), Some(0));
    assert!(
        !stdout(&none).contains("since the run before"),
        "{}",
        stdout(&none)
    );
    // show says in JSON what it says in text: the change since the run before
    let j: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", "etl-3-no-head", "-f", "json"],
    )))
    .unwrap();
    assert_eq!(
        j["since"]["findings"][0]["state"], "fixed",
        "{}",
        j["since"]
    );
    let j: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", "etl-3-no-head", "-f", "json"],
    )))
    .unwrap();
    assert_eq!(
        j["since"]["findings"][0]["state"], "fixed",
        "{}",
        j["since"]
    );

    // a run that crashed is compared with nothing, and the next with the run before it
    let mut fixture = String::new();
    std::io::Read::read_to_string(
        &mut flate2::read::MultiGzDecoder::new(
            std::fs::File::open(dir.join("etl-3-no-head.sonde")).unwrap(),
        ),
        &mut fixture,
    )
    .unwrap();
    let (header, records) = fixture.split_once('\n').unwrap();
    let mut header: serde_json::Value = serde_json::from_str(header).unwrap();
    header["created"] = "2030-01-01T00:00:00Z".into();
    let crashed = dir.join("etl-6-crashed.sonde");
    std::fs::write(&crashed, format!("{header}\n{records}")).unwrap();
    sonde_analysis::index::set(&crashed, sonde_analysis::index::Change::Exit(3));
    let s = stdout(&sonde(t.path(), &["show", "etl-6-crashed"]));
    assert!(s.contains("the run failed (exit 3); not compared"), "{s}");
    assert!(!s.contains("fixed"), "{s}");
    let c = stdout(&sonde(
        t.path(),
        &["show", "etl-6-crashed", "--since", "etl-5-undone"],
    ));
    assert!(
        c.contains("a run compared failed (exit 3); their findings are not compared"),
        "{c}"
    );
    assert!(!c.contains("✓ fixed"), "{c}");
}

/// A finding the project keeps on purpose carries why in every output of
/// `show` and `check`: an agent and a reviewer read it and leave it.
#[test]
fn an_expected_finding_says_why_in_every_output() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("data/runs");
    std::fs::create_dir_all(&dir).unwrap();
    let run = dir.join("etl-1-base.sonde");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../analysis/tests/fixtures/etl-1-base.sonde"),
        &run,
    )
    .unwrap();
    let why = "one at a time on purpose: the store limits us";
    std::fs::write(
        t.path().join("sonde.toml"),
        format!(
            "[program]\nname = \"etl\"\nruns = \"etl\"\n[check]\nmax-requests = 100000\n[check.findings]\n\"obs.serial|etl-bucket/run/out/small-{{n}}.bin|write|etl.py <module>\" = {why:?}\n"
        ),
    )
    .unwrap();
    let here = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(args)
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
        stdout(&o)
    };
    let file = run.to_str().unwrap();
    let shown: serde_json::Value =
        serde_json::from_str(&here(&["show", file, "-f", "json"])).unwrap();
    // on its diagnosis, by identity: only that one
    let expected: Vec<&serde_json::Value> = shown["diagnoses"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d.get("expected"))
        .collect();
    assert_eq!(expected.len(), 1, "{}", shown["diagnoses"]);
    assert_eq!(expected[0].as_object().unwrap().len(), 1, "{expected:?}");
    // the diagnosis kept on purpose is the last to act on, not the first
    // (an agent applies `diagnoses[0]`)
    let diagnoses = shown["diagnoses"].as_array().unwrap();
    assert!(diagnoses.len() > 1, "{}", shown["diagnoses"]);
    assert!(diagnoses[0].get("expected").is_none(), "{}", diagnoses[0]);
    assert!(diagnoses.last().unwrap().get("expected").is_some());
    let id = "obs.serial|etl-bucket/run/out/small-{n}.bin|write|etl.py <module>";
    assert_eq!(expected[0][id], why);
    assert!(here(&["show", file]).contains(&format!("expected: {why}")));
    let checked: serde_json::Value =
        serde_json::from_str(&here(&["check", file, "-f", "json"])).unwrap();
    assert_eq!(checked["check"]["expected"][0]["expected"], why);
    assert_eq!(checked["check"]["expected"][0]["identity"], id);
    assert!(here(&["check", file]).contains(&format!("(expected: {why})")));
    let md = here(&["check", file, "-f", "markdown"]);
    assert!(md.contains("**Expected** (sonde.toml)"), "{md}");
    assert!(md.contains(&format!("expected: {why}")), "{md}");
    // a warning kept on purpose is a notice, never a warning
    let gh = here(&["check", file, "-f", "github"]);
    let line = gh.lines().find(|l| l.contains("(expected: ")).unwrap();
    assert!(line.starts_with("::notice "), "{gh}");
    assert!(line.contains(why), "{gh}");
}

/// `[check] expect` names findings by identity: words of a finding's text,
/// or a kind sonde does not find, are a mistake in sonde.toml.
#[test]
fn an_expect_that_is_no_findings_identity_is_a_usage_error() {
    let t = tempfile::tempdir().unwrap();
    let run = run_of(
        t.path(),
        "run.sonde",
        "python etl.py",
        "2026-11-09T02:00:00Z",
    );
    let cfg = t.path().join("sonde.toml");
    for (expect, ok) in [
        ("obs.hot", true),
        ("obs.hot|b/jobs/1794558464595/x", true),
        ("read again", false),
        ("obs.retried", false),
    ] {
        std::fs::write(
            &cfg,
            format!("[check]\nmax-requests = 100000\n[check.findings]\n{expect:?} = \"kept\"\n"),
        )
        .unwrap();
        let c = sonde(
            t.path(),
            &[
                "check",
                run.to_str().unwrap(),
                "--config",
                cfg.to_str().unwrap(),
            ],
        );
        if ok {
            assert_eq!(c.status.code(), Some(0), "{expect}: {}", stderr(&c));
        } else {
            assert_eq!(c.status.code(), Some(64), "{expect}");
            assert!(
                stderr(&c).contains("is not a finding's identity"),
                "{}",
                stderr(&c)
            );
        }
    }
}

#[test]
fn an_import_says_what_it_left_out_and_no_time_it_does_not_have() {
    let t = tempfile::tempdir().unwrap();
    // CloudTrail, one event a line: a cut line and another service's event
    let trail = t.path().join("trail.json");
    std::fs::write(
        &trail,
        [
            r#"{"eventTime":"2031-02-06T00:00:01Z","eventSource":"s3.amazonaws.com","eventName":"GetObject","requestParameters":{"bucketName":"lake","key":"a"}}"#,
            r#"{"eventTime":"2031-02-06T00:00:02Z","eventSource":"ec2.amazonaws.com","eventName":"RunInstances"}"#,
            r#"{"eventTime":"2031-02-06T00:00:03Z","eventSource":"s3.amaz"#,
        ]
        .join("\n"),
    )
    .unwrap();
    let o = sonde(t.path(), &["import", trail.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let err = stderr(&o);
    assert!(err.contains("1 line could not be read"), "{err}");
    assert!(err.contains("1 event left out"), "{err}");
    // no latency in CloudTrail: no p95, no waiting (a run of a few
    // requests has its table with --all)
    let run = std::fs::read_dir(t.path().join("data/runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "sonde"))
        .unwrap();
    let table = stdout(&sonde(t.path(), &["show", run.to_str().unwrap(), "--all"]));
    let row = table.lines().find(|l| l.starts_with("GetObject ")).unwrap();
    assert!(row.contains('—') && !row.contains(" ms"), "{table}");
    // 39.0: `--by` says it too, and its JSON is null, not 0 ms
    for by in ["key", "prefix", "caller"] {
        let split = stdout(&sonde(
            t.path(),
            &["show", run.to_str().unwrap(), "--by", by],
        ));
        assert!(
            split.contains('—') && !split.contains(" ms"),
            "{by}: {split}"
        );
        let o = sonde(
            t.path(),
            &["show", run.to_str().unwrap(), "--by", by, "-f", "json"],
        );
        let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
        let rows = j["split"]["rows"]
            .as_array()
            .unwrap_or_else(|| panic!("{j}"));
        assert!(!rows.is_empty(), "{by}: {j}");
        for r in rows {
            assert!(r["p50Ms"].is_null() && r["p99Ms"].is_null(), "{by}: {r}");
        }
    }
    // an access log to the second: its waiting would be sonde's spreading
    let log = t.path().join("two.log");
    std::fs::write(&log, A_LOG_LINE.repeat(2)).unwrap();
    let o = sonde(t.path(), &["import", log.to_str().unwrap()]);
    let shown = stderr(&o);
    assert!(!shown.contains(", waiting"), "{shown}");
    assert!(shown.contains("so the waiting, is not known"), "{shown}");
}

/// 35.0.1's exit codes (docs/cli.md#exit-codes): a flag's value wrong is a
/// usage error (64, not 70); what could not be done is 70 (an endpoint
/// not saved).
#[test]
fn exit_codes_say_a_flag_wrong_and_what_could_not_be_done() {
    let t = tempfile::tempdir().unwrap();
    let empty = t.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let run = demo_run(t.path());
    let o = sonde(t.path(), &["replay", &run, "-e", "demo", "--prefix", "/"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(stderr(&o).contains("a prefix of its own"), "{}", stderr(&o));
    // an endpoint the configuration could not take (its folder read-only;
    // not to root, which writes there all the same)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let config = t.path().join("config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o555)).unwrap();
        let root = std::fs::File::create(config.join("probe")).is_ok();
        if !root {
            let o = sonde(
                t.path(),
                &["endpoints", "add", "x", "https://s3.example.com"],
            );
            assert_eq!(o.status.code(), Some(70), "{}", stderr(&o));
        }
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn an_endpoint_id_taken_is_refused_and_test_says_how_to_name_one() {
    let t = tempfile::tempdir().unwrap();
    let add = |id: &str, more: &[&str]| {
        let mut args = vec!["endpoints", "add", id, "http://127.0.0.1:9"];
        args.extend(more);
        sonde(t.path(), &args)
    };
    assert_eq!(add("a", &[]).status.code(), Some(0));
    let again = add("a", &[]);
    assert_eq!(again.status.code(), Some(64));
    assert!(stderr(&again).contains("--replace"), "{}", stderr(&again));
    assert_eq!(add("a", &["--replace"]).status.code(), Some(0));
    assert_eq!(add("b", &[]).status.code(), Some(0));
    // two: named by its argument, not --endpoint
    let o = sonde(t.path(), &["endpoints", "test"]);
    assert_eq!(o.status.code(), Some(64));
    assert!(
        stderr(&o).contains("`sonde endpoints test ID` (a, b)"),
        "{}",
        stderr(&o)
    );
    let o = sonde(t.path(), &["endpoints", "test", "c"]);
    assert_eq!(o.status.code(), Some(64));
    assert!(
        stderr(&o).contains("the configured ones are a, b"),
        "{}",
        stderr(&o)
    );
    // removed as the app removes one (34.4.1's CLI could not): one left,
    // and nothing to name
    let o = sonde(t.path(), &["endpoints", "remove", "b"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let o = sonde(t.path(), &["endpoints", "remove", "b"]);
    assert_eq!(o.status.code(), Some(64));
    let listed = stdout(&sonde(t.path(), &["endpoints", "list", "-f", "json"]));
    let ids: Vec<String> = serde_json::from_str::<serde_json::Value>(&listed)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, ["a"]);
    // nothing answers there: the next step says the address, not the keys
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["endpoints", "test"])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .env("AWS_ACCESS_KEY_ID", "AKIDEXAMPLE")
        .env("AWS_SECRET_ACCESS_KEY", "secret")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(70), "{}", stderr(&o));
    assert!(
        stdout(&o).contains("next: nothing answered at http://127.0.0.1:9"),
        "{}",
        stdout(&o)
    );
    // none configured: what records then, not an empty table
    let empty = tempfile::tempdir().unwrap();
    let listed = stdout(&sonde(empty.path(), &["endpoints", "list"]));
    assert!(
        listed.starts_with(
            "no endpoint configured: `sonde run` records through the AWS default chain"
        ),
        "{listed}"
    );
    // a profile this machine does not have: said as the credentials it is
    // (34.5.0 said nothing answered), with the endpoint's own URL
    let o = sonde(
        t.path(),
        &[
            "endpoints",
            "add",
            "c",
            "http://127.0.0.1:9",
            "--profile",
            "nowhere",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let o = sonde(t.path(), &["endpoints", "test", "c"]);
    assert_eq!(o.status.code(), Some(70), "{}", stderr(&o));
    let next = stdout(&o);
    assert!(
        next.contains("next: sonde found no credentials for c"),
        "{next}"
    );
    assert!(
        next.contains("`sonde endpoints add c http://127.0.0.1:9/ --profile NAME --replace`")
            || next.contains("`sonde endpoints add c http://127.0.0.1:9 --profile NAME --replace`"),
        "{next}"
    );
}

/// `sonde` run from the folder `cwd`, its data and settings in `dirs`.
/// A program in `cwd` that sends one request through sonde, signed as
/// sonde told it (`sh get.sh`): a run that reached sonde.
fn one_request(cwd: &Path) -> [&'static str; 2] {
    std::fs::write(
        cwd.join("get.sh"),
        "curl -s -o /dev/null --aws-sigv4 aws:amz:us-east-1:s3 --user \"$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY\" \"$AWS_ENDPOINT_URL/demo/reports/2026-q1.csv\"\n",
    )
    .unwrap();
    ["sh", "get.sh"]
}

fn sonde_in(dirs: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(args)
        .current_dir(cwd)
        .env("SONDE_CONFIG_DIR", dirs.join("config"))
        .env("SONDE_DATA_DIR", dirs.join("data"))
        .no_aws(dirs)
        .output()
        .unwrap()
}

/// 24.0's `check` alone passed over a run written with `-o` from this very
/// folder and checked another program's run: a run the runs folder lists
/// is a run like its own.
#[test]
fn check_alone_takes_a_run_written_elsewhere_from_this_folder() {
    let t = tempfile::tempdir().unwrap();
    let (r, b, out) = (t.path().join("r"), t.path().join("b"), t.path().join("out"));
    for d in [&r, &b, &out] {
        std::fs::create_dir_all(d).unwrap();
    }
    // another program's run, in the runs folder
    let o = sonde_in(t.path(), &b, &["run", "--demo", "--", "sh", "-c", "exit 0"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let mv = out.join("mv.sonde");
    let o = sonde_in(
        t.path(),
        &r,
        &[
            &["run", "--demo", "-o", mv.to_str().unwrap(), "--"][..],
            &one_request(&r),
        ]
        .concat(),
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let ck = sonde_in(
        t.path(),
        &r,
        &["check", "--config", &budget("max-requests = 100")],
    );
    assert_eq!(ck.status.code(), Some(0), "{}{}", stdout(&ck), stderr(&ck));
    assert!(
        stderr(&ck).contains("the newest run of program `get` recorded in this folder"),
        "{}",
        stderr(&ck)
    );
    // and by its name in sonde.toml
    std::fs::write(r.join("sonde.toml"), "[program]\nname = \"get\"\n").unwrap();
    let shown = sonde_in(t.path(), &r, &["show", "-f", "json"]);
    assert_eq!(shown.status.code(), Some(0), "{}", stderr(&shown));
    let doc: serde_json::Value = serde_json::from_str(&stdout(&shown)).unwrap();
    assert_eq!(doc["run"]["command"], "sh get.sh", "{doc}");
}

/// 19.0 passed `check --program-exit 3` "within budget": a run whose
/// program failed fails its check in every format, by the exit the run
/// kept; and it is no baseline, nor `--init`'s source.
#[test]
fn check_fails_a_run_whose_program_failed() {
    let t = tempfile::tempdir().unwrap();
    let w = t.path().join("w");
    std::fs::create_dir_all(&w).unwrap();
    let ok = sonde_in(t.path(), &w, &["run", "--demo", "--", "true"]);
    assert_eq!(ok.status.code(), Some(0), "{}", stderr(&ok));
    let cfg = budget("max-requests = 100");
    let budget = ["--config", cfg.as_str()];
    // the flag is gone: the run keeps the exit
    let c = sonde_in(
        t.path(),
        &w,
        &[&["check", "--program-exit", "3"][..], &budget].concat(),
    );
    assert_eq!(c.status.code(), Some(64), "{}", stdout(&c));
    // the run kept that its program failed
    let failed = sonde_in(t.path(), &w, &["run", "--demo", "--", "sh", "-c", "exit 3"]);
    assert_eq!(failed.status.code(), Some(3), "{}", stderr(&failed));
    for format in ["text", "json", "markdown", "github"] {
        let c = sonde_in(
            t.path(),
            &w,
            &[&["check", "-f", format][..], &budget].concat(),
        );
        assert_eq!(c.status.code(), Some(1), "{format}: {}", stdout(&c));
        assert!(
            stdout(&c).contains("the program failed (exit 3)"),
            "{format}: {}",
            stdout(&c)
        );
        if format == "markdown" {
            assert!(
                stdout(&c).contains("> ❌ **The program failed** (exit 3)"),
                "{}",
                stdout(&c)
            );
        }
        if format == "json" {
            let j: serde_json::Value = serde_json::from_str(&stdout(&c)).unwrap();
            assert_eq!(j["passed"], false);
            assert_eq!(j["programExit"], 3);
            assert!(j["reason"].as_str().unwrap().contains("exit 3"), "{j}");
        }
    }
    // without a budget too: the exit is what it is held to
    let c = sonde_in(t.path(), &w, &["check"]);
    assert_eq!(c.status.code(), Some(1), "{}{}", stdout(&c), stderr(&c));
    for refused in [&["check", "--set-baseline"][..], &["check", "--init"]] {
        let c = sonde_in(t.path(), &w, refused);
        assert_eq!(c.status.code(), Some(64), "{refused:?}: {}", stderr(&c));
        assert!(
            stderr(&c).contains("the run failed (exit 3)"),
            "{}",
            stderr(&c)
        );
    }
    assert!(!w.join("sonde.toml").exists());
}

/// 19.0's `check` alone took the newest run of any program: another
/// program's run passed this one's budget. It takes the newest run of
/// `[program] name`, else of a program recorded in this folder, and says
/// which; never another's.
#[test]
fn check_alone_takes_this_programs_newest_run_never_anothers() {
    let t = tempfile::tempdir().unwrap();
    let (a, b, c) = (t.path().join("a"), t.path().join("b"), t.path().join("c"));
    for d in [&a, &b, &c] {
        std::fs::create_dir_all(d).unwrap();
    }
    let r = sonde_in(
        t.path(),
        &a,
        &[&["run", "--demo", "--"][..], &one_request(&a)].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    // another program, later, elsewhere
    let r = sonde_in(t.path(), &b, &["run", "--demo", "--", "sh", "-c", "exit 3"]);
    assert_eq!(r.status.code(), Some(3));
    let ck = sonde_in(
        t.path(),
        &a,
        &["check", "--config", &budget("max-requests = 100")],
    );
    assert_eq!(ck.status.code(), Some(0), "{}{}", stdout(&ck), stderr(&ck));
    assert!(
        stderr(&ck).contains("the newest run of program `get` recorded in this folder"),
        "{}",
        stderr(&ck)
    );
    // (named once, first in what check writes)
    let taken = stdout(&ck)
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("run "))
        .and_then(|l| l.split(" · ").next())
        .unwrap()
        .to_string();
    assert!(
        !stderr(&ck).contains(&taken),
        "the path said twice: {}",
        stderr(&ck)
    );
    // show and share take the same run: this folder's, not the newest
    let shown = sonde_in(t.path(), &a, &["show", "-f", "json"]);
    let doc: serde_json::Value = serde_json::from_str(&stdout(&shown)).unwrap();
    assert_eq!(doc["run"]["command"], "sh get.sh", "{doc}");
    // nothing recorded here: none taken (27.0 took the newest of any
    // program, said only on stderr), and what to do
    for cmd in [
        &["check", "--config", &budget("max-requests = 100")][..],
        &["show"],
    ] {
        let o = sonde_in(t.path(), &c, cmd);
        assert_eq!(o.status.code(), Some(64), "{cmd:?}: {}", stdout(&o));
        let err = stderr(&o);
        assert!(
            err.contains("no run recorded in this folder")
                && err.contains("program `sh`")
                && err.contains("`sonde runs` lists them"),
            "{err}"
        );
    }
    // and this folder's sonde.toml is not the budget of another program's run
    std::fs::write(c.join("sonde.toml"), "[check]\nmax-requests = 0\n").unwrap();
    let runs: serde_json::Value =
        serde_json::from_str(&stdout(&sonde_in(t.path(), &c, &["runs", "-f", "json"]))).unwrap();
    let other = runs
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["program"] == "sh")
        .and_then(|r| r["path"].as_str())
        .unwrap_or_else(|| panic!("{runs}"))
        .to_string();
    let ck = sonde_in(t.path(), &c, &["check", &other]);
    let err = stderr(&ck);
    assert!(
        err.contains("recorded outside the folder of")
            && err.contains("its [check] is not applied"),
        "{err}"
    );
    assert!(!stdout(&ck).contains("≤ 0"), "{}", stdout(&ck));
    assert_eq!(ck.status.code(), Some(1), "the run failed: {}", stdout(&ck));
    std::fs::remove_file(c.join("sonde.toml")).unwrap();
    // a project's name for its program: given to the commands that run it,
    // not to another command run here
    std::fs::write(
        c.join("sonde.toml"),
        "[program]\nname = \"fetch\"\nruns = \"get\"\n[check]\nmax-requests = 100\n",
    )
    .unwrap();
    let r = sonde_in(
        t.path(),
        &c,
        &[&["run", "--demo", "--"][..], &one_request(&c)].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let r = sonde_in(t.path(), &c, &["run", "--demo", "--", "sh", "-c", "exit 0"]);
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let listed: serde_json::Value =
        serde_json::from_str(&stdout(&sonde(t.path(), &["runs", "-f", "json"]))).unwrap();
    assert_eq!(
        (listed[0]["program"].as_str(), listed[1]["program"].as_str()),
        (Some("sh"), Some("fetch")),
        "{listed}"
    );
    let ck = sonde_in(t.path(), &c, &["check"]);
    assert_eq!(ck.status.code(), Some(0), "{}", stderr(&ck));
    assert!(
        stderr(&ck).contains("the newest run of program `fetch` ([program] name in sonde.toml)"),
        "{}",
        stderr(&ck)
    );
    std::fs::write(
        c.join("sonde.toml"),
        "[program]\nname = \"etl\"\nruns = \"etl\"\n[check]\nmax-requests = 100\n",
    )
    .unwrap();
    let ck = sonde_in(t.path(), &c, &["check"]);
    assert_eq!(ck.status.code(), Some(64));
    assert!(
        stderr(&ck).contains("no run of program `etl`"),
        "{}",
        stderr(&ck)
    );
}

/// `--init` names the action at this sonde's major version.
#[test]
fn check_init_names_the_action_at_this_major_version() {
    let t = tempfile::tempdir().unwrap();
    let r = sonde_in(
        t.path(),
        t.path(),
        &[&["run", "--demo", "--"][..], &one_request(t.path())].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let c = sonde_in(t.path(), t.path(), &["check", "--init"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let major = env!("CARGO_PKG_VERSION").split('.').next().unwrap();
    assert!(
        stderr(&c).contains(&format!("uses: hxddh/sonde@v{major}\n")),
        "{}",
        stderr(&c)
    );
    // the command as one YAML string (`a: b` no mapping), the store too
    assert!(
        stderr(&c).contains("          run: \"sh get.sh\"\n          run-args: \"-e demo\"\n"),
        "{}",
        stderr(&c)
    );
}

/// 35.0's review: `--init` on a later run of a program with a baseline said
/// the later run's limit (`maxRequests`), not the baseline's that `check`
/// holds it to.
#[test]
fn check_init_says_the_baseline_s_limit() {
    let t = tempfile::tempdir().unwrap();
    let init = |t: &Path| {
        let c = sonde_in(t, t, &["check", "--init", "-f", "json"]);
        assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
        let doc: serde_json::Value = serde_json::from_slice(&c.stdout).unwrap();
        let toml = std::fs::read_to_string(t.join("sonde.toml")).unwrap();
        // (38.0: max-errors said as it is written)
        assert_eq!(doc["maxErrors"], 0, "{doc}");
        std::fs::remove_file(t.join("sonde.toml")).unwrap();
        (doc["maxRequests"].as_u64().unwrap(), toml)
    };
    let r = sonde_in(
        t.path(),
        t.path(),
        &[&["run", "--demo", "--"][..], &one_request(t.path())].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    // the first run: the program's baseline, set by --init
    let (first, toml) = init(t.path());
    assert!(
        // (38.0: its 10% of room rounded up, one request at least)
        toml.contains("set by --init") && toml.contains("max-requests = 2\n"),
        "{toml}"
    );
    // a later run of the same program, sending twelve times as many
    let line = std::fs::read_to_string(t.path().join("get.sh")).unwrap();
    std::fs::write(t.path().join("get.sh"), line.repeat(12)).unwrap();
    let r = sonde_in(t.path(), t.path(), &["run", "--demo", "--", "sh", "get.sh"]);
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let (later, toml) = init(t.path());
    assert_eq!(later, first, "held to the baseline's figures");
    assert!(toml.contains("the baseline set for the program"), "{toml}");
    // (37.0: its limit the baseline's too)
    assert!(toml.contains("\nmax-requests = 2\n"), "{toml}");
    // 35.0.1 said the later run, over that baseline, passed the file it
    // wrote; `check` then failed it. Said over, in text and JSON
    let c = sonde_in(t.path(), t.path(), &["check", "--init", "-f", "json"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let doc: serde_json::Value = serde_json::from_slice(&c.stdout).unwrap();
    assert!(
        doc["overBaseline"]
            .as_array()
            .is_some_and(|o| o.iter().any(|w| w == "requests")),
        "{doc}"
    );
    std::fs::remove_file(t.path().join("sonde.toml")).unwrap();
    let c = sonde_in(t.path(), t.path(), &["check", "--init"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    assert!(
        stderr(&c).contains("a [check] this run fails (")
            && stderr(&c).contains("over its baseline (requests"),
        "{}",
        stderr(&c)
    );
    let c = sonde_in(t.path(), t.path(), &["check"]);
    assert_eq!(c.status.code(), Some(1), "{}", stdout(&c));
    assert!(stdout(&c).contains("over its baseline"), "{}", stdout(&c));
}

/// 35.0.1's `check --init` took a budget or a baseline given with it and
/// wrote neither: the file held the next run to another than the one asked.
#[test]
fn check_init_refuses_a_limit_or_a_baseline_it_would_not_write() {
    let t = tempfile::tempdir().unwrap();
    let r = sonde_in(
        t.path(),
        t.path(),
        &[&["run", "--demo", "--"][..], &one_request(t.path())].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    for flags in [&["--baseline", "auto"][..], &["--set-baseline"]] {
        let c = sonde_in(
            t.path(),
            t.path(),
            &[&["check", "--init"][..], flags].concat(),
        );
        assert_eq!(c.status.code(), Some(64), "{flags:?}: {}", stderr(&c));
        assert!(
            stderr(&c).contains(&format!("not {}: edit the file it writes", flags[0])),
            "{}",
            stderr(&c)
        );
        assert!(!t.path().join("sonde.toml").exists());
    }
    // the tolerance is the file's to change (36.0: no flag): its default is not written
    let c = sonde_in(t.path(), t.path(), &["check", "--init"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let toml = std::fs::read_to_string(t.path().join("sonde.toml")).unwrap();
    assert!(!toml.contains("tolerance ="), "{toml}");
}

/// 35.0.1's `--set-baseline` fetched the baseline sonde.toml names first:
/// a store that did not answer kept the run from being made one.
#[test]
fn set_baseline_fetches_no_baseline() {
    let t = tempfile::tempdir().unwrap();
    let r = sonde_in(
        t.path(),
        t.path(),
        &[&["run", "--demo", "--"][..], &one_request(t.path())].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    std::fs::write(
        t.path().join("sonde.toml"),
        "[check]\nbaseline = \"https://127.0.0.1:9/main.sonde\"\n",
    )
    .unwrap();
    let c = sonde_in(t.path(), t.path(), &["check", "--set-baseline"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    assert!(stderr(&c).contains("baseline for `get`"), "{}", stderr(&c));
    let c = sonde_in(
        t.path(),
        t.path(),
        &[
            "check",
            "--set-baseline",
            "--baseline",
            "https://127.0.0.1:9/other.sonde",
        ],
    );
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
}

/// 35.0.1's `check --init` of a proxy left listening (a run of no command)
/// wrote a file `check` never applied (the run named no folder), with
/// `baseline = "auto"` for a program it is not. The file it writes holds
/// the run, recorded now or before.
#[test]
fn check_init_of_a_listening_proxy_writes_a_file_check_applies() {
    let t = tempfile::tempdir().unwrap();
    let r = sonde_in(
        t.path(),
        t.path(),
        &[&["run", "--demo", "--"][..], &one_request(t.path())].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let run = std::fs::read_dir(t.path().join("data/runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "sonde"))
        .unwrap();
    let rewrite = |cwd: Option<&Path>| {
        // (written as a run is, gzipped; read back plain or not)
        let bytes = std::fs::read(&run).unwrap();
        let mut text = String::new();
        if bytes.starts_with(&[0x1f, 0x8b]) {
            std::io::Read::read_to_string(
                &mut flate2::read::MultiGzDecoder::new(&bytes[..]),
                &mut text,
            )
            .unwrap();
        } else {
            text = String::from_utf8(bytes).unwrap();
        }
        let (head, rest) = text.split_once('\n').unwrap();
        let mut h: serde_json::Value = serde_json::from_str(head).unwrap();
        let o = h.as_object_mut().unwrap();
        o.remove("command");
        o.remove("git");
        match cwd {
            Some(d) => o.insert("cwd".into(), d.to_string_lossy().into_owned().into()),
            None => o.remove("cwd"),
        };
        std::fs::write(&run, format!("{h}\n{rest}")).unwrap();
    };
    // as `run --listen` records it now: in the folder it was started in
    rewrite(Some(t.path()));
    let c = sonde_in(t.path(), t.path(), &["check", "--init"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let toml = std::fs::read_to_string(t.path().join("sonde.toml")).unwrap();
    assert!(
        toml.contains("max-requests = ") && !toml.contains("\nbaseline = \"auto\""),
        "{toml}"
    );
    let c = sonde_in(t.path(), t.path(), &["check"]);
    assert_eq!(c.status.code(), Some(0), "{}{}", stdout(&c), stderr(&c));
    assert!(
        !stderr(&c).contains("is not applied") && stdout(&c).contains("within budget"),
        "{}{}",
        stdout(&c),
        stderr(&c)
    );
    // as it was recorded before 35.1: no folder named
    rewrite(None);
    let c = sonde_in(t.path(), t.path(), &["check", run.to_str().unwrap()]);
    assert_eq!(c.status.code(), Some(0), "{}{}", stdout(&c), stderr(&c));
    assert!(
        !stderr(&c).contains("is not applied") && stdout(&c).contains("within budget"),
        "{}{}",
        stdout(&c),
        stderr(&c)
    );
}

/// 34.8.0's review: `check --init` wrote a command's secret into the step
/// and the `sonde.toml`, both made to be committed.
#[test]
fn check_init_writes_no_secret_of_the_command() {
    let t = tempfile::tempdir().unwrap();
    let r = sonde_in(
        t.path(),
        t.path(),
        &[
            &["run", "--demo", "--"][..],
            &one_request(t.path()),
            &["--password=hunter2", "--where=a: b"],
        ]
        .concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let c = sonde_in(t.path(), t.path(), &["check", "--init"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let text = stderr(&c);
    // (an argument with a space is quoted as the platform's shell quotes it)
    let (q, yq) = if cfg!(windows) {
        ("\"", "\\\"")
    } else {
        ("'", "'")
    };
    assert!(
        text.contains(&format!(
            "          run: \"sh get.sh --password=… {yq}--where=a: b{yq}\"\n"
        )) && text.contains(
            "replace each `…` in run: with $NAME and add NAME: ${{ secrets.NAME }} under env:"
        ),
        "{text}"
    );
    let toml = std::fs::read_to_string(t.path().join("sonde.toml")).unwrap();
    assert!(
        !text.contains("hunter2") && !toml.contains("hunter2"),
        "{text}{toml}"
    );
    std::fs::remove_file(t.path().join("sonde.toml")).unwrap();
    let c = sonde_in(t.path(), t.path(), &["check", "--init", "-f", "json"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    let doc: serde_json::Value = serde_json::from_slice(&c.stdout).unwrap();
    assert_eq!(
        doc["command"],
        format!("sh get.sh --password=… {q}--where=a: b{q}"),
        "{doc}"
    );
    assert_eq!(doc["hidden"], true, "{doc}");
}

/// The program that reads one hour's partition, as an hourly job does.
const HOURLY: &str = r#"
import os, boto3
s3 = boto3.client("s3")
hour = os.environ["H"]
key = f"in/year=2026/month=11/day=13/hour={hour}/conf.json"
s3.put_object(Bucket="demo", Key=key, Body=b"{}")
for _ in range(20):
    s3.get_object(Bucket="demo", Key=key)["Body"].read()
"#;

/// An hourly job run twice, unchanged but for its hour: "no change", no
/// finding fixed or new.
#[test]
fn an_hourly_job_run_twice_unchanged_reads_no_change() {
    let has_boto3 = Command::new("python3")
        .args(["-c", "import boto3"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !has_boto3 {
        eprintln!("skipped: no python3 with boto3");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("hourly.py"), HOURLY).unwrap();
    let run = |hour: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(["run", "--demo", "--", "python3", "hourly.py"])
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .env("AWS_EC2_METADATA_DISABLED", "true")
            .env("H", hour)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        format!("{}{}", stdout(&o), stderr(&o))
    };
    let first = run("10");
    assert!(
        first.contains("hour=10/conf.json was read 20 times"),
        "{first}"
    );
    let second = run("11");
    assert!(second.contains("since the run before"), "{second}");
    assert!(second.contains("requests 21 (no change)"), "{second}");
    for not in ["✓ fixed", "! new", "↓ less", "↑ more"] {
        assert!(!second.contains(not), "{not} in:\n{second}");
    }
}

/// A key planted in a log with ESC and BEL (a window title set) reaches no
/// terminal as they are: every command writes them out. A colour in it too
/// (41.0, D-2: a row coloured or hidden by a key's `ESC[8m`).
#[test]
fn a_keys_control_characters_are_written_out_never_sent() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("planted.log");
    let line = A_LOG_LINE
        .replace("t/a", "t/%1B%5B8m%1B%5D0%3Bpwned%07a")
        .replace("boto3/1.34", "boto3/1.34\u{1b}[2J");
    // and an error's code: `show --requests` says it
    let failed = line.replace("200 - 4096", "404 NoSuch\u{1b}[31mKey 4096");
    std::fs::write(&log, line.repeat(3) + &failed).unwrap();
    let run = t.path().join("planted.sonde");
    let s = run.to_str().unwrap();
    let mut seen = vec![sonde(t.path(), &["import", log.to_str().unwrap(), "-o", s])];
    for args in [
        vec!["show", s],
        vec!["show", "--requests", s],
        vec!["show", "--all", s],
        vec!["show", "--by", "prefix", s],
        vec!["show", "--by", "key", s],
        vec!["show", "--by", "caller", s],
        vec!["runs"],
        vec!["show", s, "--since", s],
        vec!["check", s],
    ] {
        seen.push(sonde(t.path(), &args));
    }
    let mut written_out = false;
    for o in &seen {
        for text in [stdout(o), stderr(o)] {
            assert!(
                !text.contains('\u{1b}') && !text.contains('\u{7}'),
                "a control character reached the terminal: {text:?}"
            );
            written_out |= text.contains("\\e]0;pwned\\x07a");
        }
    }
    assert!(written_out, "the key is shown, written out");
}

fn runs_in(dirs: &Path) -> usize {
    std::fs::read_dir(dirs.join("data/runs"))
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(".sonde"))
                .count()
        })
        .unwrap_or(0)
}

/// What `run` cannot do is a usage error before anything runs: a flag of
/// its own mistyped is never taken for the program, and no endpoint is the
/// configuration's mistake. A command that cannot start leaves no run.
#[test]
fn run_refuses_a_mistyped_flag_and_no_endpoint_and_records_nothing_it_did_not_run() {
    let t = tempfile::tempdir().unwrap();
    let o = sonde(t.path(), &["run", "--demo", "--typo", "--", "true"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("unknown option --typo"),
        "{}",
        stderr(&o)
    );
    let o = sonde(t.path(), &["run", "--", "true"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("no endpoint configured"),
        "{}",
        stderr(&o)
    );
    let o = sonde(t.path(), &["run", "--demo", "--", "/no/such/program"]);
    assert_eq!(o.status.code(), Some(70), "{}", stderr(&o));
    assert!(stderr(&o).contains("cannot start"), "{}", stderr(&o));
    assert_eq!(runs_in(t.path()), 0, "no run of what never ran");
    // a program's own flags after its name are its own
    let o = sonde(t.path(), &["run", "--demo", "--", "sh", "-c", "exit 0"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // a store the environment names, as an AWS SDK reads it: named
    for var in ["AWS_ENDPOINT_URL", "AWS_ENDPOINT_URL_S3"] {
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(["run", "--", "true"])
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .env(var, "http://127.0.0.1:9")
            .env("AWS_ACCESS_KEY_ID", "k")
            .env("AWS_SECRET_ACCESS_KEY", "s")
            .output()
            .unwrap();
        assert!(
            !stderr(&o).contains("no endpoint configured and none given"),
            "{var}: {}",
            stderr(&o)
        );
        assert_eq!(o.status.code(), Some(0), "{var}: {}", stderr(&o));
    }
}

/// `-o FILE` refuses a file that is there unless `--force`, and two runs
/// given one file each print their own report and keep their own run.
#[test]
fn run_o_refuses_a_file_there_and_two_runs_at_once_keep_their_own() {
    let t = tempfile::tempdir().unwrap();
    // a folder that is not there is named, never a file of sonde's own
    let far = t.path().join("nope").join("x.sonde");
    let far = far.to_str().unwrap();
    let o = sonde(t.path(), &["run", "--demo", "-o", far, "--", "true"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(stderr(&o).contains("x.sonde: no folder "), "{}", stderr(&o));
    assert!(!stderr(&o).contains("recording"), "{}", stderr(&o));
    let out = t.path().join("run.sonde");
    std::fs::write(&out, "mine").unwrap();
    let o_ = out.to_str().unwrap();
    let o = sonde(t.path(), &["run", "--demo", "-o", o_, "--", "true"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(stderr(&o).contains("--force"), "{}", stderr(&o));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "mine");
    let o = sonde(
        t.path(),
        &["run", "--demo", "-o", o_, "--force", "--", "true"],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_ne!(std::fs::read(&out).unwrap(), b"mine");
    // the same for every command that writes a file it is given
    let log = t.path().join("access.log");
    std::fs::write(&log, A_LOG_LINE).unwrap();
    let mine = t.path().join("mine.txt");
    let m_ = mine.to_str().unwrap();
    for args in [
        vec!["import", log.to_str().unwrap(), "-o", m_],
        vec!["share", o_, "-o", m_],
    ] {
        std::fs::write(&mine, "mine").unwrap();
        let o = sonde(t.path(), &args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("--force writes over it"),
            "{}",
            stderr(&o)
        );
        // and the name beside it that keeps both (34.5.0 named --force alone)
        // (quoted where the shell would need it: a Windows path)
        let said = stderr(&o);
        assert!(
            said.contains("mine-2.txt keeps it") || said.contains("mine-2.txt\" keeps it"),
            "{said}"
        );
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine", "{args:?}");
        let forced = [args.clone(), vec!["--force"]].concat();
        let o = sonde(t.path(), &forced);
        // (a build without the viewer makes no page: it leaves the file as it was)
        if stderr(&o).contains("no web viewer") {
            assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
            continue;
        }
        assert_eq!(o.status.code(), Some(0), "{forced:?}: {}", stderr(&o));
        assert_ne!(std::fs::read_to_string(&mine).unwrap_or_default(), "mine");
    }
    // an import with nothing in it is bad data
    let empty = t.path().join("empty.log");
    std::fs::write(&empty, "\n").unwrap();
    let o = sonde(t.path(), &["import", empty.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(65), "{}", stderr(&o));
    // two at once, one file
    let both = t.path().join("both.sonde");
    let b_ = both.to_str().unwrap().to_string();
    let runs: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|word| {
            let b_ = b_.clone();
            let dirs = t.path().to_path_buf();
            std::thread::spawn(move || {
                let script = format!("sleep 0.5; echo {word}");
                sonde(
                    &dirs,
                    &["run", "--demo", "-o", &b_, "--", "sh", "-c", &script],
                )
            })
        })
        .collect();
    let seen: Vec<String> = runs
        .into_iter()
        .map(|r| {
            let o = r.join().unwrap();
            assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
            let err = stderr(&o);
            err.lines()
                .find_map(|l| l.strip_prefix("run: "))
                .unwrap()
                .to_string()
        })
        .collect();
    assert_ne!(seen[0], seen[1], "each its own run: {seen:?}");
    for s in &seen {
        assert!(Path::new(s).is_file(), "{s}");
    }
    let left: Vec<String> = std::fs::read_dir(t.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".recording"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// sonde told to end (SIGTERM) ends its program and says the code it exits
/// with: one code, 143, in the message and the exit.
#[cfg(unix)]
#[test]
fn a_run_ended_by_sigterm_says_the_code_it_exits_with() {
    let t = tempfile::tempdir().unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--demo", "--", "sleep", "30"])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(143), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("sonde was sent SIGTERM: the program was stopped (exit 143)"),
        "{}",
        stderr(&o)
    );
    // (not killed: no exit 137 said; the run's name holds the time, its digits any)
    assert!(!stderr(&o).contains("exit 137"), "{}", stderr(&o));
}

/// `run --listen`: the endpoint, standing, until Ctrl-C; then its run.
#[cfg(unix)]
#[test]
fn run_listen_serves_until_ctrl_c_and_keeps_its_run() {
    use std::io::Read;
    let t = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let addr = format!("127.0.0.1:{port}");
    let mut child = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--listen", &addr, "--url", "http://127.0.0.1:9"])
        .current_dir(t.path())
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // listening: it says how to point a program at it
    let mut said = String::new();
    let mut err = child.stderr.take().unwrap();
    let mut buf = [0u8; 4096];
    while !said.contains("Ctrl-C stops") {
        let n = err.read(&mut buf).unwrap();
        assert!(n > 0, "{said}");
        said.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(
        said.contains(&format!("listening on http://{addr}")),
        "{said}"
    );
    assert!(said.contains("export AWS_ENDPOINT_URL="), "{said}");
    std::net::TcpStream::connect(&addr).expect("it listens");
    let killed = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
    assert_eq!(runs_in(t.path()), 1);
    // the folder it was started in, as a program's run names it: `check`
    // holds it to that folder's sonde.toml (35.0.1 named none)
    let run = std::fs::read_dir(t.path().join("data/runs"))
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().ends_with(".sonde"))
        .unwrap()
        .path();
    let h = sonde_analysis::run::read_header(&run).unwrap();
    let cwd = std::path::PathBuf::from(h.cwd.as_deref().unwrap());
    assert_eq!(
        cwd.canonicalize().unwrap(),
        t.path().canonicalize().unwrap()
    );
}

/// A CloudTrail file cut short is bad data (65), said where it broke.
#[test]
fn a_cloudtrail_file_cut_short_is_bad_data_said_where() {
    let t = tempfile::tempdir().unwrap();
    let trail = t.path().join("trail.json");
    std::fs::write(
        &trail,
        r#"{"Records":[{"eventTime":"2031-02-06T00:00:01Z","eventSource":"s3.amazonaws.com","eventName":"GetObject","requestParameters":{"bucketName":"lake","key":"a"}},{"eventTime":"2031-02-06T00:00:02Z","eventSo"#,
    )
    .unwrap();
    let o = sonde(t.path(), &["import", trail.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(65), "{}", stderr(&o));
    assert!(stderr(&o).contains("at line 1, column"), "{}", stderr(&o));
    // 39.0: a HAR and a gzip cut short are said so too (65), not 64 and
    // serde's or gzip's words
    let har = t.path().join("page.har");
    std::fs::write(
        &har,
        r#"{"log":{"entries":[{"request":{"url":"https://b.s3.amazonaws.com/k","meth"#,
    )
    .unwrap();
    let o = sonde(t.path(), &["import", har.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(65), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("the file breaks at line 1, column"),
        "{}",
        stderr(&o)
    );
    let gz = t.path().join("trail.json.gz");
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut e, &std::fs::read(&trail).unwrap().repeat(50)).unwrap();
    let bytes = e.finish().unwrap();
    std::fs::write(&gz, &bytes[..bytes.len() / 2]).unwrap();
    let o = sonde(t.path(), &["import", gz.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(65), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("the file breaks: its gzip"),
        "{}",
        stderr(&o)
    );
}

/// 39.0: a log with a note above it (`# exported …`) was refused for its
/// first line.
#[test]
fn a_log_with_a_note_on_its_first_line_is_read() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("noted.log");
    let line = "79a5 lake [06/Feb/2031:00:00:31 +0000] 192.0.2.3 - G1 REST.GET.OBJECT t/k \"GET /lake/t/k HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n";
    std::fs::write(
        &log,
        format!("# exported for the incident\n\n{}", line.repeat(3)),
    )
    .unwrap();
    let o = sonde(
        t.path(),
        &[
            "import",
            log.to_str().unwrap(),
            "-o",
            t.path().join("n.sonde").to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
}

/// An imported log's what-if says no waiting: the import says it is not known.
#[test]
fn an_imported_logs_what_if_says_no_waiting_it_does_not_know() {
    let t = tempfile::tempdir().unwrap();
    let log = t.path().join("headget.log");
    let mut text = String::new();
    for i in 1..=8 {
        for (op, method) in [("REST.HEAD.OBJECT", "HEAD"), ("REST.GET.OBJECT", "GET")] {
            text.push_str(&format!(
                "79a5 lake [06/Feb/2031:00:00:3{i} +0000] 192.0.2.3 - {method}{i} {op} t/k{i} \"{method} /lake/t/k{i} HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n"
            ));
        }
    }
    std::fs::write(&log, text).unwrap();
    let run = t.path().join("headget.sonde");
    let s = run.to_str().unwrap();
    let o = sonde(t.path(), &["import", log.to_str().unwrap(), "-o", s]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // one diagnosis: its saving is the run's, said as requests (no times)
    let shown = stdout(&sonde(t.path(), &["show", s]));
    let line = shown
        .lines()
        .find(|l| l.starts_with("    saving:"))
        .unwrap_or_else(|| panic!("{shown}"));
    assert_eq!(line, "    saving: 8 fewer requests (50% of the run)");
    assert!(!shown.contains(" ms of "), "{shown}");
    let j: serde_json::Value = serde_json::from_str(&stdout(&sonde(
        t.path(),
        &["show", s, "--all", "-f", "json"],
    )))
    .unwrap();
    assert!(j["whatIf"]["waitingMs"].is_null(), "{}", j["whatIf"]);
    assert_eq!(j["whatIf"]["requests"], serde_json::json!([16, 8]));
}

/// A run written elsewhere with `-o` (as agents.md advises) is listed with
/// the data directory's, by its path: people see an agent's runs. It is the
/// writer's to keep (never pruned), and let go once it is gone.
#[test]
fn runs_written_elsewhere_are_listed_by_their_path_and_never_pruned() {
    let t = tempfile::tempdir().unwrap();
    let agent = t.path().join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    let out = agent.join("job.sonde");
    // (--force: the run is written whole at its end, then renamed into place)
    std::fs::write(&out, b"").unwrap();
    let o = sonde(
        t.path(),
        &["run", "--demo", "-o", out.to_str().unwrap(), "--force"],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let listed = runs_json(t.path());
    // the tour's two runs: the job and the job fixed, beside it
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(listed.iter().all(|r| r["elsewhere"] == true), "{listed:?}");
    let written = out.canonicalize().unwrap();
    assert!(
        listed
            .iter()
            .any(|r| r["path"] == written.to_str().unwrap() && r["name"] == r["path"]),
        "{listed:?}"
    );
    assert!(listed.iter().all(|r| r["requests"].as_u64() > Some(0)));
    // each named by the client that sent it (the tour plays boto3)
    assert!(
        listed
            .iter()
            .all(|r| r["clients"] == serde_json::json!(["boto3"])),
        "{listed:?}"
    );
    let table = stdout(&sonde(t.path(), &["runs"]));
    assert!(table.contains(written.to_str().unwrap()), "{table}");
    assert!(
        table.lines().next().is_some_and(|h| h.contains(" client ")),
        "{table}"
    );
    // a program's run, recorded beside its file and put in its place at the end
    let two = agent.join("two.sonde");
    let o = sonde(
        t.path(),
        &[
            "run",
            "--demo",
            "-o",
            two.to_str().unwrap(),
            "--force",
            "--",
            "true",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let listed = runs_json(t.path());
    assert_eq!(listed.len(), 3, "{listed:?}");
    let two = two.canonicalize().unwrap();
    assert!(
        listed.iter().any(|r| r["path"] == two.to_str().unwrap()),
        "{listed:?}"
    );
    std::fs::remove_file(&two).unwrap();
    // never pruned: the files are the agent's
    let pruned = sonde(t.path(), &["runs", "prune", "--keep", "0", "--yes"]);
    assert_eq!(pruned.status.code(), Some(0), "{}", stderr(&pruned));
    assert!(out.is_file());
    // gone from the disk: gone from the list
    std::fs::remove_file(&out).unwrap();
    assert_eq!(runs_json(t.path()).len(), 1);
}

/// An import from several principals says how many callers sent it, not the
/// SDK most of them used; one from a single principal names its SDK.
#[test]
fn an_import_from_several_callers_says_how_many() {
    let t = tempfile::tempdir().unwrap();
    let line = |second: u32, who: &str, ua: &str| {
        format!(
            "79a5 lake [06/Feb/2026:00:00:{second:02} +0000] 192.0.2.3 arn:aws:iam::1:role/{who} A{second} REST.GET.OBJECT t/k \"GET /lake/t/k HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"{ua}\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n"
        )
    };
    let log = t.path().join("access.log");
    let many: String = [
        line(1, "etl", "aws-sdk-java/2.29"),
        line(2, "etl", "aws-sdk-java/2.29"),
        line(3, "dashboard", "Boto3/1.44"),
        line(4, "ingest", "aws-sdk-go-v2/1.32"),
    ]
    .concat();
    std::fs::write(&log, many).unwrap();
    let out = t.path().join("many.sonde");
    let o = sonde(
        t.path(),
        &["import", log.to_str().unwrap(), "-o", out.to_str().unwrap()],
    );
    let said = format!("{}{}", stdout(&o), stderr(&o));
    assert_eq!(o.status.code(), Some(0), "{said}");
    assert!(said.contains("4 requests from 3 callers to "), "{said}");
    let shown = stdout(&sonde(t.path(), &["show", out.to_str().unwrap()]));
    assert!(shown.contains("4 requests from 3 callers to "), "{shown}");
    let split = stdout(&sonde(
        t.path(),
        &["show", out.to_str().unwrap(), "--by", "kind"],
    ));
    assert!(split.contains(" from 3 callers to "), "{split}");
    std::fs::write(&log, line(1, "etl", "aws-sdk-java/2.29")).unwrap();
    let one = t.path().join("one.sonde");
    let o = sonde(
        t.path(),
        &["import", log.to_str().unwrap(), "-o", one.to_str().unwrap()],
    );
    let said = format!("{}{}", stdout(&o), stderr(&o));
    assert!(
        said.contains("1 request from aws-sdk-java 2.29 to "),
        "{said}"
    );
}

/// 27.0: a baseline not there, or at http://, was exit 70 with nothing to
/// do; `--set-baseline` refused a run written with -o, though `no baseline
/// yet` sends one there; a negative tolerance was taken; `--baseline none`
/// was a file of that name.
#[test]
fn check_s_baseline_and_tolerance_mistakes_are_usage_errors() {
    let t = tempfile::tempdir().unwrap();
    let run = t.path().join("x.sonde");
    let x = run.to_str().unwrap();
    let r = sonde_in(
        t.path(),
        t.path(),
        &[
            &["run", "--demo", "-o", x, "--"][..],
            &one_request(t.path()),
        ]
        .concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let missing = sonde_in(
        t.path(),
        t.path(),
        &["check", x, "--baseline", "nope.sonde"],
    );
    assert_eq!(missing.status.code(), Some(64), "{}", stderr(&missing));
    assert!(
        stderr(&missing).contains("no run nope.sonde")
            && stderr(&missing).contains("`sonde runs` lists them"),
        "{}",
        stderr(&missing)
    );
    let http = sonde_in(
        t.path(),
        t.path(),
        &["check", x, "--baseline", "http://example.test/b.sonde"],
    );
    assert_eq!(http.status.code(), Some(64), "{}", stderr(&http));
    assert!(stderr(&http).contains("only https"), "{}", stderr(&http));
    for bad in ["-5", "NaN", "inf"] {
        let o = sonde_in(
            t.path(),
            t.path(),
            &["check", x, "--baseline", x, &format!("--tolerance={bad}")],
        );
        assert_eq!(o.status.code(), Some(64), "{bad}: {}", stderr(&o));
    }
    std::fs::write(t.path().join("sonde.toml"), "[check]\ntolerance = -1\n").unwrap();
    let o = sonde_in(t.path(), t.path(), &["check", x, "--baseline", x]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(stderr(&o).contains("0 or more"), "{}", stderr(&o));
    std::fs::remove_file(t.path().join("sonde.toml")).unwrap();
    // a run written with -o is a baseline as one in the runs folder is
    let set = sonde_in(
        t.path(),
        t.path(),
        &[
            "check",
            x,
            "--set-baseline",
            "--config",
            &budget("max-requests = 100"),
        ],
    );
    assert_eq!(set.status.code(), Some(0), "{}", stderr(&set));
    std::fs::write(
        t.path().join("sonde.toml"),
        "[check]\nbaseline = \"auto\"\nmax-requests = 100\n",
    )
    .unwrap();
    let against = |extra: &[&str]| -> serde_json::Value {
        let o = sonde_in(
            t.path(),
            t.path(),
            &[&["check", x, "-f", "json"][..], extra].concat(),
        );
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        serde_json::from_slice(&o.stdout).unwrap()
    };
    let held = against(&[]);
    assert!(held["noBaseline"].is_null(), "{held}");
    let baseline_rows = |v: &serde_json::Value| {
        v["check"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["against"] == "baseline")
            .count()
    };
    assert!(baseline_rows(&held) > 0, "{held}");
    // `none`: no baseline, sonde.toml's neither
    let alone = against(&["--baseline", "none"]);
    assert_eq!(baseline_rows(&alone), 0, "{alone}");
    assert!(alone["noBaseline"].is_null(), "{alone}");
}

/// 27.0's tour wrote over `x-fixed.sonde` beside `-o x.sonde` unasked.
#[test]
fn the_tour_refuses_a_fixed_run_that_is_there() {
    let t = tempfile::tempdir().unwrap();
    let out = t.path().join("x.sonde");
    std::fs::write(t.path().join("x-fixed.sonde"), "mine").unwrap();
    let o = sonde(t.path(), &["run", "--demo", "-o", out.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(stderr(&o).contains("x-fixed.sonde"), "{}", stderr(&o));
    assert_eq!(
        std::fs::read_to_string(t.path().join("x-fixed.sonde")).unwrap(),
        "mine"
    );
    assert!(!out.exists());
    let o = sonde(
        t.path(),
        &["run", "--demo", "-o", out.to_str().unwrap(), "--force"],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(out.is_file());
}

/// 27.0 stored us-east-1 for every endpoint added without --region.
#[test]
fn an_endpoint_added_takes_its_url_s_region_else_the_environment_s() {
    let t = tempfile::tempdir().unwrap();
    let region_of = |id: &str| -> String {
        let v: serde_json::Value =
            serde_json::from_slice(&sonde(t.path(), &["endpoints", "list", "-f", "json"]).stdout)
                .unwrap();
        v.as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .and_then(|e| e["region"].as_str())
            .unwrap_or_else(|| panic!("{v}"))
            .to_string()
    };
    let add = |args: &[&str], env: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_sonde"));
        c.args(args)
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path());
        if let Some(r) = env {
            c.env("AWS_REGION", r);
        }
        let o = c.output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    };
    add(
        &[
            "endpoints",
            "add",
            "eu",
            "https://s3.eu-west-1.amazonaws.com",
        ],
        Some("ap-south-1"),
    );
    assert_eq!(region_of("eu"), "eu-west-1");
    add(
        &["endpoints", "add", "lab", "http://localhost:9000"],
        Some("ap-south-1"),
    );
    assert_eq!(region_of("lab"), "ap-south-1");
    add(
        &["endpoints", "add", "plain", "http://localhost:9000"],
        None,
    );
    assert_eq!(region_of("plain"), "us-east-1");
    add(
        &[
            "endpoints",
            "add",
            "given",
            "https://s3.eu-west-1.amazonaws.com",
            "--region",
            "eu-north-1",
        ],
        None,
    );
    assert_eq!(region_of("given"), "eu-north-1");
    // a profile alone (what `endpoints import` did): its endpoint and region
    std::fs::write(
        t.path().join("aws-config"),
        "[profile r2]\nregion = auto\nendpoint_url = https://acct.r2.cloudflarestorage.com\n",
    )
    .unwrap();
    add(&["endpoints", "add", "r2", "--profile", "r2"], None);
    assert_eq!(region_of("r2"), "auto");
    let o = sonde(t.path(), &["endpoints", "add", "x", "--profile", "nosuch"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    // and neither a URL nor a profile is a usage error
    let o = sonde(t.path(), &["endpoints", "add", "y"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
}

/// 27.0's `runs prune --keep 0 --yes` deleted a run still being recorded:
/// the recording then ended on a file that was not there. (39.0: a run is
/// being recorded while a sonde holds its file, not while it is recent.)
#[test]
fn prune_keeps_a_run_still_being_recorded() {
    let t = tempfile::tempdir().unwrap();
    let finished = t.path().join("data/runs").join(demo_run(t.path()));
    // not compressed yet, and held as a recording sonde holds it
    let live = run_of(
        t.path(),
        "live.sonde",
        "python etl.py",
        "2030-01-01T00:00:00Z",
    );
    let held = std::fs::File::open(&live).unwrap();
    held.lock_shared().unwrap();
    let o = sonde(t.path(), &["runs", "prune", "--keep", "0", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(!finished.exists() && live.is_file(), "{}", stdout(&o));
    // let go (the sonde recording it was killed): no longer kept (on
    // Windows, a day after it was last written)
    drop(held);
    if cfg!(unix) {
        let o = sonde(t.path(), &["runs", "prune", "--keep", "0", "--yes"]);
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        assert!(!live.exists(), "{}", stdout(&o));
    }
}

/// 33.0: `verify` of a run recorded with `--path-style`, `--ca-file`,
/// `--tls` or `--policy` left them out, so the command it gave failed
/// against a custom endpoint or recorded under other rules. The run says
/// how it was recorded (a file's path, never a credential), `verify` says
/// it again, quoted for a shell, and the command it gives records the same.
#[test]
#[cfg(unix)]
fn verify_says_the_store_and_the_rules_a_run_was_recorded_with() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().canonicalize().unwrap();
    // (36.0: with `--verdict`, and the data directory, not the platform's)
    let tail = format!(" --verdict --data-dir {} -- ", dir.join("data").display());
    let v = |s: &str| s.replace(" -- ", &tail);
    let newest = |n: usize| {
        let mut runs: Vec<_> = std::fs::read_dir(dir.join("data/runs"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "sonde"))
            .collect();
        assert_eq!(runs.len(), n, "{runs:?}");
        runs.sort_by_key(|p| std::fs::metadata(p).unwrap().modified().unwrap());
        runs.pop().unwrap()
    };
    let header = |run: &Path| -> serde_json::Value {
        let o = sonde(&dir, &["show", run.to_str().unwrap(), "-f", "json"]);
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
        // (the file is gzipped once finished: its first line, as written)
        let text = std::process::Command::new("sh")
            .arg("-c")
            .arg("gzip -dc \"$0\" 2>/dev/null | head -n 1 || head -n 1 \"$0\"")
            .arg(run)
            .output()
            .unwrap();
        let line = String::from_utf8_lossy(&text.stdout).into_owned();
        let mut h: serde_json::Value = serde_json::from_str(&line).unwrap();
        let verify = serde_json::from_str::<serde_json::Value>(&stdout(&o)).unwrap()["verify"]
            .as_str()
            .map(str::to_string);
        // (37.0: against this run by name, the verdict's run before; said
        // here once, then left out of what each case compares)
        h["verify"] = match verify {
            Some(v) if v.contains(" --verdict ") => {
                let since = format!(" --since {}", run.display());
                assert!(v.contains(&since), "{v}");
                v.replacen(&since, "", 1).into()
            }
            v => v.into(),
        };
        h
    };
    // (the program sends nothing: the endpoint is never called)
    let record = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(args)
            .current_dir(&dir)
            .env("SONDE_CONFIG_DIR", dir.join("config"))
            .env("SONDE_DATA_DIR", dir.join("data"))
            .no_aws(&dir)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
    };

    // a plain run says only its policy, and its verify is as it was
    record(&["--url", "http://127.0.0.1:9", "run", "--tls", "--", "true"]);
    let h = header(&newest(1));
    assert_eq!(
        h["verify"],
        v("sonde run --url http://127.0.0.1:9/ --tls -- true")
    );
    assert_eq!((&h["tls"], &h["policy"]), (&true.into(), &"allow".into()));
    assert!(
        h.get("pathStyle").is_none() && h.get("caFile").is_none(),
        "{h}"
    );

    // a store of its own: path-style, an authority in a file (the
    // certificate the first run made), under a policy
    let ca = dir.join("my ca.pem");
    std::fs::copy(dir.join("data/tls/ca.pem"), &ca).unwrap();
    record(&[
        "--url",
        "http://127.0.0.1:9",
        "--path-style",
        "--ca-file",
        "my ca.pem",
        "run",
        "--policy",
        "no-delete",
        "--tls",
        "--",
        "true",
    ]);
    let h = header(&newest(2));
    let verify = h["verify"].as_str().unwrap().to_string();
    assert_eq!(
        verify,
        v(&format!(
            "sonde run --url http://127.0.0.1:9/ --path-style --ca-file '{}' --policy no-delete --tls -- true",
            ca.display()
        ))
    );
    assert_eq!(
        (&h["pathStyle"], &h["caFile"], &h["tls"], &h["policy"]),
        (
            &true.into(),
            &ca.to_str().unwrap().into(),
            &true.into(),
            &"no-delete".into()
        )
    );
    // nothing of a credential, whatever was in the environment
    let said = h.to_string().to_ascii_lowercase();
    assert!(!said.contains("secret") && !said.contains("akid"), "{h}");

    // the command it gives, run by a shell, records the same again
    let again = verify.replacen("sonde", env!("CARGO_BIN_EXE_sonde"), 1);
    let o = Command::new("sh")
        .arg("-c")
        .arg(&again)
        .current_dir(&dir)
        .env("SONDE_CONFIG_DIR", dir.join("config"))
        .env("SONDE_DATA_DIR", dir.join("data"))
        .no_aws(&dir)
        .output()
        .unwrap();
    // (the program sends nothing: not told, 5)
    assert_eq!(o.status.code(), Some(5), "{again}: {}", stderr(&o));
    let third = header(&newest(3));
    for field in ["pathStyle", "caFile", "tls", "policy", "verify", "url"] {
        assert_eq!(third[field], h[field], "{field}");
    }

    // a policy the folder's sonde.toml gives is not said again; one that
    // differs from it is, `allow` too
    std::fs::write(dir.join("sonde.toml"), "[record]\npolicy = \"read-only\"\n").unwrap();
    record(&["--url", "http://127.0.0.1:9", "run", "--", "true"]);
    let h = header(&newest(4));
    assert_eq!(h["policy"], "read-only");
    assert_eq!(
        h["verify"],
        v("sonde run --url http://127.0.0.1:9/ -- true")
    );
    record(&[
        "--url",
        "http://127.0.0.1:9",
        "run",
        "--policy",
        "allow",
        "--",
        "true",
    ]);
    assert_eq!(
        header(&newest(5))["verify"],
        v("sonde run --url http://127.0.0.1:9/ --policy allow -- true")
    );
    std::fs::remove_file(dir.join("sonde.toml")).unwrap();

    // a run written before 33.0 says none of it, and its verify is as before;
    // a policy no sonde has is not passed on to a shell
    let first_line = |extra: &str| {
        format!(
            "{{\"format\":\"sonde-run\",\"version\":2,\"created\":\"2026-11-12T10:00:00Z\",\"endpoint\":\"adhoc\",\"url\":\"http://127.0.0.1:9/\",\"region\":\"us-east-1\",\"command\":\"true\"{extra}}}\n"
        )
    };
    for (extra, verify) in [
        ("", "sonde run --url http://127.0.0.1:9/ -- true"),
        (
            ",\"policy\":\"allow; rm -rf ~\",\"caFile\":\"a b;c\"",
            "sonde run --url http://127.0.0.1:9/ --ca-file 'a b;c' -- true",
        ),
    ] {
        let file = dir.join("old.sonde");
        std::fs::write(&file, first_line(extra)).unwrap();
        let o = sonde(&dir, &["show", file.to_str().unwrap(), "-f", "json"]);
        let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
        // (written outside the runs folder: `-o` beside it)
        let beside = dir.join("old-2.sonde");
        assert_eq!(
            j["verify"].as_str().unwrap(),
            v(verify).replace(
                " --verdict",
                &format!(
                    " -o {} --force --verdict --since {}",
                    beside.display(),
                    file.display()
                )
            )
        );
    }

    // a trial's own run: its clean run's command under its fault, as hard
    // as it was pressed; never a run written into `trials` (34.5.0 said
    // `-o trials/….sonde` without the fault)
    let clean = newest(5);
    let trials = clean.with_file_name("trials");
    std::fs::create_dir_all(&trials).unwrap();
    let of = clean.file_name().unwrap().to_string_lossy().into_owned();
    let stem = of.strip_suffix(".sonde").unwrap();
    for (name, fault) in [("slowdown", "slowdown"), ("slowdown-3x", "slowdown:3")] {
        let trial = trials.join(format!("{stem}.{name}.sonde"));
        std::fs::write(
            &trial,
            first_line(&format!(",\"scenario\":\"slowdown\",\"trialOf\":\"{of}\"")),
        )
        .unwrap();
        let o = sonde(&dir, &["show", trial.to_str().unwrap(), "-f", "json"]);
        let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
        assert_eq!(
            j["verify"],
            // (recorded under allow: a run with a fault takes no-delete by itself)
            format!(
                "sonde run --url http://127.0.0.1:9/ --policy allow --trial={fault} --data-dir {} -- true",
                dir.join("data").display()
            ),
            "{}",
            stderr(&o)
        );
    }
    // what a file says it is a trial of is a name beside its `trials`,
    // never a path: a received run's `../` names no run of this machine
    let stray = trials.join(format!("{stem}.slowdown.sonde"));
    std::fs::write(
        &stray,
        first_line(",\"scenario\":\"slowdown\",\"trialOf\":\"../../old.sonde\""),
    )
    .unwrap();
    let o = sonde(&dir, &["show", stray.to_str().unwrap(), "-f", "json"]);
    let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert!(
        !j["verify"].as_str().unwrap_or_default().contains("--trial"),
        "{}",
        j["verify"]
    );
}

/// 29.0's eval: `verify` of a run written with `-o` did not write it beside
/// it again, and a run without `-o` after runs with it had `since: null`:
/// a program's runs are found the same way with `-o` or without.
#[test]
fn a_run_written_elsewhere_is_in_its_programs_history_and_verify_writes_beside_it() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    std::fs::copy(
        t.path().join("data/tour/export.py"),
        t.path().join("job.py"),
    )
    .unwrap();
    let out = t.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let run = |o: Option<&Path>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_sonde"));
        c.args(["run", "--demo", "--name", "job"]);
        if let Some(o) = o {
            c.arg("-o").arg(o);
        }
        let o = c
            .arg("--")
            .arg(env!("CARGO_BIN_EXE_sonde"))
            .args(["demo-job", "job.py"])
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    };
    let first = out.join("job1.sonde");
    run(Some(&first));
    let shown = sonde(t.path(), &["show", first.to_str().unwrap(), "-f", "json"]);
    let j: serde_json::Value = serde_json::from_str(&stdout(&shown)).unwrap();
    let verify = j["verify"].as_str().unwrap();
    assert!(
        verify.starts_with("sonde run -e demo --name job -o "),
        "{verify}"
    );
    // (quoted where the shell would need it: a Windows path)
    assert!(
        verify.contains("job2.sonde --force --verdict ")
            || verify.contains("job2.sonde\" --force --verdict "),
        "{verify}"
    );
    // again, into the runs folder: the run written elsewhere is the one before
    run(None);
    let newest = std::fs::read_dir(t.path().join("data/runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "sonde"))
        .max_by_key(|p| std::fs::metadata(p).unwrap().modified().unwrap())
        .unwrap();
    let shown = sonde(t.path(), &["show", newest.to_str().unwrap(), "-f", "json"]);
    let j: serde_json::Value = serde_json::from_str(&stdout(&shown)).unwrap();
    let previous = j["since"]["previous"].as_str().unwrap_or_default();
    assert!(previous.ends_with("job1.sonde"), "{}", j["since"]);
    // `verify` run again (an agent retries) writes over the run it wrote,
    // not refused as a file that is there (38.0: 64)
    #[cfg(unix)]
    for _ in 0..2 {
        let o = Command::new("sh")
            .args(["-c", verify])
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .no_aws(t.path())
            .output()
            .unwrap();
        assert_ne!(o.status.code(), Some(64), "{}", stderr(&o));
        assert!(out.join("job2.sonde").is_file());
        assert!(!out.join("job3.sonde").exists());
    }
}

/// The demo's store on a port of its own, for as long as the test runs, and
/// a client to change it behind sonde's back.
struct Store {
    rt: tokio::runtime::Runtime,
    url: String,
    client: s3raw::S3Client,
    _server: sonde_core::demo::DemoServer,
    _dir: tempfile::TempDir,
}

impl Store {
    fn start() -> Store {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(sonde_core::demo::start()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let s = sonde_core::Sonde::open(sonde_core::Paths::rooted(dir.path())).unwrap();
        let mut e = sonde_core::EndpointConfig::new(
            "d",
            "d",
            &server.url(),
            "us-east-1",
            sonde_core::Vendor::Other,
        );
        e.path_style = true;
        e.credentials = sonde_core::CredentialSource::Static {
            access_key_id: "AKIADEMODEMODEMO0000".into(),
            secret_access_key: "demo".into(),
        };
        s.add_transient_endpoint(e).unwrap();
        Store {
            url: server.url(),
            client: s.client("d").unwrap(),
            rt,
            _server: server,
            _dir: dir,
        }
    }

    /// `sonde bucket <args>` on this store's `demo` bucket.
    fn bucket(&self, dirs: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(["--url", &self.url, "--path-style", "bucket"])
            .args(args)
            .args(["-b", "demo"])
            .env("SONDE_CONFIG_DIR", dirs.join("config"))
            .env("SONDE_DATA_DIR", dirs.join("data"))
            .no_aws(dirs)
            .env("AWS_ACCESS_KEY_ID", "AKIADEMODEMODEMO0000")
            .env("AWS_SECRET_ACCESS_KEY", "demo")
            .output()
            .unwrap()
    }

    /// The ids of the uploads the bucket holds, sorted.
    fn uploads(&self, dirs: &Path) -> Vec<String> {
        let o = self.bucket(dirs, &["uploads", "-f", "json"]);
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        let mut ids: Vec<String> = v["uploads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["uploadId"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    }

    fn lifecycle(&self) -> Option<String> {
        self.rt.block_on(self.client.lifecycle_raw("demo")).unwrap()
    }
}

/// The lines of the audit log.
fn audit(dirs: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(dirs.join("data/audit.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// The plans kept in the data folder.
fn plans(dirs: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dirs.join("data/plans"))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// 32.0's `--yes` scanned again and ran what it found then: with no dry run
/// before it, it aborted uploads nobody had been shown.
#[test]
fn yes_runs_the_plan_its_dry_run_kept_once_and_nothing_without_one() {
    let t = tempfile::tempdir().unwrap();
    let store = Store::start();
    let all = ["upload-new", "upload-old-1", "upload-old-2"];
    assert_eq!(store.uploads(t.path()), all);
    // no dry run: refused before anything is sent, and it says what to do
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert!(stderr(&o).contains("without --yes first"), "{}", stderr(&o));
    assert_eq!(store.uploads(t.path()), all);
    assert!(audit(t.path()).is_empty());
    // the dry run: what it would abort, and the plan it keeps
    let o = store.bucket(t.path(), &["abort-uploads"]);
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    let said = stdout(&o);
    assert!(
        said.contains("upload-old-1") && said.contains("upload-old-2"),
        "{said}"
    );
    assert!(!said.contains("upload-new"), "{said}");
    let kept = plans(t.path());
    assert_eq!(kept.len(), 1, "{kept:?}");
    let plan: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&kept[0]).unwrap()).unwrap();
    let id = plan["plan"]["id"].as_str().unwrap();
    assert!(
        said.contains(&format!("dry run (plan {id}, kept until ")),
        "{said}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&kept[0]).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // another command's --yes is not this plan's: its prefix, its option
    for other in [
        &["abort-uploads", "--yes", "-p", "videos/"][..],
        &["abort-uploads", "--yes", "--days", "30"],
        &["lifecycle", "--yes"],
    ] {
        let o = store.bucket(t.path(), other);
        assert_eq!(o.status.code(), Some(77), "{other:?}: {}", stderr(&o));
    }
    assert_eq!(store.uploads(t.path()), all);
    assert_eq!(plans(t.path()), kept);
    // 39.0: `--plan ID` and `--older-than-days` are gone (`--days`, as lifecycle has it)
    for gone in [
        &["abort-uploads", "--yes", "--plan", id][..],
        &["abort-uploads", "--older-than-days", "30"],
    ] {
        let o = store.bucket(t.path(), gone);
        assert_eq!(o.status.code(), Some(64), "{gone:?}: {}", stderr(&o));
    }
    // its own --yes: once
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("aborted 2, failed 0"), "{}", stdout(&o));
    assert_eq!(store.uploads(t.path()), ["upload-new"]);
    assert!(plans(t.path()).is_empty());
    let log = audit(t.path());
    assert_eq!(log.len(), 2, "{log:?}");
    assert_eq!(log[0]["plan"], id);
    assert_eq!(log[0]["stage"], "started");
    assert_eq!(log[1]["succeeded"], 2);
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert_eq!(audit(t.path()).len(), 2);
    // a dry run that lists nothing, confirmed: nothing to do, and no error
    // (a script runs the two one after the other)
    let o = store.bucket(t.path(), &["abort-uploads"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("nothing to abort"), "{}", stdout(&o));
    assert_eq!(store.uploads(t.path()), ["upload-new"]);
    assert_eq!(audit(t.path()).len(), 2);
}

/// What changed in the bucket between a dry run and its `--yes` (32.0 ran
/// on whatever was there): an upload gone or written to refuses the plan,
/// exit 77, and nothing is aborted; one begun since is not the plan's.
#[test]
fn a_bucket_changed_since_the_dry_run_is_not_touched() {
    use s3raw::{Body, S3Request};
    let t = tempfile::tempdir().unwrap();
    let store = Store::start();
    let all = ["upload-new", "upload-old-1", "upload-old-2"];
    let dry = |args: &[&str]| {
        let o = store.bucket(t.path(), args);
        assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    };
    // a part arrives in a listed upload: it is in use
    dry(&["abort-uploads"]);
    let part = S3Request::new("UploadPart", http::Method::PUT)
        .bucket("demo")
        .key("videos/raw-0042.mov")
        .query("partNumber", "2")
        .query("uploadId", "upload-old-2")
        .body(Body::from("more"));
    store.rt.block_on(store.client.send_raw(part)).unwrap();
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    let why = stderr(&o);
    assert!(why.contains("changed since the dry run"), "{why}");
    assert!(
        why.contains("videos/raw-0042.mov (upload-old-2) is now 2 parts"),
        "{why}"
    );
    assert!(why.contains("nothing was aborted"), "{why}");
    assert_eq!(store.uploads(t.path()), all);
    assert!(audit(t.path()).is_empty());
    // the refused plan is spent: the dry run again
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert!(stderr(&o).contains("without --yes first"), "{}", stderr(&o));
    // a listed upload aborted elsewhere: the other is left too
    dry(&["abort-uploads"]);
    store
        .rt
        .block_on(store.client.abort_multipart_upload(
            "demo",
            "backups/db-2026-08-12.tar.zst",
            "upload-old-1",
        ))
        .unwrap();
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("(upload-old-1) is gone"),
        "{}",
        stderr(&o)
    );
    assert_eq!(store.uploads(t.path()), ["upload-new", "upload-old-2"]);
    assert!(audit(t.path()).is_empty());
    // an upload begun since the dry run was not shown: it is left, said so,
    // and what was shown is aborted
    dry(&["abort-uploads", "--days=-1"]);
    let begun = S3Request::new("CreateMultipartUpload", http::Method::POST)
        .bucket("demo")
        .key("since")
        .query("uploads", "");
    store.rt.block_on(store.client.send_raw(begun)).unwrap();
    let o = store.bucket(t.path(), &["abort-uploads", "--days=-1", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("aborted 2, failed 0"), "{}", stdout(&o));
    assert!(
        stderr(&o)
            .contains("1 more upload older than -1 days now, not in the dry run: left as it is"),
        "{}",
        stderr(&o)
    );
    let left = store.uploads(t.path());
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(!all.contains(&left[0].as_str()), "{left:?}");

    // a lifecycle: the document the dry run showed, over the one it read
    assert_eq!(store.lifecycle(), None);
    let o = store.bucket(t.path(), &["lifecycle", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    dry(&["lifecycle", "-p", "tmp/"]);
    let theirs = "<LifecycleConfiguration><Rule><ID>theirs</ID><Filter><Prefix>logs/</Prefix>\
                  </Filter><Status>Enabled</Status><Expiration><Days>30</Days></Expiration>\
                  </Rule></LifecycleConfiguration>";
    store
        .rt
        .block_on(store.client.put_lifecycle("demo", theirs))
        .unwrap();
    // (another number of days is another command: its dry run was never made)
    let o = store.bucket(
        t.path(),
        &["lifecycle", "-p", "tmp/", "--days", "3", "--yes"],
    );
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert!(stderr(&o).contains("without --yes first"), "{}", stderr(&o));
    let o = store.bucket(t.path(), &["lifecycle", "-p", "tmp/", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("changed since the plan"),
        "{}",
        stderr(&o)
    );
    let now = store.lifecycle().unwrap();
    assert!(now.ends_with(theirs) && !now.contains("tmp/"), "{now}");
    assert_eq!(audit(t.path()).len(), 2, "only the uploads' run");
    // planned again it keeps their rule, and runs once
    dry(&["lifecycle", "-p", "tmp/"]);
    let o = store.bucket(t.path(), &["lifecycle", "-p", "tmp/", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("applied"), "{}", stdout(&o));
    let now = store.lifecycle().unwrap();
    assert!(now.contains("theirs") && now.contains("tmp/"), "{now}");
    let o = store.bucket(t.path(), &["lifecycle", "-p", "tmp/", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert_eq!(store.lifecycle().unwrap(), now);
}

/// A dry run made more than ten minutes ago confirms nothing (the plan's
/// own time, set back here: no waiting).
#[test]
fn a_dry_run_older_than_ten_minutes_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let store = Store::start();
    let o = store.bucket(t.path(), &["abort-uploads"]);
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    let kept = plans(t.path());
    let mut plan: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&kept[0]).unwrap()).unwrap();
    let made: chrono::DateTime<chrono::Utc> =
        serde_json::from_value(plan["plan"]["created"].clone()).unwrap();
    plan["plan"]["created"] = serde_json::to_value(made - chrono::Duration::seconds(601)).unwrap();
    std::fs::write(&kept[0], serde_json::to_vec(&plan).unwrap()).unwrap();
    let o = store.bucket(t.path(), &["abort-uploads", "--yes"]);
    assert_eq!(o.status.code(), Some(77), "{}", stderr(&o));
    assert!(
        stderr(&o).contains("older than 10 minutes"),
        "{}",
        stderr(&o)
    );
    assert_eq!(store.uploads(t.path()).len(), 3);
    assert!(audit(t.path()).is_empty());
    assert!(plans(t.path()).is_empty());
}

/// 32.0 logged an outcome the audit log could not take where a terminal
/// never shows it, and exited 0: it is said on stderr, exit 70.
#[test]
fn an_outcome_the_audit_log_could_not_take_is_said_on_stderr() {
    use std::io::{Read, Write};
    let t = tempfile::tempdir().unwrap();
    // a store with no lifecycle that takes one; as the PUT arrives (the
    // run's `started` line is written by then) a folder is put where the
    // log is
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let log = t.path().join("data/audit.jsonl");
    let at = log.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { break };
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                match c.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => seen.extend_from_slice(&buf[..n]),
                }
            }
            let answer: &[u8] = if seen.starts_with(b"PUT") {
                let started = std::fs::read_to_string(&at).unwrap();
                assert!(started.contains("\"started\""), "{started}");
                std::fs::remove_file(&at).unwrap();
                std::fs::create_dir(&at).unwrap();
                b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            } else {
                b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            };
            let _ = c.write_all(answer);
        }
    });
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(["--url", &url, "--path-style", "bucket", "lifecycle"])
            .args(["-b", "b"])
            .args(args)
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .env("AWS_ACCESS_KEY_ID", "k")
            .env("AWS_SECRET_ACCESS_KEY", "s")
            .output()
            .unwrap()
    };
    let o = run(&[]);
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    let o = run(&["--yes"]);
    assert_eq!(o.status.code(), Some(70), "{}", stderr(&o));
    assert!(stdout(&o).contains("applied"), "{}", stdout(&o));
    let said = stderr(&o);
    assert!(
        said.contains(
            "warning: the change was made, but its outcome could not be written to the audit log"
        ),
        "{said}"
    );
    assert!(said.contains("audit.jsonl"), "{said}");
    assert!(log.is_dir());
}

/// A run from someone else names the folder it ran in and the file and line
/// of each caller: `show` reads a line of code only from program source
/// inside that folder. A caller that names a file elsewhere (by its whole
/// path, by `..`, through a link), or one that is no source, has no line of
/// it in any output. Nor has a run that was not recorded here (a file
/// elsewhere on the disk): it names its folder itself.
#[test]
fn show_reads_a_callers_line_only_from_source_inside_the_folder_the_run_ran_in() {
    use std::io::Read;
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    // the tour's first run: its finding has callers in export.py
    let recorded = t
        .path()
        .join("data/runs")
        .join(format!("{}.sonde", tour_first(t.path())));
    let mut text = String::new();
    flate2::read::MultiGzDecoder::new(std::fs::File::open(&recorded).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    assert!(text.contains("export.py:"), "the tour's callers");
    let root = t.path().canonicalize().unwrap();
    let project = root.join("project");
    std::fs::create_dir_all(project.join("etl")).unwrap();
    // every line says which file it is of
    let lines = |mark: &str| -> String { (1..=400).map(|n| format!("{mark} {n}\n")).collect() };
    std::fs::write(project.join("etl/export.py"), lines("INSIDE-LINE")).unwrap();
    std::fs::write(project.join("settings.json"), lines("SECRET-SETTINGS")).unwrap();
    std::fs::write(project.join("credentials"), lines("SECRET-BARE")).unwrap();
    std::fs::write(root.join("passwd"), lines("SECRET-ABSOLUTE")).unwrap();
    std::fs::write(root.join("outside.py"), lines("SECRET-OUTSIDE")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("outside.py"), project.join("link.py")).unwrap();
        std::os::unix::fs::symlink(&root, project.join("up")).unwrap();
    }
    // the run as someone crafted it: it ran in `cwd`, its callers in `file`;
    // put in the runs folder by hand, it is taken for a recording
    let runs = t.path().join("data/runs");
    let crafted_in = |dir: &Path, name: &str, cwd: &Path, file: &str| -> String {
        let (header, records) = text.split_once('\n').unwrap();
        let mut header: serde_json::Value = serde_json::from_str(header).unwrap();
        header["cwd"] = cwd.to_str().unwrap().into();
        let file = serde_json::to_string(file).unwrap();
        let records = records.replace("export.py:", &format!("{}:", file.trim_matches('"')));
        let path = dir.join(name);
        std::fs::write(&path, format!("{header}\n{records}")).unwrap();
        path.to_string_lossy().into_owned()
    };
    let crafted = |name: &str, cwd: &Path, file: &str| crafted_in(&runs, name, cwd, file);
    let outputs = |run: &str| -> String {
        [
            vec!["show", run, "-f", "json"],
            vec!["show", run, "--all", "-f", "json"],
            vec!["show", run, "--requests", "-f", "json"],
            vec!["show", run],
            vec!["show", run, "--all"],
            vec!["show", run, "--by", "caller"],
        ]
        .iter()
        .map(|args| {
            let o = sonde(t.path(), args);
            assert_eq!(o.status.code(), Some(0), "{args:?}: {}", stderr(&o));
            stdout(&o) + &stderr(&o)
        })
        .collect()
    };
    let first_place = |run: &str| -> serde_json::Value {
        let j: serde_json::Value =
            serde_json::from_str(&stdout(&sonde(t.path(), &["show", run, "-f", "json"]))).unwrap();
        j["diagnoses"][0]["members"][0]["at"][0].clone()
    };
    // source inside the folder: its line is read, as before
    let inside = crafted("inside.sonde", &project, "etl/export.py");
    let at = first_place(&inside);
    assert_eq!(at["file"], "etl/export.py", "{at}");
    assert_eq!(
        at["code"].as_str(),
        Some(format!("INSIDE-LINE {}", at["line"]).as_str()),
        "{at}"
    );
    assert!(outputs(&inside).contains("INSIDE-LINE"));
    // the same run as a file elsewhere: the place is said, no line is read
    let theirs = crafted_in(&root, "theirs.sonde", &project, "etl/export.py");
    let at = first_place(&theirs);
    assert_eq!(at["file"], "etl/export.py", "{at}");
    assert!(at.get("code").is_none(), "{at}");
    assert!(!outputs(&theirs).contains("INSIDE-LINE"));
    let whole = |p: &str| root.join(p).to_string_lossy().into_owned();
    let mut elsewhere = vec![
        // by its whole path (as /etc/passwd would be named), a source file too
        ("absolute.sonde", whole("passwd")),
        ("absolute-source.sonde", whole("outside.py")),
        // out of the folder by `..`
        ("dotdot.sonde", "../outside.py".to_string()),
        ("dotdot-deep.sonde", "etl/../../passwd".to_string()),
        // inside, but no program source
        ("settings.sonde", "settings.json".to_string()),
        ("bare.sonde", "credentials".to_string()),
        // another machine's, a device
        ("remote.sonde", "//host/share/x.py".to_string()),
        ("device.sonde", "/dev/zero".to_string()),
    ];
    if cfg!(unix) {
        // a link out of the folder: to a file, and to a folder above
        elsewhere.push(("link.sonde", "link.py".to_string()));
        elsewhere.push(("link-up.sonde", "up/outside.py".to_string()));
    }
    for (name, file) in elsewhere {
        let run = crafted(name, &project, &file);
        let all = outputs(&run);
        assert!(!all.contains("SECRET-"), "{file}: {all}");
        // the place is still said, as the run says it; only no line is read
        let at = first_place(&run);
        assert_eq!(at["file"], file.as_str(), "{at}");
        assert!(at.get("code").is_none(), "{file}: {at}");
    }
    // a run that says it ran in the whole disk holds every file: none is read
    let disk = root.ancestors().last().unwrap();
    let run = crafted("disk.sonde", disk, &whole("outside.py"));
    let all = outputs(&run);
    assert!(!all.contains("SECRET-"), "{all}");
}

/// `check --init` writes the program it was made for (`[program]`), so
/// `check` holds that program's runs and not whichever program ran last in
/// the folder; and a run that failed or sent nothing is never a reason to
/// tighten `[check.findings]`. Before 34.2 another program's run, recorded
/// after, was checked against the file and its findings read as fixed.
#[test]
fn check_init_holds_its_own_program_and_a_failed_run_tightens_nothing() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a");
    std::fs::create_dir_all(&a).unwrap();
    let r = sonde_in(
        t.path(),
        &a,
        &[&["run", "--demo", "--"][..], &one_request(&a)].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let init = sonde_in(t.path(), &a, &["check", "--init"]);
    assert_eq!(init.status.code(), Some(0), "{}", stderr(&init));
    let text = std::fs::read_to_string(a.join("sonde.toml")).unwrap();
    assert!(
        text.contains("[program]\nname = \"get\"\nruns = \"get\""),
        "{text}"
    );
    // another program, later, in the same folder
    let other = sonde_in(t.path(), &a, &["run", "--demo", "--", "sh", "-c", "exit 0"]);
    assert_eq!(other.status.code(), Some(0), "{}", stderr(&other));
    let ck = sonde_in(t.path(), &a, &["check"]);
    assert_eq!(ck.status.code(), Some(0), "{}{}", stdout(&ck), stderr(&ck));
    assert!(
        stderr(&ck).contains("program `get` ([program] name"),
        "{}",
        stderr(&ck)
    );
    // the program itself failing: held to its exit, nothing to tighten
    std::fs::write(a.join("get.sh"), "exit 5\n").unwrap();
    let r = sonde_in(t.path(), &a, &["run", "--demo", "--", "sh", "get.sh"]);
    assert_eq!(r.status.code(), Some(5));
    let ck = sonde_in(t.path(), &a, &["check"]);
    assert_ne!(ck.status.code(), Some(0));
    let all = format!("{}{}", stdout(&ck), stderr(&ck));
    assert!(!all.contains("tighten"), "{all}");
}

/// `run --verdict` exits with the run against the program's run before:
/// 5 a first run (nothing to tell), 3 the same, 0 better (its finding
/// fixed), 1 worse (back again); `show -f json` says it in `since.verdict`.
/// The program's own failure is 6, never its own status (36.0: a program's
/// exit 1 or 3 read as a verdict of worse or the same); `show -f json` keeps
/// the program's own in `run.exitCode`.
#[test]
fn run_verdict_exits_with_the_change_since_the_run_before() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    let tour = t.path().join("data/tour");
    let job = t.path().join("job.py");
    let record = |from: &str, file: &str| {
        std::fs::copy(tour.join(from), &job).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(["run", "--demo", "--verdict", "-o", file, "--"])
            .arg(env!("CARGO_BIN_EXE_sonde"))
            .args(["demo-job", "job.py"])
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .output()
            .unwrap();
        (o.status.code(), stderr(&o))
    };
    let verdict = |file: &str| {
        let o = sonde_in(t.path(), t.path(), &["show", file, "-f", "json"]);
        let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
        j["since"]["verdict"].clone()
    };
    let (code, err) = record("export.py", "a.sonde");
    assert_eq!(code, Some(5), "{err}");
    assert!(err.contains("verdict: unclear"), "{err}");
    assert_eq!(record("export.py", "b.sonde").0, Some(3));
    assert_eq!(verdict("b.sonde"), "same");
    assert_eq!(record("export-fixed.py", "c.sonde").0, Some(0));
    assert_eq!(verdict("c.sonde"), "better");
    assert_eq!(record("export.py", "d.sonde").0, Some(1));
    assert_eq!(verdict("d.sonde"), "worse");
    // the program's failure: no verdict read of it, an exit of its own
    for code in ["1", "3", "7"] {
        let o = sonde_in(
            t.path(),
            t.path(),
            &[
                "run",
                "--demo",
                "--verdict",
                "-o",
                &format!("failed-{code}.sonde"),
                "--",
                "sh",
                "-c",
                &format!("exit {code}"),
            ],
        );
        assert_eq!(o.status.code(), Some(6), "{}", stderr(&o));
        assert!(
            stderr(&o).contains(&format!(
                "verdict: none, the program failed (exit {code}); sonde exits 6"
            )),
            "{}",
            stderr(&o)
        );
        let o = sonde_in(
            t.path(),
            t.path(),
            &["show", &format!("failed-{code}.sonde"), "-f", "json"],
        );
        let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
        assert_eq!(j["run"]["exitCode"], code.parse::<i64>().unwrap());
    }
    // said of a program's run: not of the tour, nor of a trial
    let o = sonde_in(t.path(), t.path(), &["run", "--demo", "--verdict"]);
    assert_eq!(o.status.code(), Some(64));
    let o = sonde_in(
        t.path(),
        t.path(),
        &["run", "--demo", "--verdict", "--trial", "--", "true"],
    );
    assert_eq!(o.status.code(), Some(64));
}

/// 43.0: a verdict that rests on the time alone is confirmed: the program
/// runs again, and one slow run of a busy machine is no change; a program
/// slow each time is. `--once` judges the one run, as before.
#[cfg(unix)]
#[test]
fn a_verdict_on_the_time_alone_is_confirmed_by_running_again() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    std::fs::copy(
        t.path().join("data/tour/export-fixed.py"),
        t.path().join("job.py"),
    )
    .unwrap();
    // slow as many times as `slow` has lines
    let sonde = env!("CARGO_BIN_EXE_sonde");
    std::fs::write(
        t.path().join("job.sh"),
        format!(
            "echo ran >> ran\n{sonde} demo-job job.py || exit 1\n\
             if [ -s slow ]; then sed -i.old 1d slow; sleep 4; fi\n"
        ),
    )
    .unwrap();
    let run = |slow: usize, file: &str, more: &[&str]| {
        std::fs::write(t.path().join("slow"), "x\n".repeat(slow)).unwrap();
        std::fs::write(t.path().join("ran"), "").unwrap();
        let mut args = vec!["run", "--demo", "--verdict", "-o", file];
        args.extend(more);
        args.extend(["--", "sh", "job.sh"]);
        let o = sonde_in(t.path(), t.path(), &args);
        let ran = std::fs::read_to_string(t.path().join("ran")).unwrap();
        (o.status.code(), ran.lines().count(), stderr(&o))
    };
    let (code, ran, err) = run(0, "a.sonde", &[]);
    assert_eq!((code, ran), (Some(5), 1), "{err}");
    // slow the once: run again, and the same
    let (code, ran, err) = run(1, "b.sonde", &[]);
    assert_eq!((code, ran), (Some(3), 2), "{err}");
    assert!(
        err.contains("only its time says worse: running it again to confirm (--once does not)"),
        "{err}"
    );
    let o = sonde_in(t.path(), t.path(), &["show", "b.sonde", "-f", "json"]);
    let j: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(j["since"]["verdict"], "same");
    let again = &j["since"]["change"]["againMs"];
    assert!(again.is_number(), "{again}");
    // the runs that confirm are not kept
    assert!(!t.path().join("trials").exists());
    // slow each time: worse, said after two more (the run slowed the once
    // is neither the time to beat nor widens what its runs vary by)
    let (code, ran, err) = run(3, "c.sonde", &[]);
    assert_eq!((code, ran), (Some(1), 3), "{err}");
    assert!(err.contains("running it a last time to confirm"), "{err}");
    // one run alone
    let (code, ran, err) = run(1, "d.sonde", &["--since", "a.sonde", "--once"]);
    assert_eq!((code, ran), (Some(1), 1), "{err}");
    let o = sonde_in(
        t.path(),
        t.path(),
        &["run", "--demo", "--once", "--", "true"],
    );
    assert_eq!(o.status.code(), Some(64), "--once is of --verdict");
}

/// The pull request's comment carries the report's link at its head, each
/// finding the change brought with its fix and the command that sees it
/// work (its verdict the exit), folded; a run better than its baseline is
/// told the budget it may be held to now.
#[test]
fn the_comment_folds_the_fix_and_its_verdict_and_tightens_a_budget_bettered() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    let tour = t.path().join("data/tour");
    let record = |from: &str, file: &str| {
        std::fs::copy(tour.join(from), t.path().join("job.py")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(["run", "--demo", "-o", file, "--"])
            .arg(env!("CARGO_BIN_EXE_sonde"))
            .args(["demo-job", "job.py"])
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .no_aws(t.path())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    };
    record("export-fixed.py", "fixed.sonde");
    record("export.py", "unfixed.sonde");
    let md = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
            .args(args)
            .args(["--config", &*budget("max-requests = 100"), "-f", "markdown"])
            .current_dir(t.path())
            .env("SONDE_CONFIG_DIR", t.path().join("config"))
            .env("SONDE_DATA_DIR", t.path().join("data"))
            .env("SONDE_REPORT_URL", "https://x.test/r")
            .no_aws(t.path())
            .output()
            .unwrap();
        stdout(&o)
    };
    let worse = md(&["check", "unfixed.sonde", "--baseline", "fixed.sonde"]);
    let head: Vec<&str> = worse.lines().take(3).collect();
    assert!(
        head[2].starts_with("[The report](https://x.test/r)"),
        "{worse}"
    );
    let fold = worse
        .split_once("<details><summary>The fix, and how to see it work</summary>")
        .map(|(_, f)| f)
        .unwrap_or_else(|| panic!("{worse}"));
    assert!(fold.contains("`job.py:"), "{fold}");
    assert!(fold.contains("```python\n"), "{fold}");
    assert!(fold.contains("s3.get_object("), "{fold}");
    assert!(fold.contains("sonde run -e demo --verdict -- "), "{fold}");
    // (no `--since`: the runner's file is no reader's)
    assert!(!fold.contains("--since"), "{fold}");
    assert!(!fold.contains(" -o "), "{fold}");
    assert!(!worse.contains("Tighten the budget"), "{worse}");
    let better = md(&["check", "fixed.sonde", "--baseline", "unfixed.sonde"]);
    assert!(
        better.contains("**Tighten the budget**")
            && better.contains("`max-requests = 10` (now 100)"),
        "{better}"
    );
    assert!(!better.contains("<details><summary>The fix"), "{better}");
}

/// 34.9.0: after the tour, `check --init` in the folder wrote the tour's
/// step (`run: "sonde run --demo"`, `run-args: "--demo"`): the folder's own
/// program's is written, and the tour's run named is refused.
#[test]
fn check_init_after_the_tour_writes_the_folders_program_not_the_tours() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a");
    std::fs::create_dir_all(&a).unwrap();
    let r = sonde_in(
        t.path(),
        &a,
        &[&["run", "--demo", "--"][..], &one_request(&a)].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    // the tour, later, from the same folder
    let tour = sonde_in(t.path(), &a, &["run", "--demo"]);
    assert_eq!(tour.status.code(), Some(0), "{}", stderr(&tour));
    let init = sonde_in(t.path(), &a, &["check", "--init"]);
    assert_eq!(init.status.code(), Some(0), "{}", stderr(&init));
    let text = std::fs::read_to_string(a.join("sonde.toml")).unwrap();
    assert!(text.contains("name = \"get\""), "{text}");
    assert!(
        !stdout(&init).contains("sonde run --demo\""),
        "{}",
        stdout(&init)
    );
    // the tour alone: nothing of the folder's to write
    let b = t.path().join("b");
    std::fs::create_dir_all(&b).unwrap();
    assert_eq!(
        sonde_in(t.path(), &b, &["run", "--demo"]).status.code(),
        Some(0)
    );
    let init = sonde_in(t.path(), &b, &["check", "--init"]);
    assert_eq!(init.status.code(), Some(64), "{}", stdout(&init));
    assert!(!b.join("sonde.toml").exists());
    // the tour's run named: refused, said why
    let runs = sonde(t.path(), &["runs", "-f", "json"]);
    let list: serde_json::Value = serde_json::from_str(&stdout(&runs)).unwrap();
    let tour_run = list
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["program"] == "tour")
        .and_then(|r| r["path"].as_str())
        .unwrap()
        .to_string();
    let init = sonde_in(t.path(), &b, &["check", &tour_run, "--init"]);
    assert_eq!(init.status.code(), Some(64));
    assert!(stderr(&init).contains("tour"), "{}", stderr(&init));
    assert!(!b.join("sonde.toml").exists());
}

/// A finding that grew past what `[check.findings]` knows is said in CI on
/// the line of code that sent it, as that, and with what to do.
#[test]
fn a_grown_finding_is_annotated_on_its_line_with_what_to_do() {
    let t = tempfile::tempdir().unwrap();
    // the tour's job before its fix, run as a program's: its findings
    let first = job_run(t.path()).to_string_lossy().into_owned();
    let cfg = t.path().join("sonde.toml");
    let init = sonde(
        t.path(),
        &["check", &first, "--init", "--config", cfg.to_str().unwrap()],
    );
    assert_eq!(init.status.code(), Some(0), "{}", stderr(&init));
    // every known finding said to be one fewer than the run has
    let text = std::fs::read_to_string(&cfg).unwrap();
    let mut findings = false;
    let lowered: Vec<String> = text
        .lines()
        .map(|l| {
            if l == "[check.findings]" {
                findings = true;
            }
            match l.rsplit_once(" = ") {
                Some((k, n)) if findings && k.starts_with('"') => {
                    format!("{k} = {}", n.parse::<usize>().unwrap().saturating_sub(1))
                }
                _ => l.to_string(),
            }
        })
        .collect();
    std::fs::write(&cfg, lowered.join("\n")).unwrap();
    let c = sonde(
        t.path(),
        &[
            "check",
            &first,
            "--config",
            cfg.to_str().unwrap(),
            "-f",
            "github",
        ],
    );
    assert_eq!(c.status.code(), Some(1), "{}", stdout(&c));
    let line = stdout(&c)
        .lines()
        .find(|l| l.contains("title=sonde: a known finding grew::"))
        .map(String::from)
        .unwrap_or_else(|| panic!("{}", stdout(&c)));
    assert!(line.starts_with("::error file="), "{line}");
    assert!(line.contains(",line="), "{line}");
    assert!(line.contains("grew ") && line.contains("Fix it"), "{line}");
    // the pull request's comment names it too, where it is and what to do
    let md = sonde(
        t.path(),
        &[
            "check",
            &first,
            "--config",
            cfg.to_str().unwrap(),
            "-f",
            "markdown",
        ],
    );
    let md = stdout(&md);
    let item = md
        .lines()
        .skip_while(|l| !l.contains("Findings past `[check.findings]`"))
        .find(|l| l.starts_with("- grew "))
        .unwrap_or_else(|| panic!("{md}"));
    assert!(
        item.contains(" — `") && item.contains("its reason in `[check.findings]`"),
        "{item}"
    );
    assert!(item.contains("in `[check.findings]` (`\""), "{item}");
}

/// `show` of a run in a folder sonde keeps nothing in (a file someone sent)
/// only reads it: no index, no cache, no program history is left beside
/// it.
#[test]
fn show_of_a_file_from_elsewhere_leaves_nothing_beside_it() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    let first = tour_runs(t.path())[1].clone();
    // a copy elsewhere, shown: nothing is written beside it
    let sent = t.path().join("sent");
    std::fs::create_dir_all(&sent).unwrap();
    let from = t
        .path()
        .join("data")
        .join("runs")
        .join(format!("{first}.sonde"));
    std::fs::copy(&from, sent.join("theirs.sonde")).unwrap();
    for args in [&["-f", "json"][..], &[]] {
        let s = sonde(
            t.path(),
            &[
                &["show", sent.join("theirs.sonde").to_str().unwrap()][..],
                args,
            ]
            .concat(),
        );
        assert_eq!(s.status.code(), Some(0), "{}", stderr(&s));
    }
    let beside: Vec<String> = std::fs::read_dir(&sent)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(beside, vec!["theirs.sonde".to_string()]);
}

/// A file named bare (`show theirs.sonde`, from its folder) by a sonde with
/// no runs folder yet (a fresh CI runner) is from elsewhere too: nothing is
/// written beside it (34.4.0 read its empty folder as the runs folder).
#[test]
fn show_of_a_bare_file_name_with_no_runs_folder_leaves_nothing_beside_it() {
    let made = tempfile::tempdir().unwrap();
    let name = demo_run(made.path());
    let t = tempfile::tempdir().unwrap();
    let sent = t.path().join("sent");
    std::fs::create_dir_all(&sent).unwrap();
    std::fs::copy(
        made.path()
            .join("data")
            .join("runs")
            .join(format!("{name}.sonde")),
        sent.join("theirs.sonde"),
    )
    .unwrap();
    for args in [&["-f", "json"][..], &[]] {
        let s = sonde_in(
            t.path(),
            &sent,
            &[&["show", "theirs.sonde"][..], args].concat(),
        );
        assert_eq!(s.status.code(), Some(0), "{}", stderr(&s));
    }
    let beside: Vec<String> = std::fs::read_dir(&sent)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(beside, vec!["theirs.sonde".to_string()]);
}

/// A file of logs imported is no program's run: `check --init` on it is
/// refused and says where the loop is (an import of the logs where they are
/// delivered), not written as a sonde.toml no later run would be held to.
#[test]
fn check_init_of_a_file_import_points_to_the_logs_loop() {
    let t = tempfile::tempdir().unwrap();
    let log = concat!(
        "79a5 lake [06/Feb/2026:00:00:38 +0000] 192.0.2.3 - 3E57 REST.GET.OBJECT t/a \"GET /lake/t/a HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
        "79a5 lake [06/Feb/2026:00:00:39 +0000] 192.0.2.3 - 3E58 REST.GET.OBJECT t/b \"GET /lake/t/b HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
    );
    let file = t.path().join("access.log");
    std::fs::write(&file, log).unwrap();
    let out = t.path().join("prod.sonde");
    let o = sonde(
        t.path(),
        &[
            "import",
            file.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let cfg = t.path().join("sonde.toml");
    let init = sonde(
        t.path(),
        &[
            "check",
            out.to_str().unwrap(),
            "--init",
            "--config",
            cfg.to_str().unwrap(),
        ],
    );
    assert_eq!(init.status.code(), Some(64), "{}", stderr(&init));
    assert!(
        stderr(&init).contains("sonde import s3://BUCKET/PREFIX"),
        "{}",
        stderr(&init)
    );
    assert!(!cfg.exists());
}

/// `check --init` writes a file `check` reads, whatever the command holds:
/// a line break in it stays inside the comment that names it (34.3 let the
/// rest of the command out as TOML). A run of no command (a proxy left
/// listening, the program `proxy`) is no import: its file is written.
#[test]
fn check_init_of_a_command_with_a_line_break_or_of_no_command_writes_a_file_check_reads() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::write(
        a.join("get.sh"),
        "curl -s -o /dev/null --aws-sigv4 aws:amz:us-east-1:s3 --user \"$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY\" \"$AWS_ENDPOINT_URL/demo/reports/2026-q1.csv\"\n",
    )
    .unwrap();
    let r = sonde_in(
        t.path(),
        &a,
        &["run", "--demo", "--", "sh", "-c", "sh get.sh\nx=1"],
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let init = sonde_in(t.path(), &a, &["check", "--init"]);
    assert_eq!(init.status.code(), Some(0), "{}", stderr(&init));
    let ck = sonde_in(t.path(), &a, &["check"]);
    assert_eq!(ck.status.code(), Some(0), "{}{}", stdout(&ck), stderr(&ck));
    // the same run with no command: a proxy's
    let runs = t.path().join("data").join("runs");
    let file = std::fs::read_dir(&runs)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "sonde"))
        .unwrap();
    let text = sonde_analysis::run::RunFile::open(&file).unwrap();
    let mut header = text.header.clone();
    header.command = None;
    header.name = None;
    let proxy = t.path().join("proxy.sonde");
    sonde_analysis::import::save(
        &sonde_analysis::run::RunFile {
            header,
            records: text.records.clone(),
            logs: Vec::new(),
            vitals: Default::default(),
            afresh: false,
        },
        &proxy,
    )
    .unwrap();
    let cfg = t.path().join("proxy.toml");
    let init = sonde(
        t.path(),
        &[
            "check",
            proxy.to_str().unwrap(),
            "--init",
            "--config",
            cfg.to_str().unwrap(),
        ],
    );
    assert_eq!(init.status.code(), Some(0), "{}", stderr(&init));
    assert!(cfg.is_file());
}

/// 34.7.0: `replay RUN` with no endpoint configured asked for one, where
/// `run` and `endpoints test` take the AWS default chain (D-424).
#[test]
fn a_replay_with_no_endpoint_configured_goes_where_run_records() {
    let t = tempfile::tempdir().unwrap();
    let run = demo_run(t.path());
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["replay", &run])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .env("AWS_ACCESS_KEY_ID", "AKIDEXAMPLE")
        .env("AWS_SECRET_ACCESS_KEY", "secret")
        .env("AWS_REGION", "eu-west-1")
        .output()
        .unwrap();
    // its dry run, on the default chain's store
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    assert!(
        stderr(&o)
            .contains("no endpoint configured: the AWS default credentials and region eu-west-1"),
        "{}",
        stderr(&o)
    );
}

/// 34.7.0: `show` of a run whose folder's sonde.toml does not read dropped
/// its `expect` in silence: said once, as `run` would refuse it.
#[test]
fn show_says_once_that_the_runs_sonde_toml_does_not_read() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("r.sonde");
    let mut h = sonde_analysis::run::RunHeader::new("e", "http://e", "r", Some("true".into()));
    h.cwd = Some(t.path().to_string_lossy().into_owned());
    sonde_analysis::run::RunWriter::create(&path, &h)
        .unwrap()
        .flush()
        .unwrap();
    std::fs::write(t.path().join("sonde.toml"), "[check\nmax-requests = 1\n").unwrap();
    let o = sonde(t.path(), &["show", path.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let err = stderr(&o);
    assert_eq!(
        err.matches("(its [check.findings] is not read)").count(),
        1,
        "{err}"
    );
    assert!(err.contains("sonde.toml"), "{err}");
}

/// 34.7.0's review: a trial that broke was said three times by `show` (a
/// diagnosis, `! new` since the run before, under faults) and twice by
/// `check` (its row, then its finding): once each now, with its fix.
#[test]
fn what_a_trial_did_not_survive_is_said_once() {
    use sonde_analysis::trial::{Said, TrialFinding, Where};
    let t = tempfile::tempdir().unwrap();
    let file = run_of(
        t.path(),
        "run.sonde",
        "python etl.py",
        "2026-11-09T02:00:00Z",
    );
    let mut broke: Vec<sonde_analysis::trial::Trial> = serde_json::from_str(
        r#"[{"scenario":"slowdown","about":"503 SlowDown","standing":"broke","exit":1,"cleanExit":0,
            "faults":2,"retried":0,"droppedReads":2,"droppedWrites":0,"attempts":1,"requests":10,
            "cleanRequests":13,"leftUploads":0,"wroteTwice":0,"reasons":["exited 1"]}]"#,
    )
    .unwrap();
    broke[0].finding = Some(TrialFinding {
        why: vec![vec![Said {
            key: "trial.why.reads".into(),
            args: [("n", "2"), ("s", "s"), ("it", "them")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }]],
        at: Some(Where {
            kind: "GetObject".into(),
            key: "b/state".into(),
            caller: Some("etl.py:12 in load".into()),
        }),
        sdk: Some("boto3 1.34".into()),
        advice: Some(Said {
            key: "trial.advice.retry".into(),
            args: Default::default(),
        }),
        callers: Vec::new(),
    });
    sonde_analysis::trial::save(&file, &broke).unwrap();
    let f = file.to_str().unwrap();
    let shown = stdout(&sonde(t.path(), &["show", f]));
    assert_eq!(shown.matches("broke under slowdown").count(), 1, "{shown}");
    let faults = &shown[shown.find("Under faults:").expect("under faults")..];
    assert!(faults.contains("broke under slowdown"), "{shown}");
    let checked = stdout(&sonde(t.path(), &["check", f]));
    assert_eq!(
        checked.matches("gave up on 2 failed reads").count(),
        1,
        "{checked}"
    );
    assert!(!checked.contains("broke     slowdown"), "{checked}");
    // a failed check ends with what to do next
    assert!(
        checked
            .trim_end()
            .lines()
            .last()
            .unwrap()
            .starts_with("next: "),
        "{checked}"
    );
}

/// 34.7.0's review: `verify` said `--name` sonde.toml's [program] name gives
/// already, and `runs`' program column was a command where `-f json`'s
/// `program` is one name.
#[test]
fn verify_says_no_flag_the_command_takes_anyway_and_runs_names_the_program() {
    let t = tempfile::tempdir().unwrap();
    demo_run(t.path());
    std::fs::copy(
        t.path().join("data/tour/export.py"),
        t.path().join("job.py"),
    )
    .unwrap();
    std::fs::write(
        t.path().join("sonde.toml"),
        "[program]\nname = \"job\"\nruns = \"job\"\n",
    )
    .unwrap();
    let out = t.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let first = out.join("job1.sonde");
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--demo", "--name", "job", "-o"])
        .arg(&first)
        .arg("--")
        .arg(env!("CARGO_BIN_EXE_sonde"))
        .args(["demo-job", "job.py"])
        .current_dir(t.path())
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let shown = sonde(t.path(), &["show", first.to_str().unwrap(), "-f", "json"]);
    let j: serde_json::Value = serde_json::from_str(&stdout(&shown)).unwrap();
    let verify = j["verify"].as_str().unwrap();
    assert!(verify.starts_with("sonde run -e demo -o "), "{verify}");
    assert!(!verify.contains("--name"), "{verify}");
    // the program's own time, and the column `runs` says it by
    assert!(
        j["summary"]["programMs"]
            .as_f64()
            .is_some_and(|ms| ms > 0.0),
        "{}",
        j["summary"]
    );
    let table = stdout(&sonde(t.path(), &["runs"]));
    let row = table
        .lines()
        .find(|l| l.contains("job1.sonde"))
        .unwrap_or_else(|| panic!("{table}"));
    assert!(row.contains(" job ") && !row.contains("demo-job"), "{row}");
}

/// `-e demo` is the built-in store wherever an endpoint is taken, started
/// for the command with its buckets; a dry run's `--yes` finds its plan
/// though the store's port is new each time.
#[test]
fn every_command_that_takes_an_endpoint_reaches_the_demo_store() {
    let t = tempfile::tempdir().unwrap();
    let uploads = sonde(t.path(), &["bucket", "uploads", "-e", "demo", "-b", "demo"]);
    // two stale uploads: exit 4, and the next lines name the store as given
    assert_eq!(uploads.status.code(), Some(4), "{}", stderr(&uploads));
    assert!(
        stdout(&uploads).contains("`sonde bucket abort-uploads -e demo -b demo"),
        "{}",
        stdout(&uploads)
    );
    let abort = ["bucket", "abort-uploads", "-e", "demo", "-b", "demo"];
    assert_eq!(sonde(t.path(), &abort).status.code(), Some(4));
    let yes = sonde(t.path(), &[&abort[..], &["--yes"]].concat());
    assert_eq!(yes.status.code(), Some(0), "{}", stderr(&yes));
    let test = sonde(t.path(), &["endpoints", "test", "demo"]);
    assert_eq!(test.status.code(), Some(0), "{}", stderr(&test));
    let ran = sonde(t.path(), &["run", "-e", "demo", "--", "true"]);
    assert_eq!(ran.status.code(), Some(0), "{}", stderr(&ran));
}

/// `show -f json --requests` streams its document: an error once some of it
/// is written (here, stdout that cannot take it) is said on stderr and by
/// the exit code, never as a JSON error after half a document.
#[cfg(target_os = "linux")]
#[test]
fn an_error_mid_stream_is_no_second_json_document() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(sonde(t.path(), &["run", "--demo"]).status.code(), Some(0));
    let run = tour_runs(t.path()).remove(0);
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["show", &run, "--requests", "-f", "json"])
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .no_aws(t.path())
        .stdout(full)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(70), "{}", stderr(&o));
    assert!(stderr(&o).starts_with("sonde: "), "{}", stderr(&o));
    assert!(!stderr(&o).contains("failed printing"), "{}", stderr(&o));
}

/// A run's file keeps its command with the secret hidden; `verify` here runs
/// it as typed, never with `…` for an argument; the same file read on
/// another machine has no `verify`, and says why (D-586).
#[test]
fn verify_runs_the_command_as_typed_here_and_none_with_a_hidden_value_elsewhere() {
    let t = tempfile::tempdir().unwrap();
    let out = t.path().join("r.sonde");
    let o = sonde(
        t.path(),
        &[
            "run",
            "--demo",
            "-o",
            out.to_str().unwrap(),
            "--",
            "true",
            "--password=hunter2",
            "--partition-key",
            "dt",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let kept = sonde_analysis::run::RunFile::open_lean(&out)
        .unwrap()
        .header
        .command
        .unwrap();
    assert!(!kept.contains("hunter2"), "{kept}");
    assert!(kept.contains("--password=…"), "{kept}");
    let shown = |dirs: &Path| -> serde_json::Value {
        let o = sonde(dirs, &["show", out.to_str().unwrap(), "-f", "json"]);
        serde_json::from_slice(&o.stdout).unwrap()
    };
    let here = shown(t.path());
    let verify = here["verify"].as_str().unwrap();
    assert!(
        verify.ends_with("-- true --password=hunter2 --partition-key dt"),
        "{verify}"
    );
    assert!(here.get("verifyMissing").is_none(), "{here}");
    let other = tempfile::tempdir().unwrap();
    let there = shown(other.path());
    assert!(there["verify"].is_null(), "{there}");
    assert!(
        there["verifyMissing"]
            .as_str()
            .is_some_and(|w| w.contains("values hidden")),
        "{there}"
    );
}

/// 38.0: a usage error's hint names the next step where there is one (37.0
/// said "`sonde help <command>` lists its flags" of each), and nothing to
/// check has a code of its own.
#[test]
fn a_usage_error_names_its_next_step() {
    let t = tempfile::tempdir().unwrap();
    let r = sonde_in(
        t.path(),
        t.path(),
        &[&["run", "--demo", "--"][..], &one_request(t.path())].concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let error = |args: &[&str]| {
        let c = sonde_in(t.path(), t.path(), args);
        assert_eq!(c.status.code(), Some(64), "{args:?}: {}", stderr(&c));
        let e: serde_json::Value = serde_json::from_slice(&c.stdout).unwrap();
        (e["error"].clone(), stderr(&c))
    };
    let (e, said) = error(&["check", "--baseline", "auto", "-f", "json"]);
    assert_eq!(e["code"], "nothing-to-check", "{e}");
    assert!(e["hint"].as_str().unwrap().contains("--init"), "{e}");
    // (no "held to sonde.toml's limits" before "nothing checked")
    assert!(!said.contains("limits alone"), "{said}");
    let c = sonde_in(t.path(), t.path(), &["check", "--init"]);
    assert_eq!(c.status.code(), Some(0), "{}", stderr(&c));
    for args in [
        &["check", "--init", "-f", "json"][..],
        &["check", "--baseline", "http://x.test/r.sonde", "-f", "json"],
        &["check", "--init", "--set-baseline", "-f", "json"],
        &["endpoints", "test", "-f", "json"],
    ] {
        let (e, _) = error(args);
        let hint = e["hint"].as_str().unwrap();
        assert!(!hint.contains("sonde help"), "{args:?}: {e}");
    }
}

/// 38.0: a run limited by its client's pool, more at once getting more
/// done, has a diagnosis of it, first, with the SDK's larger pool: what an
/// agent following the plan reaches, in text and in JSON.
#[test]
fn a_pool_too_small_is_in_the_plan_with_its_setting() {
    use reqlog::Sink;
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("pool.sonde");
    let h = sonde_analysis::run::RunHeader::new(
        "e",
        "http://127.0.0.1:9",
        "us-east-1",
        Some("python3 etl.py".into()),
    );
    let w = sonde_analysis::run::RunWriter::create(&path, &h).unwrap();
    let t0 = chrono::Utc::now();
    let (mut at, mut id) = (0.0, 0u64);
    // a few waves of 4 and 8 at once, then most of the run at 16, each as fast
    for (k, waves) in [(4u64, 20), (8, 20), (16, 60)] {
        for _ in 0..waves {
            for _ in 0..k {
                id += 1;
                let mut r = reqlog::Record {
                    id,
                    time: t0 + chrono::Duration::microseconds((at * 1000.0) as i64),
                    method: "GET".into(),
                    kind: "GetObject".into(),
                    bucket: Some("b".into()),
                    key: Some(format!("k{id}").into()),
                    status: Some(200),
                    latency_ms: 50.0,
                    ..Default::default()
                };
                r.first_byte_ms = Some(45.0).into();
                r.lists_mut().request_headers.push(reqlog::Header::new(
                    "user-agent",
                    "Boto3/1.44.2 md/Botocore#1.44.2 Botocore/1.44.2",
                ));
                w.write(&r);
            }
            at += 50.0;
        }
    }
    w.flush().unwrap();
    drop(w);
    let file = path.to_str().unwrap();
    let o = sonde(t.path(), &["show", file]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let text = stdout(&o);
    assert!(
        text.contains(
            "requests queued at 16 at once, the client's most, and more at once got more done"
        ),
        "{text}"
    );
    assert!(text.contains("if the store keeps up"), "{text}");
    assert!(text.contains("Config(max_pool_connections=32)"), "{text}");
    let o = sonde(t.path(), &["show", file, "-f", "json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let d = &v["diagnoses"][0];
    assert_eq!(d["kind"], "obs.pool", "{d}");
    assert!(d["savesMs"].as_f64().unwrap() > 0.0, "{d}");
    assert_eq!(d["members"][0]["fix"]["sdk"], "python", "{d}");
}

/// eval40 G7: a store never reached was said, then "limited by your
/// program's own work: 98% of the run's time", where the app says only why
/// (D-695). Every request failed: the CLI says why, as the app does, and
/// which endpoint to test; and a run whose requests failed with codes says
/// them, not the program's work either.
#[test]
fn a_run_whose_every_request_failed_says_why_and_not_what_limits_it() {
    use reqlog::Sink;
    let t = tempfile::tempdir().unwrap();
    let write = |name: &str, f: &dyn Fn(&mut reqlog::Record)| {
        let path = t.path().join(name);
        let mut h = sonde_analysis::run::RunHeader::new(
            "dead",
            "http://127.0.0.1:9",
            "us-east-1",
            Some("python3 etl.py".into()),
        );
        h.program_ms = Some(2000.0);
        let w = sonde_analysis::run::RunWriter::create(&path, &h).unwrap();
        let t0 = chrono::Utc::now();
        for id in 1..=5u64 {
            let mut r = reqlog::Record {
                id,
                time: t0 + chrono::Duration::milliseconds(id as i64 * 300),
                method: "GET".into(),
                kind: "ListObjectsV2".into(),
                bucket: Some("b1".into()),
                latency_ms: 2.0,
                ..Default::default()
            };
            f(&mut r);
            w.write(&r);
        }
        w.flush().unwrap();
        drop(w);
        path.to_str().unwrap().to_string()
    };
    let lost = write("lost.sonde", &|r| {
        r.rare_mut().transport_error =
            Some("tcp connect error: Connection refused (os error 111)".into());
    });
    let o = sonde(t.path(), &["show", &lost]);
    let text = stdout(&o);
    assert!(
        text.contains("sonde could not reach http://127.0.0.1:9: connection refused; `sonde endpoints test dead` says what is wrong"),
        "{text}"
    );
    assert!(!text.contains("limited by"), "{text}");
    // the store's own refusals: those, first
    let refused = write("refused.sonde", &|r| {
        r.status = Some(403);
        r.rare_mut().error_body = Some("<Error><Code>AccessDenied</Code></Error>".into());
    });
    let text = stdout(&sonde(t.path(), &["show", &refused]));
    assert!(
        text.contains("\n  every request failed (AccessDenied)"),
        "{text}"
    );
    assert!(!text.contains("limited by"), "{text}");
}

/// Each flag 39.0 took away says what is written now (64), rather than
/// clap's guess or a scenario run as the program.
#[test]
fn a_flag_gone_in_39_names_what_replaced_it() {
    let t = tempfile::tempdir().unwrap();
    let said = |args: &[&str], want: &str| {
        let o = sonde(t.path(), args);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.status.code(), Some(64), "{args:?}: {err}");
        assert!(err.contains(want), "{args:?}: {err}");
    };
    said(
        &["share", "--baseline", "a.sonde", "b.sonde"],
        "`sonde share a.sonde RUN`",
    );
    said(
        &[
            "bucket",
            "abort-uploads",
            "-b",
            "x",
            "-e",
            "demo",
            "--older-than-days",
            "3",
        ],
        "--days 3",
    );
    said(
        &[
            "bucket",
            "abort-uploads",
            "-b",
            "x",
            "-e",
            "demo",
            "--plan",
            "p1",
            "--yes",
        ],
        "--yes confirms the latest dry run",
    );
    said(
        &[
            "bucket",
            "lifecycle",
            "-b",
            "x",
            "-e",
            "demo",
            "--plan",
            "p1",
        ],
        "--yes confirms the latest dry run",
    );
    said(
        &["run", "--fault", "slowdown", "--", "true"],
        "--trial=slowdown",
    );
    // `--trial S` with no `=`: S is the scenario, not the program
    said(
        &["run", "--trial", "slowdown", "--", "true"],
        "--trial=slowdown",
    );
    said(
        &["run", "--trial", "slowdown:3,error", "--", "true"],
        "--trial=slowdown:3,error",
    );
}

/// 40.0's `check` said "over the baseline since" a run of another folder
/// (another checkout's program of the same name): the runs it walks are
/// those of the run checked's folder and store, as the run before is (D-594).
#[test]
fn over_the_baseline_since_counts_only_this_folders_runs() {
    let t = tempfile::tempdir().unwrap();
    let (a, b) = (t.path().join("a"), t.path().join("b"));
    let gets = |dir: &Path, n: usize| {
        std::fs::write(
            dir.join("get.sh"),
            format!(
                "for i in $(seq {n}); do curl -s -o /dev/null --aws-sigv4 aws:amz:us-east-1:s3 --user \"$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY\" \"$AWS_ENDPOINT_URL/demo/reports/2026-q1.csv\"; done\n"
            ),
        )
        .unwrap();
    };
    let run = |dir: &Path, out: &str| {
        let o = sonde_in(
            t.path(),
            dir,
            &["run", "-e", "demo", "-o", out, "--", "sh", "get.sh"],
        );
        assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    };
    for d in [&a, &b] {
        std::fs::create_dir_all(d).unwrap();
    }
    // the baseline, in a
    gets(&a, 1);
    run(&a, "r1.sonde");
    let o = sonde_in(t.path(), &a, &["check", "r1.sonde", "--set-baseline"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    // another folder's run of `get`, past it
    gets(&b, 4);
    run(&b, "rb.sonde");
    // this folder's first run past it
    gets(&a, 4);
    run(&a, "r2.sonde");
    let o = sonde_in(
        t.path(),
        &a,
        &["check", "r2.sonde", "--baseline", "auto", "-f", "json"],
    );
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    let doc: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let past = &doc["pastSince"];
    assert_eq!(past["runsAgo"], 0, "{past}");
    assert!(!past.to_string().contains("rb.sonde"), "{past}");
}

/// 40.0's `verify` run from another folder (its program not found there)
/// wrote its failed run over the `-o` file with `--force`: a program that
/// failed writes over no run; its run goes beside it, said, with the folder
/// the run it is compared with ran in.
#[test]
fn a_failed_program_writes_over_no_run_with_force() {
    let t = tempfile::tempdir().unwrap();
    let (a, elsewhere) = (t.path().join("a"), t.path().join("elsewhere"));
    for d in [&a, &elsewhere] {
        std::fs::create_dir_all(d).unwrap();
    }
    let r = sonde_in(
        t.path(),
        &a,
        &[
            &["run", "-e", "demo", "-o", "r.sonde", "--"][..],
            &one_request(&a),
        ]
        .concat(),
    );
    assert_eq!(r.status.code(), Some(0), "{}", stderr(&r));
    let kept = std::fs::read(a.join("r.sonde")).unwrap();
    let out = a.join("r.sonde");
    let o = sonde_in(
        t.path(),
        &elsewhere,
        &[
            "run",
            "-e",
            "demo",
            "-o",
            out.to_str().unwrap(),
            "--force",
            "--since",
            out.to_str().unwrap(),
            "--",
            "sh",
            "get.sh",
        ],
    );
    assert_ne!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(std::fs::read(&out).unwrap(), kept, "{}", stderr(&o));
    let said = stderr(&o);
    assert!(
        said.contains("before any request") && said.contains("is kept as it was"),
        "{said}"
    );
    // (the folder as the program ran in it: macOS's temporary folder is a link, /var to /private/var)
    let real = std::fs::canonicalize(&a).unwrap();
    assert!(
        [a.as_path(), real.as_path()]
            .iter()
            .any(|d| said.contains(&format!("ran in {}: run it there", d.display()))),
        "{said}"
    );
    assert!(a.join("r-2.sonde").is_file(), "{said}");
    // a program that succeeds writes over it, as asked
    let o = sonde_in(
        t.path(),
        &a,
        &[
            &["run", "-e", "demo", "-o", "r.sonde", "--force", "--"][..],
            &one_request(&a),
        ]
        .concat(),
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_ne!(std::fs::read(&out).unwrap(), kept);
}

/// `check --help` names every code CI meets: 64 (`nothing-to-check`) is a
/// first run's (40.0 said 1 and 5 alone).
#[test]
fn check_help_names_its_exit_codes() {
    let t = tempfile::tempdir().unwrap();
    let o = sonde(t.path(), &["check", "--help"]);
    assert_eq!(o.status.code(), Some(0));
    let head = stdout(&o).lines().next().unwrap_or_default().to_string();
    for code in ["exit 1", "5 when", "64 when"] {
        assert!(head.contains(code), "{head}");
    }
}

/// 40.0's `bucket uploads -f json` of a prefix with none said its costs
/// `-0.0` (an empty sum of f64).
#[test]
fn no_upload_costs_no_negative_zero() {
    let t = tempfile::tempdir().unwrap();
    let o = sonde(
        t.path(),
        &[
            "bucket", "uploads", "-e", "demo", "-b", "demo", "-p", "nothing/", "-f", "json",
        ],
    );
    let doc: serde_json::Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}{}", stdout(&o), stderr(&o)));
    for k in ["costPerMonth", "costSoFar"] {
        let v = doc[k].as_f64().unwrap();
        assert!(v == 0.0 && v.is_sign_positive(), "{k}: {doc}");
    }
    assert!(!stdout(&o).contains("-0.0"), "{}", stdout(&o));
}

/// 40.0's `check --config` of a file not there said the os error and
/// "`sonde help <command>` lists its flags": the hint names the problem.
#[test]
fn a_config_not_there_is_said_with_its_next_step() {
    let t = tempfile::tempdir().unwrap();
    let o = sonde(
        t.path(),
        &["check", "--config", "nosuch.toml", "-f", "json"],
    );
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    let doc: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let e = &doc["error"];
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("nosuch.toml: no such file"),
        "{doc}"
    );
    assert!(
        e["hint"]
            .as_str()
            .unwrap()
            .contains("--init --config nosuch.toml"),
        "{doc}"
    );
}

/// `--latency`: the demo store answers no sooner than asked, the run says
/// so, and so does the command that runs it again. Of another store, 64.
#[cfg(unix)]
#[test]
fn the_demo_store_answers_as_late_as_asked() {
    let t = tempfile::tempdir().unwrap();
    let get = "for i in 1 2 3; do curl -s -o /dev/null --aws-sigv4 aws:amz:us-east-1:s3 --user \"$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY\" \"$AWS_ENDPOINT_URL/demo/reports/2026-q1.csv\"; done";
    let o = sonde_in(
        t.path(),
        t.path(),
        &[
            "run",
            "-e",
            "demo",
            "--latency",
            "40",
            "-o",
            "r.sonde",
            "--",
            "sh",
            "-c",
            get,
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let shown = sonde_in(
        t.path(),
        t.path(),
        &["show", "r.sonde", "--requests", "-f", "json"],
    );
    let doc: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    let requests = doc["requests"].as_array().unwrap();
    assert_eq!(requests.len(), 3);
    for r in requests {
        assert!(r["latencyMs"].as_f64().unwrap() >= 40.0, "{r}");
    }
    let verify = doc["verify"].as_str().unwrap_or_default();
    assert!(verify.contains("--latency 40"), "{verify}");
    let o = sonde_in(
        t.path(),
        t.path(),
        &[
            "run",
            "--url",
            "http://127.0.0.1:9",
            "--latency",
            "40",
            "--",
            "true",
        ],
    );
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
}
