//! Runs that did not end whole (39.0): killed, or cut short by a full disk.
//! Each is said so, in its record, `show` and `runs`, and is never the run
//! another is compared with. And what keeps the runs folder: `runs prune`.

use std::path::Path;
use std::process::{Command, Output};

use reqlog::Sink;

fn sonde_in(dirs: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(args)
        .current_dir(cwd)
        .env("SONDE_CONFIG_DIR", dirs.join("config"))
        .env("SONDE_DATA_DIR", dirs.join("data"))
        .env_remove("AWS_ENDPOINT_URL")
        .env_remove("AWS_ENDPOINT_URL_S3")
        .env("AWS_EC2_METADATA_DISABLED", "true")
        .output()
        .unwrap()
}

fn sonde(dirs: &Path, args: &[&str]) -> Output {
    sonde_in(dirs, dirs, args)
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}\n{}", String::from_utf8_lossy(&o.stdout), stderr(o)))
}

/// A run of `command` at `path`, its requests `n` GETs, made `minutes` ago;
/// finished whole unless `incomplete` (as a killed sonde leaves it).
fn write_run(path: &Path, command: &str, minutes: i64, n: u64, incomplete: bool) {
    let mut h = sonde_analysis::run::RunHeader::new(
        "adhoc",
        "http://127.0.0.1:9",
        "us-east-1",
        Some(command.into()),
    );
    h.created = chrono::Utc::now() - chrono::Duration::minutes(minutes);
    h.cwd = Some(path.parent().unwrap().to_string_lossy().into_owned());
    h.incomplete = true;
    let w = sonde_analysis::run::RunWriter::create(path, &h).unwrap();
    for id in 1..=n {
        w.write(&reqlog::Record {
            id,
            time: h.created + chrono::Duration::milliseconds(id as i64 * 10),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(format!("k{id}").into()),
            status: Some(200),
            latency_ms: 5.0,
            ..Default::default()
        });
    }
    w.flush().unwrap();
    drop(w);
    if !incomplete {
        sonde_analysis::run::finish(path, Some((h.created, 100.0))).unwrap();
    }
}

/// `sonde run -o FILE` killed (SIGKILL): its program ends with it, and the
/// next `show FILE` finds what it recorded, said incomplete; `runs` too.
#[cfg(unix)]
#[test]
fn a_killed_run_is_found_said_incomplete_and_its_program_ends() {
    let t = tempfile::tempdir().unwrap();
    let pid_file = t.path().join("pid");
    let script = format!("echo $$ > {}; exec sleep 60", pid_file.display());
    let mut child = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--demo", "-o", "k.sonde", "--", "sh", "-c", &script])
        .current_dir(t.path())
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let waited = std::time::Instant::now();
    let pid = loop {
        if let Some(p) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|p| p.trim().parse::<i32>().ok())
        {
            break p;
        }
        assert!(waited.elapsed().as_secs() < 30, "the program never started");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    child.kill().unwrap();
    child.wait().unwrap();
    // the program ends with sonde
    let alive = |pid: i32| {
        Path::new(&format!("/proc/{pid}")).exists() || {
            Command::new("kill")
                .args(["-0", &pid.to_string()])
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        }
    };
    let waited = std::time::Instant::now();
    while alive(pid) {
        assert!(
            waited.elapsed().as_secs() < 10,
            "the program outlived sonde"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!t.path().join("k.sonde").exists());
    let o = sonde(t.path(), &["show", "k.sonde", "-f", "json"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let shown = json(&o);
    assert_eq!(shown["run"]["incomplete"], true, "{}", shown["run"]);
    assert_eq!(shown["since"]["incomplete"], true, "{}", shown["since"]);
    let left: Vec<_> = std::fs::read_dir(t.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".recording"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let o = sonde(t.path(), &["show", "k.sonde"]);
    assert!(
        String::from_utf8_lossy(&o.stdout).contains("· incomplete"),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let runs = json(&sonde(t.path(), &["runs", "-f", "json"]));
    let row = runs
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"].as_str().unwrap().ends_with("k.sonde"))
        .unwrap_or_else(|| panic!("{runs}"));
    assert_eq!(row["incomplete"], true, "{row}");
}

/// Ctrl-C at the terminal reaches sonde's whole group: the guard is not in
/// it, so a program that ignores Ctrl-C still ends with a sonde killed
/// after (39.0: the guard went with Ctrl-C, and the program lived on).
#[cfg(target_os = "linux")]
#[test]
fn a_program_that_ignores_ctrl_c_ends_with_a_sonde_killed_after() {
    use std::os::unix::process::CommandExt;
    let t = tempfile::tempdir().unwrap();
    let pid_file = t.path().join("pid");
    let script = format!(
        "trap '' INT; echo $$ > {}; exec sleep 60",
        pid_file.display()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["run", "--demo", "-o", "k.sonde", "--", "sh", "-c", &script])
        .current_dir(t.path())
        .env("SONDE_CONFIG_DIR", t.path().join("config"))
        .env("SONDE_DATA_DIR", t.path().join("data"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let waited = std::time::Instant::now();
    let pid = loop {
        if let Some(p) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|p| p.trim().parse::<i32>().ok())
        {
            break p;
        }
        assert!(waited.elapsed().as_secs() < 30, "the program never started");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    // Ctrl-C, as a terminal sends it: to sonde's group
    let group = format!("-{}", child.id());
    assert!(
        Command::new("kill")
            .args(["-INT", "--", &group])
            .status()
            .unwrap()
            .success()
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    child.kill().unwrap();
    child.wait().unwrap();
    let waited = std::time::Instant::now();
    while Path::new(&format!("/proc/{pid}")).exists()
        && !std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
    {
        assert!(
            waited.elapsed().as_secs() < 10,
            "the program outlived sonde"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// A run not whole is never the one another is compared with, nor kept as
/// one of the newest N, nor a baseline; a run against it asked for is told
/// why it is not compared.
#[test]
fn a_run_not_whole_is_compared_with_none() {
    let t = tempfile::tempdir().unwrap();
    let runs = t.path().join("data/runs");
    std::fs::create_dir_all(&runs).unwrap();
    // (written in this order: b, not whole, last)
    write_run(&runs.join("a.sonde"), "python3 etl.py", 30, 10, false);
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_run(&runs.join("c.sonde"), "python3 etl.py", 10, 10, false);
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_run(&runs.join("b.sonde"), "python3 etl.py", 20, 3, true);
    let c = runs.join("c.sonde");
    let shown = json(&sonde(
        t.path(),
        &["show", c.to_str().unwrap(), "-f", "json"],
    ));
    assert!(
        shown["since"]["previous"]
            .as_str()
            .is_some_and(|p| p.ends_with("a.sonde")),
        "{}",
        shown["since"]
    );
    // asked for: not compared, and why
    let o = sonde(
        t.path(),
        &[
            "show",
            c.to_str().unwrap(),
            "--since",
            runs.join("b.sonde").to_str().unwrap(),
            "-f",
            "json",
        ],
    );
    assert_eq!(json(&o)["since"]["verdict"], "unclear", "{}", json(&o));
    // no baseline
    let o = sonde(
        t.path(),
        &[
            "check",
            runs.join("b.sonde").to_str().unwrap(),
            "--set-baseline",
        ],
    );
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(stderr(&o).contains("incomplete"), "{}", stderr(&o));
    // nor a budget's source: `--init` refuses it, and nothing to check of it
    // sends to the next whole run, not to `--init` (40.0: a sonde.toml its
    // next whole run failed, and the run itself exited 5)
    let b = runs.join("b.sonde");
    let toml = t.path().join("from-b.toml");
    let o = sonde(
        t.path(),
        &[
            "check",
            b.to_str().unwrap(),
            "--init",
            "--config",
            toml.to_str().unwrap(),
            "-f",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    assert!(!toml.exists());
    let e = json(&o);
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("incomplete"),
        "{e}"
    );
    assert!(
        e["error"]["hint"].as_str().unwrap().contains("sonde run"),
        "{e}"
    );
    let o = sonde(t.path(), &["check", b.to_str().unwrap(), "-f", "json"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    let e = json(&o);
    assert_eq!(e["error"]["code"], "nothing-to-check", "{e}");
    let hint = e["error"]["hint"].as_str().unwrap();
    assert!(
        hint.contains("record the program again")
            && !hint.contains(&format!("check {} --init", b.display())),
        "{e}"
    );
    // nor one named: refused, with what to give instead
    let o = sonde(
        t.path(),
        &[
            "check",
            c.to_str().unwrap(),
            "--baseline",
            runs.join("b.sonde").to_str().unwrap(),
            "-f",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    let e = json(&o);
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("incomplete"),
        "{e}"
    );
    assert!(e["error"]["hint"].as_str().is_some(), "{e}");
    // and one checked passes nothing: fewer requests than its baseline is
    // what it did not get to (unclear, 5), in every format (39.0: the
    // pull request's comment said "within its baseline ✅")
    for format in ["json", "text", "markdown", "github"] {
        let o = sonde(
            t.path(),
            &[
                "check",
                runs.join("b.sonde").to_str().unwrap(),
                "--baseline",
                runs.join("a.sonde").to_str().unwrap(),
                "-f",
                format,
            ],
        );
        assert_eq!(o.status.code(), Some(5), "{}", stderr(&o));
        let out = String::from_utf8_lossy(&o.stdout);
        assert!(out.contains("incomplete"), "{out}");
        match format {
            "json" => {
                let v = json(&o);
                assert_eq!(v["passed"], false, "{v}");
                assert_eq!(v["run"]["incomplete"], true, "{v}");
            }
            "markdown" => {
                let head = out.lines().next().unwrap_or_default();
                assert!(
                    head.starts_with("### sonde: unclear: the run is incomplete")
                        && !head.contains('✅'),
                    "{out}"
                );
                // its fewer requests are what it did not get to, not a gain
                assert!(!out.contains("(-70%)"), "{out}");
            }
            "github" => assert!(
                out.contains("::warning title=sonde check::the run is incomplete"),
                "{out}"
            ),
            _ => {}
        }
    }
    // a whole run's check says nothing of it
    let o = sonde(
        t.path(),
        &[
            "check",
            c.to_str().unwrap(),
            "--baseline",
            runs.join("a.sonde").to_str().unwrap(),
            "-f",
            "json",
        ],
    );
    assert_eq!(json(&o)["run"].get("incomplete"), None, "{}", json(&o));
    // the newest whole one is kept: b counts for none
    let o = sonde(t.path(), &["runs", "prune", "--keep", "1"]);
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    let said = String::from_utf8_lossy(&o.stdout);
    assert!(said.contains("would delete a.sonde"), "{said}");
    assert!(
        !said.contains("c.sonde") && !said.contains("b.sonde"),
        "{said}"
    );
}

/// A run recovered at a path where a failed run was, deleted since, is
/// not that run: it has no exit code of its own (sonde was stopped before
/// the program ended), and its check is unclear, not "the program failed"
/// (39.0: the index's exit 1 of the file deleted was read as its).
#[test]
fn a_recovered_run_inherits_nothing_of_a_deleted_one() {
    let t = tempfile::tempdir().unwrap();
    let runs = t.path().join("data/runs");
    std::fs::create_dir_all(&runs).unwrap();
    write_run(&runs.join("a.sonde"), "python3 etl.py", 30, 10, false);
    let killed = runs.join("killed.sonde");
    write_run(&killed, "python3 etl.py", 20, 10, false);
    sonde_analysis::index::set(&killed, sonde_analysis::index::Change::Exit(1));
    sonde_analysis::index::set(
        &killed,
        sonde_analysis::index::Change::Title(Some("the old one".into())),
    );
    std::fs::remove_file(&killed).unwrap();
    // recorded again at that path, sonde killed before it put it there
    let recording = sonde_analysis::run::recording_path(&killed);
    write_run(&recording, "python3 etl.py", 5, 3, true);
    // written two days ago: where locks are not kept (Windows) one written
    // today is taken for a recording still going, and left to its sonde
    std::fs::File::options()
        .write(true)
        .open(&recording)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400))
        .unwrap();
    let k = killed.to_str().unwrap();
    let o = sonde(t.path(), &["show", k, "-f", "json"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let shown = json(&o);
    assert_eq!(shown["run"]["incomplete"], true, "{}", shown["run"]);
    assert_eq!(shown["run"].get("exitCode"), None, "{}", shown["run"]);
    assert!(sonde_analysis::index::get(&killed).title.is_none());
    let o = sonde(
        t.path(),
        &[
            "check",
            k,
            "--baseline",
            runs.join("a.sonde").to_str().unwrap(),
        ],
    );
    let out = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(5), "{out}{}", stderr(&o));
    assert!(!out.contains("failed (exit 1)"), "{out}");
}

/// A run that failed or sent nothing is compared with none either: it
/// counts for none of the newest N `runs prune --keep` keeps.
#[test]
fn prune_counts_a_failed_or_empty_run_for_none() {
    let t = tempfile::tempdir().unwrap();
    let runs = t.path().join("data/runs");
    std::fs::create_dir_all(&runs).unwrap();
    write_run(&runs.join("a.sonde"), "python3 etl.py", 30, 10, false);
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_run(&runs.join("f.sonde"), "python3 etl.py", 20, 4, false);
    sonde_analysis::index::set(
        &runs.join("f.sonde"),
        sonde_analysis::index::Change::Exit(6),
    );
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_run(&runs.join("e.sonde"), "python3 etl.py", 10, 0, false);
    let o = sonde(t.path(), &["runs", "prune", "--keep", "1"]);
    let said = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{said}{}", stderr(&o));
    assert!(said.contains("nothing to remove"), "{said}");
}

/// `runs prune --keep N` keeps N of each program, the newest by when their
/// file was written (an import's records are the log's old times), and
/// deletes each run's shared page with it.
#[test]
fn prune_keeps_n_of_each_program_by_when_written_and_takes_their_pages() {
    let t = tempfile::tempdir().unwrap();
    let runs = t.path().join("data/runs");
    std::fs::create_dir_all(&runs).unwrap();
    // written in this order, the last one's records a month old
    write_run(&runs.join("a1.sonde"), "python3 a.py", 3, 2, false);
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_run(&runs.join("a2.sonde"), "python3 a.py", 2, 2, false);
    std::thread::sleep(std::time::Duration::from_millis(20));
    write_run(&runs.join("a3.sonde"), "python3 a.py", 40_000, 2, false);
    write_run(&runs.join("b1.sonde"), "python3 b.py", 1, 2, false);
    let page = t
        .path()
        .join("data/shared")
        // (the path as sonde lists it: one separator, as Windows has it)
        .join(format!(
            "a1-{:08x}.html",
            fnv(&t.path().join("data").join("runs").join("a1.sonde"))
        ));
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, "<html>").unwrap();
    let o = sonde(t.path(), &["runs", "prune", "--keep", "1", "--yes"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let mut left: Vec<String> = std::fs::read_dir(&runs)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".sonde"))
        .collect();
    left.sort();
    assert_eq!(left, vec!["a3.sonde", "b1.sonde"]);
    assert!(!page.exists(), "its page goes with it");
}

/// The page name the app gives a run (sonde_core's `shared_page`).
fn fnv(p: &Path) -> u32 {
    p.to_string_lossy().bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x0100_0193)
    })
}

/// `show`, `check` with no run named take the newest import when no run
/// was recorded in the folder (38.0 said "no recorded runs").
#[test]
fn with_only_imports_show_takes_the_newest() {
    let t = tempfile::tempdir().unwrap();
    let runs = t.path().join("data/runs");
    std::fs::create_dir_all(&runs).unwrap();
    write_run(&runs.join("i1.sonde"), "imported from a.log", 5, 3, false);
    write_run(&runs.join("i2.sonde"), "imported from b.log", 4, 4, false);
    let here = t.path().join("elsewhere");
    std::fs::create_dir_all(&here).unwrap();
    let o = sonde_in(t.path(), &here, &["show", "-f", "json"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(json(&o)["summary"]["requests"], 4);
}

/// After `check --set-baseline`, a bare `check` with nothing else to hold
/// the run to points to `--baseline auto`.
#[test]
fn a_baseline_set_is_pointed_to_when_there_is_nothing_to_check() {
    let t = tempfile::tempdir().unwrap();
    let runs = t.path().join("data/runs");
    std::fs::create_dir_all(&runs).unwrap();
    let r = runs.join("r.sonde");
    write_run(&r, "python3 etl.py", 5, 3, false);
    let r = r.to_str().unwrap();
    let o = sonde(t.path(), &["check", r, "--set-baseline"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let o = sonde(t.path(), &["check", r, "-f", "json"]);
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    let e = json(&o);
    assert_eq!(e["error"]["code"], "nothing-to-check", "{e}");
    assert!(
        e["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("--baseline auto"),
        "{e}"
    );
}

/// A command that refuses `--demo` is not told to use it.
#[test]
fn no_such_endpoint_names_the_demo_as_every_command_takes_it() {
    let t = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(t.path().join("config")).unwrap();
    std::fs::write(
        t.path().join("config/config.toml"),
        "[[endpoint]]\nid = \"a\"\nname = \"a\"\nurl = \"http://127.0.0.1:9\"\nregion = \"us-east-1\"\npath-style = true\ncredentials = { kind = \"static\", access-key-id = \"k\", secret-access-key = \"s\" }\n",
    )
    .unwrap();
    let o = sonde(
        t.path(),
        &["bucket", "size", "-b", "b", "-e", "nope", "-f", "json"],
    );
    assert_eq!(o.status.code(), Some(64), "{}", stderr(&o));
    let e = json(&o);
    let hint = e["error"]["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("-e demo") && !hint.contains("--demo"), "{e}");
}
