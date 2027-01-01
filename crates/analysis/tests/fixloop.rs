//! The fix loop on recorded runs of one boto3 program (`etl`, against moto):
//! 1 and 2 the same program twice, 3 without its HEAD before each GET, 4
//! also without small files uploaded in parts, 5 both undone. A finding
//! keeps its identity across runs; fixed is gone at any threshold, less is
//! under it; what a fix saved is the run's wall time and cost, against what
//! was predicted and the program's own noise.

use std::path::{Path, PathBuf};

use chrono::DateTime;
use reqlog::Record;
use sonde_analysis::fixloop::{self, State};
use sonde_analysis::profile::{RequestPrices, Run, compare_runs};
use sonde_analysis::run::RunFile;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

const RUNS: [&str; 5] = [
    "etl-1-base.sonde",
    "etl-2-again.sonde",
    "etl-3-no-head.sonde",
    "etl-4-no-small.sonde",
    "etl-5-undone.sonde",
];

/// A run as `sonde show --since` reads it, counted against `before` when given.
fn run(name: &str, before: Option<&Run>) -> Run {
    let s = RunFile::open_lean(&fixture(name)).expect("the fixture opens");
    let mut r = Run::analysed(
        &s.header,
        &s.records,
        &Default::default(),
        &RequestPrices::default(),
    );
    if let Some(b) = before {
        r.measure(&s.records, b);
    }
    r
}

fn kinds(r: &Run) -> Vec<String> {
    let mut ids: Vec<String> = r.observations.iter().map(|o| o.identity.clone()).collect();
    ids.sort();
    ids
}

fn state_of(c: &[fixloop::FindingChange], kind: &str) -> State {
    c.iter()
        .find(|f| f.identity.starts_with(kind))
        .unwrap_or_else(|| panic!("{kind} in {c:#?}"))
        .state
}

#[test]
fn a_findings_identity_is_the_same_in_two_runs_of_the_same_program() {
    let (a, b) = (run(RUNS[0], None), run(RUNS[1], None));
    // what the runs are about, never their counts or ids
    assert_eq!(
        kinds(&a),
        [
            "obs.headget|etl-bucket/run/in/",
            "obs.listed|etl-bucket/run/in/",
            "obs.serial|etl-bucket/run/in/part-{n}.json|read|etl.py <module>",
            "obs.serial|etl-bucket/run/in/part-{n}.json|write|etl.py <module>",
            "obs.serial|etl-bucket/run/out/small-{n}.bin|write|etl.py <module>",
            "obs.small|"
        ]
    );
    assert_eq!(kinds(&a), kinds(&b));
    let b = run(RUNS[1], Some(&a));
    let c = compare_runs(&a, &b);
    assert!(c.findings.iter().all(|f| f.state == State::Open), "{c:#?}");
    assert!(c.resolved.is_empty() && c.appeared.is_empty());
}

#[test]
fn a_fixed_finding_says_what_it_saved_against_what_was_predicted() {
    let a = run(RUNS[1], None);
    let b = run(RUNS[2], Some(&a));
    let c = compare_runs(&a, &b);
    let head = &c.findings[0];
    assert_eq!(head.state, State::Fixed, "{c:#?}");
    assert!(head.identity.starts_with("obs.headget"));
    assert_eq!(head.predicted.requests, 20);
    assert_eq!(head.saved_requests, Some(20));
    // what it saved is its own requests, beside the time its plan
    // predicted: the run's time is the run's, said once
    assert_eq!(
        head.saved_text.as_deref(),
        Some("20 fewer requests (97 ms attributed)")
    );
    assert!(!c.within_noise, "two runs compared by hand know no noise");
    assert_eq!(c.resolved.len(), 1);
    assert_eq!(state_of(&c.findings, "obs.small"), State::Open);

    let d = run(RUNS[3], Some(&b));
    let c = compare_runs(&b, &d);
    let small = c
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.small"))
        .unwrap();
    assert_eq!(small.state, State::Fixed);
    assert_eq!(
        (small.predicted.requests, small.saved_requests),
        (12, Some(12))
    );
    // not counted against the run before: nothing measured
    let unmeasured = compare_runs(&b, &run(RUNS[3], None));
    assert!(unmeasured.findings[0].saved_requests.is_none());
}

/// The program's kept findings over the five runs, each taken in as
/// `sonde run` does: open, fixed with its saving, new again when undone.
#[test]
fn a_programs_findings_are_kept_open_fixed_and_new_again_over_its_runs() {
    let dir = tempfile::tempdir().unwrap();
    for name in RUNS {
        std::fs::copy(fixture(name), dir.path().join(name)).unwrap();
    }
    let prices = |_: &str| RequestPrices::default();
    let since = |name: &str| {
        let path = dir.path().join(name);
        let s = RunFile::open_lean(&path).unwrap();
        let r = Run::analysed(
            &s.header,
            &s.records,
            &Default::default(),
            &RequestPrices::default(),
        );
        fixloop::since_last(dir.path(), &path, &s.header, &s.records, r, &prices, None)
            .expect("a run of a program")
    };
    let first = since(RUNS[0]);
    assert_eq!(first.program, "etl");
    assert!(first.previous.is_none() && first.change.is_none());
    // a first run's findings are new: seen in no run before
    assert!(first.findings.iter().all(|f| f.state == State::New));
    since(RUNS[1]);
    let third = since(RUNS[2]);
    assert!(third.previous.as_deref().unwrap().ends_with(RUNS[1]));
    assert_eq!(state_of(&third.findings, "obs.headget"), State::Fixed);
    // the time the fix was predicted to save, against the time the run moved by
    // (the fixtures' runs vary by more than it moved: noise, not told apart)
    let cal = third.change.as_ref().unwrap().calibration.as_ref().unwrap();
    assert_eq!((cal.findings, cal.predicted_ms), (1, 97.0));
    assert_eq!(cal.measured_ms, 173.4);
    assert!(cal.noise_ms.is_some());
    assert_eq!(cal.verdict, "noise");
    assert!(cal.text.contains("not told apart"), "{}", cal.text);
    // told apart, the time moved is weighed against the range
    let mut c = third.change.clone().unwrap();
    c.within_noise = false;
    // no band known: judged against what one run can tell (10% and 50 ms),
    // and said to be provisional; never "unknown" (36.0)
    c.noise_ms = None;
    let provisional = sonde_analysis::depth::calibrate(&c, &c.findings).unwrap();
    assert_eq!(provisional.verdict, "within");
    assert!(provisional.provisional);
    assert!(
        provisional
            .text
            .ends_with("(one run before: judged against 10% and 50 ms, provisional)"),
        "{}",
        provisional.text
    );
    c.noise_ms = Some(1.0);
    let verdict = |c: &sonde_analysis::profile::RunChange| {
        sonde_analysis::depth::calibrate(c, &c.findings)
            .unwrap()
            .verdict
    };
    assert_eq!(verdict(&c), "over");
    c.wall_ms.1 = c.wall_ms.0 - cal.predicted.high;
    assert_eq!(verdict(&c), "within");
    c.wall_ms.1 = c.wall_ms.0 + 50.0;
    assert_eq!(verdict(&c), "under");
    assert!(
        sonde_analysis::depth::calibrate(&c, &c.findings)
            .unwrap()
            .text
            .contains("measured 50 ms more"),
    );
    c.command_changed = Some("--limit 200 → 20".into());
    assert!(sonde_analysis::depth::calibrate(&c, &c.findings).is_none());
    let kept = fixloop::read(dir.path());
    let head = &kept["etl"].findings["obs.headget|etl-bucket/run/in/"];
    assert_eq!(head.state, State::Fixed);
    assert_eq!(head.since, RUNS[2]);
    assert_eq!(head.saved_requests, Some(20));
    since(RUNS[3]);
    let undone = since(RUNS[4]);
    // none of it in the run before, at any threshold: its count rose from 0
    assert_eq!(state_of(&undone.findings, "obs.headget"), State::New);
    assert_eq!(state_of(&undone.findings, "obs.small"), State::New);
    let kept = fixloop::read(dir.path());
    assert_eq!(
        kept["etl"].findings["obs.headget|etl-bucket/run/in/"].state,
        State::Open
    );
    assert_eq!(
        kept["etl"].findings["obs.listed|etl-bucket/run/in/"].state,
        State::Open
    );

    // an older run shown again changes nothing kept
    let before = sonde_analysis::index::of(dir.path())
        .folder
        .findings
        .clone();
    let again = since(RUNS[2]);
    assert_eq!(state_of(&again.findings, "obs.headget"), State::Fixed);
    assert_eq!(
        sonde_analysis::index::of(dir.path())
            .folder
            .findings
            .clone(),
        before
    );
}

fn get(id: u64, key: &str) -> Record {
    Record {
        id,
        time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10).unwrap(),
        method: "GET".into(),
        kind: "GetObject".into(),
        bucket: Some("b".into()),
        key: Some(key.into()),
        status: Some(200),
        latency_ms: 5.0,
        ..Default::default()
    }
}

/// The walkthrough's false ✓: a finding under its threshold is less, not
/// fixed, and says what it saved so far.
#[test]
fn a_finding_under_its_threshold_is_less_and_one_gone_is_fixed() {
    let before: Vec<Record> = (1..=12).map(|i| get(i, "hot")).collect();
    // read three times: under the ten a finding needs, still read again
    let after: Vec<Record> = (1..=3).map(|i| get(i, "hot")).collect();
    let once: Vec<Record> = vec![get(1, "hot")];
    let of = |rs: &[Record]| {
        let eps = sonde_analysis::episode::episodes(rs);
        Run::of(
            rs,
            sonde_analysis::profile::profile(rs, &RequestPrices::default()),
            sonde_analysis::episode::observations(rs, &eps),
        )
    };
    let a = of(&before);
    let mut b = of(&after);
    b.measure(&after, &a);
    let c = compare_runs(&a, &b);
    assert_eq!(c.findings.len(), 1);
    let hot = &c.findings[0];
    assert_eq!(hot.state, State::Less);
    // under its threshold now, no finding: said as the finding read, with
    // its counts (what is left is no finding to act on)
    assert_eq!(hot.text, "b/hot was read 12 times (100% of all requests)");
    assert!(hot.was.is_none());
    assert_eq!(hot.counts, Some([12, 3]));
    assert_eq!(hot.saved_requests, Some(9));
    // its own requests, never the run's time
    assert_eq!(hot.saved_text.as_deref(), Some("9 fewer requests"));
    // less is not resolved
    assert!(c.resolved.is_empty());

    let mut b = of(&once);
    b.measure(&once, &a);
    let c = compare_runs(&a, &b);
    assert_eq!(c.findings[0].state, State::Fixed);
    assert_eq!(c.findings[0].saved_requests, Some(11));
    assert_eq!(c.resolved.len(), 1);
}

fn list(id: u64, prefix: &str) -> Record {
    Record {
        kind: "ListObjectsV2".into(),
        key: None,
        lists: reqlog::Lists {
            query: vec![("prefix".into(), prefix.to_string().into())],
            ..Default::default()
        }
        .into(),
        ..get(id, "")
    }
}

/// A run of a program whose keys change every run (`seed`): a job folder
/// named by the time it started, a table's metadata version, a Hadoop
/// attempt folder, a run id and a date. Its findings are the same each run.
fn changing_run(seed: u64) -> Vec<Record> {
    let ms = 1_794_558_464_595 + seed * 1_000;
    let uuid = format!(
        "{:08x}-{:04x}-4abc-8def-{:012x}",
        seed * 7_919,
        seed,
        seed * 104_729
    );
    let mut out: Vec<Record> = Vec::new();
    let read = |out: &mut Vec<Record>, n: usize, key: String| {
        for _ in 0..n {
            out.push(get(out.len() as u64 + 1, &key));
        }
    };
    read(&mut out, 16, format!("jobs/{ms}/state.json"));
    read(
        &mut out,
        14,
        format!("tbl/metadata/v{}.metadata.json", seed + 3),
    );
    read(
        &mut out,
        12,
        format!(
            "out/_temporary/{seed}/attempt_2026111310{seed:02}_0001_m_000001_{seed}/part-00000"
        ),
    );
    for _ in 0..6 {
        let prefix = format!("runs/{uuid}/at=2026-11-{:02}T10:{seed:02}:00Z/", 10 + seed);
        out.push(list(out.len() as u64 + 1, &prefix));
    }
    out
}

fn run_of(rs: &[Record]) -> Run {
    let eps = sonde_analysis::episode::episodes(rs);
    Run::of(
        rs,
        sonde_analysis::profile::profile(rs, &RequestPrices::default()),
        sonde_analysis::episode::observations(rs, &eps),
    )
}

/// 18.0's false ✓: keys that carry a run's own time or id made each run's
/// findings new, and the run before's fixed, though nothing changed.
#[test]
fn two_runs_of_an_unchanged_program_whose_keys_change_every_run_read_no_change() {
    let (ra, rb) = (changing_run(1), changing_run(2));
    let a = run_of(&ra);
    let mut b = run_of(&rb);
    b.measure(&rb, &a);
    let ids = kinds(&a);
    for id in [
        "obs.hot|b/jobs/{n}/state.json",
        "obs.hot|b/tbl/metadata/v{n}.metadata.json",
        "obs.hot|b/out/_temporary/{n}/attempt_{n}_{n}_m_{n}_{n}/part-{n}",
        "obs.listed|b/runs/{uuid}/at={v}/",
    ] {
        assert!(ids.contains(&id.to_string()), "{id} in {ids:?}");
    }
    assert_eq!(ids, kinds(&b));
    let c = compare_runs(&a, &b);
    assert!(
        c.findings.iter().all(|f| f.state == State::Open),
        "{:#?}",
        c.findings
    );
    assert!(c.resolved.is_empty() && c.appeared.is_empty());
}

/// A run of `records` written to `path`, as `sonde run` leaves one.
fn write_run(path: &Path, header: &sonde_analysis::run::RunHeader, records: &[Record]) {
    use reqlog::Sink;
    let w = sonde_analysis::run::RunWriter::create(path, header).unwrap();
    for r in records {
        w.write(r);
    }
    w.flush().unwrap();
}

/// A run of the program `job` recorded `minute` minutes in, kept in `dir`;
/// what `sonde run` says of it against the run before.
fn ran(dir: &Path, minute: i64, records: &[Record], exit: Option<i32>) -> fixloop::SinceLast {
    let (path, header) = job(dir, minute);
    write_run(&path, &header, records);
    if let Some(x) = exit {
        sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(x));
    }
    shown(dir, minute, records)
}

/// The run of `job` recorded `minute` minutes in: its path and header.
fn job(dir: &Path, minute: i64) -> (PathBuf, sonde_analysis::run::RunHeader) {
    let mut header =
        sonde_analysis::run::RunHeader::new("e", "http://e", "", Some("python job.py".into()));
    header.name = Some("job".into());
    header.created = DateTime::from_timestamp_millis(1_700_000_000_000 + minute * 60_000).unwrap();
    (dir.join(format!("run-{minute:02}.sonde")), header)
}

/// What `sonde show` says of a run of `job` kept already.
fn shown(dir: &Path, minute: i64, records: &[Record]) -> fixloop::SinceLast {
    let (path, header) = job(dir, minute);
    fixloop::since_last(
        dir,
        &path,
        &header,
        records,
        run_of(records),
        &|_: &str| RequestPrices::default(),
        None,
    )
    .expect("a run of a program")
}

/// Kept over runs: the program's findings do not grow with keys that change.
#[test]
fn a_programs_kept_findings_do_not_grow_with_keys_that_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut kept = Vec::new();
    for seed in 1..=3u64 {
        let since = ran(dir.path(), seed as i64, &changing_run(seed), Some(0));
        let state = if seed == 1 { State::New } else { State::Open };
        assert!(
            since.findings.iter().all(|f| f.state == state),
            "run {seed}: {:#?}",
            since.findings
        );
        kept.push(fixloop::read(dir.path())["job"].findings.len());
    }
    assert_eq!(kept[0], kept[2], "{kept:?}");
}

fn hot(reads: u64) -> Vec<Record> {
    (1..=reads).map(|i| get(i, "hot")).collect()
}

/// 18.0 said a crash fixed what it did not get to, and the next run back.
#[test]
fn a_run_that_failed_is_not_compared_and_changes_nothing_kept() {
    let dir = tempfile::tempdir().unwrap();
    let first = ran(dir.path(), 1, &hot(12), Some(0));
    assert!(first.failed.is_none());
    let kept = sonde_analysis::index::of(dir.path())
        .folder
        .findings
        .clone();
    // it crashed after one request
    let crashed = ran(dir.path(), 2, &hot(1), Some(3));
    assert_eq!(crashed.failed, Some(3));
    assert!(crashed.change.is_none() && crashed.findings.is_empty());
    assert_eq!(
        sonde_analysis::index::of(dir.path())
            .folder
            .findings
            .clone(),
        kept
    );
    // the next is compared with the last that did not fail
    let next = ran(dir.path(), 3, &hot(12), Some(0));
    assert!(next.previous.as_deref().unwrap().ends_with("run-01.sonde"));
    assert_eq!(state_of(&next.findings, "obs.hot"), State::Open);
}

/// eval41 A1: a program that catches its errors, its store gone between two
/// runs, read "better" (exit 0): faster, and 3 failures from none are
/// "chance". A run whose every request failed did nothing: it is not
/// compared, nothing kept changes (its noise neither), and the next run is
/// compared with the run before it.
#[test]
fn a_run_whose_every_request_failed_is_not_compared_nor_compared_with() {
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot(12), Some(0));
    let kept = sonde_analysis::index::of(dir.path())
        .folder
        .findings
        .clone();
    let away: Vec<Record> = (1..=3)
        .map(|i| {
            let mut r = get(i, "hot");
            r.status = None;
            r.rare_mut().transport_error = Some("connection refused".into());
            r
        })
        .collect();
    let gone = ran(dir.path(), 2, &away, Some(0));
    assert!(gone.all_failed && gone.change.is_none(), "{gone:#?}");
    assert_eq!(fixloop::verdict(Some(&gone)), fixloop::Verdict::Unclear);
    assert!(
        fixloop::unclear_why(&gone).is_some_and(|w| w.starts_with("every request failed")),
        "{:?}",
        fixloop::unclear_why(&gone)
    );
    assert_eq!(
        sonde_analysis::index::of(dir.path())
            .folder
            .findings
            .clone(),
        kept
    );
    // the next is compared with the last that did something
    let next = ran(dir.path(), 3, &hot(12), Some(0));
    assert!(next.previous.as_deref().unwrap().ends_with("run-01.sonde"));
    // asked for by name: compared with none, said why
    let (path, header) = job(dir.path(), 4);
    write_run(&path, &header, &hot(12));
    let named = dir.path().join("run-02.sonde");
    let s = fixloop::since_last(
        dir.path(),
        &path,
        &header,
        &hot(12),
        run_of(&hot(12)),
        &|_: &str| RequestPrices::default(),
        Some(&named),
    )
    .unwrap();
    assert!(s.change.is_none());
    assert!(
        fixloop::unclear_why(&s).is_some_and(|w| w.contains("had every request fail")),
        "{:?}",
        fixloop::unclear_why(&s)
    );
}

/// `show` of an older run says what it was against the run before it, not
/// what later runs made of its findings; a fixed one that returns is new.
#[test]
fn new_is_judged_by_the_runs_compared_not_by_later_ones() {
    let dir = tempfile::tempdir().unwrap();
    let good = || hot(1);
    ran(dir.path(), 1, &good(), Some(0));
    let bad = ran(dir.path(), 2, &hot(12), Some(0));
    assert_eq!(state_of(&bad.findings, "obs.hot"), State::New);
    let fixed = ran(dir.path(), 3, &good(), Some(0));
    assert_eq!(state_of(&fixed.findings, "obs.hot"), State::Fixed);
    // the bad run shown again: new then, whatever came after
    let again = shown(dir.path(), 2, &hot(12));
    assert_eq!(state_of(&again.findings, "obs.hot"), State::New);
    let ch = again.change.unwrap();
    assert_eq!(ch.appeared.len(), 1);
    // and new again once it was fixed before: its count rose from 0
    let back = ran(dir.path(), 4, &hot(12), Some(0));
    assert_eq!(state_of(&back.findings, "obs.hot"), State::New);
}

/// 20.0 credited `--limit 30` then `--limit 5` as a fix that saved 25
/// requests: a named program whose command changed says so, and less, more
/// and fixed count no saving.
#[test]
fn a_changed_command_is_said_and_saves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let at = |minute: i64, limit: u64, records: &[Record]| {
        let (path, mut header) = job(dir.path(), minute);
        header.command = Some(format!("python job.py --limit {limit}"));
        write_run(&path, &header, records);
        sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
        fixloop::since_last(
            dir.path(),
            &path,
            &header,
            records,
            run_of(records),
            &|_: &str| RequestPrices::default(),
            None,
        )
        .unwrap()
    };
    at(1, 200, &hot(200));
    let less = at(2, 20, &hot(20));
    let c = less.change.as_ref().unwrap();
    assert_eq!(c.command_changed.as_deref(), Some("--limit 200 → 20"));
    let f = less
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.hot"))
        .unwrap();
    assert_eq!(f.state, State::Less);
    assert!(f.saved_requests.is_none() && f.saved.is_none(), "{f:#?}");
    let fixed = at(3, 1, &hot(1));
    let f = fixed
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.hot"))
        .unwrap();
    // (gone, but the runs did other work: not said to be fixed, 44.0)
    assert_eq!(f.state, State::Gone);
    assert!(f.saved_requests.is_none() && f.saved.is_none(), "{f:#?}");
    // the same command again: a fix is counted as before
    let again = at(4, 1, &hot(1));
    assert!(again.change.unwrap().command_changed.is_none());
}

/// 22.0's review: a "fix" that processed all 400 files, not 30, read
/// `✓ fixed` with savings counted. A workload grown by half or more with
/// the same command is said, and fixed counts no saving.
#[test]
fn a_workload_that_grew_is_said_and_saves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot(30), Some(0));
    // the hot key read once, but 400 other keys read too
    let mut grown = hot(1);
    grown.extend((2..=400).map(|i| get(i, &format!("in/part-{i}"))));
    let after = ran(dir.path(), 2, &grown, Some(0));
    let c = after.change.as_ref().unwrap();
    assert_eq!(
        c.workload_changed.as_deref(),
        Some("objects 1 → 400, 400.0×")
    );
    assert_eq!(c.uncounted(false).as_deref(), Some("the workload grew"));
    let f = after
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.hot"))
        .unwrap();
    // (gone, but the runs did other work: not said to be fixed, 44.0)
    assert_eq!(f.state, State::Gone);
    assert!(f.saved_requests.is_none() && f.saved.is_none(), "{f:#?}");
    // a real fix, fewer requests: counted
    ran(dir.path(), 3, &hot(30), Some(0));
    let fixed = ran(dir.path(), 4, &hot(1), Some(0));
    let c = fixed.change.as_ref().unwrap();
    assert!(c.workload_changed.is_none());
    // and a small run's few more requests are no grown workload
    let changed = sonde_analysis::profile::workload_changed;
    assert_eq!(changed((3, 6), 0), None);
    assert_eq!(changed((120, 170), 0), None);
    // nor a few fewer
    assert_eq!(changed((12, 5), 0), None);
    assert_eq!(changed((120, 90), 0), None);
}

/// 27.0's review: HEAD+GET of 400 files, then of 30, with the same command,
/// read `↓ less … saved 370`. A workload shrunk by a third or more below
/// what fixing the run before's findings would leave is said, and counts
/// no saving; a fix that leaves just that is counted.
#[test]
fn a_workload_that_shrank_is_said_and_saves_nothing() {
    let head_get = |files: u64, head: bool| -> Vec<Record> {
        let mut rs = Vec::new();
        for i in 0..files {
            let key = format!("in/part-{i:03}.json");
            if head {
                let mut h = get(i * 2 + 1, &key);
                h.method = "HEAD".into();
                h.kind = "HeadObject".into();
                rs.push(h);
            }
            rs.push(get(i * 2 + 2, &key));
        }
        rs
    };
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &head_get(400, true), Some(0));
    let after = ran(dir.path(), 2, &head_get(30, true), Some(0));
    let c = after.change.as_ref().unwrap();
    assert_eq!(
        c.workload_changed.as_deref(),
        Some("objects 400 → 30, 0.1×")
    );
    assert_eq!(c.uncounted(false).as_deref(), Some("the workload shrank"));
    let f = after
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.headget"))
        .unwrap();
    assert!(f.saved_requests.is_none() && f.saved.is_none(), "{f:#?}");
    // the HEADs dropped, the 400 files read: a fix, counted
    ran(dir.path(), 3, &head_get(400, true), Some(0));
    let fixed = ran(dir.path(), 4, &head_get(400, false), Some(0));
    let c = fixed.change.as_ref().unwrap();
    assert!(c.workload_changed.is_none(), "{c:#?}");
    let f = fixed
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.headget"))
        .unwrap();
    assert_eq!(f.saved_requests, Some(400));
}

/// 27.0's review: a key that holds the run's own id (`jobs/{id}/state.json`)
/// is one finding in both runs, but its reads were counted by the key as it
/// was, none in the later run: `saved 39` where 4 were.
#[test]
fn what_a_fix_saved_counts_keys_that_hold_a_runs_id_as_the_same() {
    let reads = |id: &str, n: u64| -> Vec<Record> {
        (1..=n)
            .map(|i| get(i, &format!("jobs/{id}/state.json")))
            .collect()
    };
    let (ra, rb) = (reads("1794558464595", 40), reads("1794558469999", 20));
    let a = run_of(&ra);
    let mut b = run_of(&rb);
    b.measure(&rb, &a);
    let c = compare_runs(&a, &b);
    let hot = &c.findings[0];
    assert_eq!(hot.state, State::Less, "{c:#?}");
    assert_eq!(hot.saved_requests, Some(20));
}

/// Less is kept: over its threshold again it is more, by its counts.
#[test]
fn less_is_kept_and_over_its_threshold_again_is_more() {
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot(12), Some(0));
    let less = ran(dir.path(), 2, &hot(3), Some(0));
    assert_eq!(state_of(&less.findings, "obs.hot"), State::Less);
    let kept = |dir: &Path| fixloop::read(dir)["job"].findings["obs.hot|b/hot"].state;
    assert_eq!(kept(dir.path()), State::Less);
    let over = ran(dir.path(), 3, &hot(12), Some(0));
    assert_eq!(state_of(&over.findings, "obs.hot"), State::More);
    assert_eq!(kept(dir.path()), State::Open);
}

/// `n` requests one after another, each `ms` long.
fn chain(n: u64, ms: i64) -> Vec<Record> {
    (1..=n)
        .map(|i| Record {
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * (ms + 1)).unwrap(),
            latency_ms: ms as f64,
            ..get(i, &format!("k{i}"))
        })
        .collect()
}

/// A finding of time alone is judged by its requests: timing that drops it
/// under its threshold leaves it open, and what it saved is the run's time.
#[test]
fn a_finding_of_time_is_judged_by_its_requests_not_its_timing() {
    let serial = |c: &[fixloop::FindingChange]| {
        c.iter()
            .find(|f| f.identity.starts_with("obs.serial|"))
            .cloned()
            .unwrap_or_else(|| panic!("obs.serial in {c:#?}"))
    };
    let a = run_of(&chain(20, 10));
    assert!(
        a.observations
            .iter()
            .any(|o| o.identity.starts_with("obs.serial|"))
    );
    // the same 20 requests, faster: under its threshold, still there
    let quick = chain(20, 5);
    let mut b = run_of(&quick);
    assert!(b.observations.is_empty());
    b.measure(&quick, &a);
    let c = compare_runs(&a, &b);
    assert_eq!(serial(&c.findings).state, State::Open);
    assert!(c.resolved.is_empty() && c.appeared.is_empty());
    // half of them: less, saving no request; said by the time it was
    // predicted to save, never the run's whole drop
    let fewer = chain(10, 5);
    let mut b = run_of(&fewer);
    b.measure(&fewer, &a);
    let c = compare_runs(&a, &b);
    let s = serial(&c.findings);
    assert_eq!(s.state, State::Less);
    assert_eq!(s.saved_requests, Some(0));
    let predicted = sonde_fmt::duration(s.predicted.ms);
    assert_eq!(
        s.saved_text.as_deref(),
        Some(format!("{predicted} attributed").as_str())
    );
}

/// A run reading keys laid out as tables and jobs lay them out, each named
/// anew every run (`seed`): Hive partitions, a date-hour value, Delta's log,
/// Iceberg's metadata and snapshots, Spark's part files, a short job id, a
/// counter and a time folder. Two prefixes that differ by a number alone
/// (`t00/`, `t01/`) are listed again and again: two findings. A run reads
/// three of the keys (`part`): three keys read hot are what a run shows.
fn layouts_run(seed: u64, part: usize) -> Vec<Record> {
    let uuid = |n: u64| {
        format!(
            "{:08x}-{:04x}-4abc-8def-{:012x}",
            n * 7_919 + seed,
            seed,
            n * 104_729 + seed
        )
    };
    let keys = [
        format!(
            "in/year=2026/month=11/day=13/hour={:02}/conf.json",
            10 + seed
        ),
        format!("ev/dt=2026-11-13-{:02}/manifest.json", 20 + seed),
        format!("t/_delta_log/{:020}.json", seed + 1),
        format!("t/metadata/{:05}-{}.metadata.json", seed + 2, uuid(1)),
        format!(
            "t/metadata/snap-{}-1-{}.avro",
            6_894_157_311_395_042_398 + seed,
            uuid(2)
        ),
        format!("o/part-00000-{}-c000.snappy.parquet", uuid(3)),
        format!("jobs/job-{:08x}/state.json", 0x3fa2_b1c9 + seed),
        format!("runs/run-{}/out.json", 40 + seed),
        format!("logs/22-{:02}-01/x.log", 40 + seed),
    ];
    let mut out: Vec<Record> = Vec::new();
    for (i, key) in keys.iter().enumerate().skip(part * 3).take(3) {
        for _ in 0..(12 + i) {
            out.push(get(out.len() as u64 + 1, key));
        }
    }
    for prefix in ["t00/", "t01/"] {
        for _ in 0..6 {
            out.push(list(out.len() as u64 + 1, prefix));
        }
    }
    out
}

/// 19.0's false ✓ and !: an unchanged job whose keys carry an hour, a
/// partition, a version or an id read "no change"; and what differs by a
/// number alone in one run stays two findings.
#[test]
fn an_unchanged_job_over_real_layouts_reads_no_change() {
    let expected = [
        "obs.hot|b/in/year={v}/month={v}/day={v}/hour={v}/conf.json",
        "obs.hot|b/ev/dt={v}/manifest.json",
        "obs.relog|b/t",
        "obs.hot|b/t/metadata/{n}-{uuid}.metadata.json",
        "obs.hot|b/t/metadata/snap-{n}-{n}-{uuid}.avro",
        "obs.hot|b/o/part-{n}-{uuid}-c{n}.snappy.parquet",
        "obs.hot|b/jobs/job-{id}/state.json",
        "obs.hot|b/runs/run-{n}/out.json",
        "obs.hot|b/logs/{n}-{n}-{n}/x.log",
    ];
    for part in 0..3 {
        let (ra, rb) = (layouts_run(1, part), layouts_run(2, part));
        let a = run_of(&ra);
        let mut b = run_of(&rb);
        b.measure(&rb, &a);
        let ids = kinds(&a);
        // two prefixes alike once their numbers are out: their own keys
        for id in expected[part * 3..part * 3 + 3]
            .iter()
            .chain(&["obs.listed|b/t00/", "obs.listed|b/t01/"])
        {
            assert!(ids.contains(&id.to_string()), "{id} in {ids:?}");
        }
        assert_eq!(ids, kinds(&b));
        let c = compare_runs(&a, &b);
        assert!(
            c.findings.iter().all(|f| f.state == State::Open),
            "{:#?}",
            c.findings
        );
        assert!(c.resolved.is_empty() && c.appeared.is_empty());
    }
}

/// 19.0 called a prefix listed 92 → 216 times "less": it had fallen out of
/// the findings shown, among more prefixes listed more. By its counts it is
/// more; and throttling that grew is among the findings.
#[test]
fn a_finding_that_grew_is_more_never_less() {
    let lists = |out: &mut Vec<Record>, prefix: &str, n: usize| {
        for _ in 0..n {
            out.push(list(out.len() as u64 + 1, prefix));
        }
    };
    let throttled = |out: &mut Vec<Record>, n: usize| {
        for _ in 0..n {
            let mut r = get(out.len() as u64 + 1, "busy");
            r.status = Some(503);
            r.rare_mut().error_body = Some("<Error><Code>SlowDown</Code></Error>".into());
            out.push(r);
        }
    };
    // the rest of each run alike (counts are judged against it too)
    let filler = |out: &mut Vec<Record>| {
        for i in 0..2_000 {
            out.push(get(out.len() as u64 + 1, &format!("f/{i}")));
        }
    };
    let mut ra: Vec<Record> = Vec::new();
    filler(&mut ra);
    lists(&mut ra, "logs/", 92);
    lists(&mut ra, "same/", 6);
    throttled(&mut ra, 64);
    let mut rb: Vec<Record> = Vec::new();
    filler(&mut rb);
    lists(&mut rb, "logs/", 216);
    lists(&mut rb, "same/", 6);
    for p in ["alpha/", "beta/", "gamma/"] {
        lists(&mut rb, p, 300);
    }
    throttled(&mut rb, 145);
    let a = run_of(&ra);
    let mut b = run_of(&rb);
    b.measure(&rb, &a);
    // the run after shows three prefixes: logs/ is not among them
    assert!(
        !b.observations
            .iter()
            .any(|o| o.identity == "obs.listed|b/logs/")
    );
    let c = compare_runs(&a, &b);
    let logs = c
        .findings
        .iter()
        .find(|f| f.identity == "obs.listed|b/logs/")
        .expect("logs/");
    assert_eq!(logs.state, State::More, "{logs:#?}");
    assert_eq!(logs.counts, Some([92, 216]));
    assert!(logs.saved.is_none());
    // as much, though under the prefixes shown now: open, not less
    let same = c
        .findings
        .iter()
        .find(|f| f.identity == "obs.listed|b/same/")
        .expect("same/");
    assert_eq!(same.state, State::Open, "{same:#?}");
    let slow = c
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.throttled"))
        .expect("throttling");
    assert_eq!((slow.state, slow.counts), (State::More, Some([64, 145])));
    // fewer of them is less
    let c = compare_runs(&b, &a);
    let slow = c
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.throttled"))
        .unwrap();
    assert_eq!(slow.state, State::Less);
}

/// 33.0: counts were compared to the unit at any size, so a key read
/// 10,000 times and then 10,003 (a retry, a page more) was "more". 35.0:
/// every count between runs by one rule ([`fixloop::count_moved`]): moved
/// past chance, as a count and against the run's other requests.
#[test]
fn a_count_moves_only_past_chance() {
    let state = |was: u64, now: u64| {
        let c = compare_runs(&run_of(&hot(was)), &run_of(&hot(now)));
        let f = c
            .findings
            .iter()
            .find(|f| f.identity == "obs.hot|b/hot")
            .expect("the hot key");
        assert_eq!(f.counts, Some([was as usize, now as usize]));
        f.state
    };
    assert_eq!(state(10_000, 10_003), State::Open);
    assert_eq!(state(10_003, 10_000), State::Open);
    assert_eq!(state(10_000, 10_100), State::Open);
    assert_eq!(state(10_000, 10_400), State::More);
    assert_eq!(state(10_000, 9_600), State::Less);
    // a small count: one more or fewer is chance, many more is not
    assert_eq!(state(12, 13), State::Open);
    assert_eq!(state(13, 12), State::Open);
    assert_eq!(state(12, 30), State::More);
    assert_eq!(state(30, 12), State::Less);
    // the one rule, as `[check.findings]` judges by it too
    use std::cmp::Ordering::{Equal, Greater, Less};
    assert_eq!(fixloop::count_moved(3, 4, None), Equal);
    assert_eq!(fixloop::count_moved(0, 5, None), Greater);
    assert_eq!(fixloop::count_moved(0, 4, None), Equal);
    assert_eq!(fixloop::count_moved(5, 0, None), Less);
    // relative to the run: twice the run, twice the failures, as many
    assert_eq!(fixloop::count_moved(20, 40, Some((1_000, 2_000))), Equal);
    // a fix that cut the run's other requests leaves a count as it was
    assert_eq!(fixloop::count_moved(600, 600, Some((1_200, 700))), Equal);
    assert_eq!(fixloop::count_moved(600, 610, Some((1_200, 700))), Equal);
    // failures a few off among thousands: nothing to say
    let failing = |n: u64| -> Vec<Record> {
        (1..=n)
            .map(|i| Record {
                status: Some(500),
                rare: reqlog::Rare {
                    error_body: Some("<Error><Code>InternalError</Code></Error>".into()),
                    ..Default::default()
                }
                .into(),
                ..get(i, &format!("x/{i}"))
            })
            .collect()
    };
    let errors = |was: u64, now: u64| {
        compare_runs(&run_of(&failing(was)), &run_of(&failing(now)))
            .findings
            .iter()
            .find(|f| f.identity.starts_with("obs.errors"))
            .map(|f| f.state)
    };
    assert_eq!(errors(2_000, 2_003), None);
    assert_eq!(errors(3, 4), None);
    assert_eq!(errors(3, 12), Some(State::More));
}

/// Every kind of failure is compared: one that moved is a finding of the
/// change, new, more, less or fixed.
#[test]
fn each_kind_of_failure_is_compared() {
    let failing = |status: u16, code: &str, n: usize, from: u64| -> Vec<Record> {
        (0..n as u64)
            .map(|i| Record {
                status: Some(status),
                rare: reqlog::Rare {
                    error_body: Some(format!("<Error><Code>{code}</Code></Error>")),
                    ..Default::default()
                }
                .into(),
                ..get(from + i, &format!("x/{}", from + i))
            })
            .collect()
    };
    // (each its own request, none retried: each given up on)
    let mut ra = failing(500, "InternalError", 3, 1);
    ra.extend(failing(403, "AccessDenied", 6, 100));
    let mut rb = failing(500, "InternalError", 15, 1);
    rb.extend(failing(400, "InvalidArgument", 8, 100));
    let c = compare_runs(&run_of(&ra), &run_of(&rb));
    let of = |id: &str| {
        c.findings
            .iter()
            .find(|f| f.identity == id)
            .unwrap_or_else(|| panic!("{id} in {:#?}", c.findings))
    };
    let internal = of("obs.errors|500 InternalError");
    assert_eq!(internal.state, State::More);
    assert_eq!(internal.text, "15 requests failed with 500 InternalError");
    assert_eq!(internal.counts, Some([3, 15]));
    assert_eq!(of("obs.errors|403 AccessDenied").state, State::Fixed);
    assert_eq!(of("obs.errors|400 InvalidArgument").state, State::New);
    // the same failures: nothing to say
    let same = compare_runs(&run_of(&ra), &run_of(&ra));
    assert!(
        !same
            .findings
            .iter()
            .any(|f| f.identity.starts_with("obs.errors"))
    );
}

/// 19.0 kept 3 of 6 runs' findings when six ran at once: a run that ends
/// after a later one is taken in, and changes nothing the later one said.
#[test]
fn runs_that_end_out_of_order_keep_all_their_findings() {
    let dir = tempfile::tempdir().unwrap();
    let words = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"];
    let runs: Vec<(i64, Vec<Record>)> = words
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let (path, header) = job(dir.path(), i as i64 + 1);
            let rs: Vec<Record> = (1..=12).map(|n| get(n, w)).collect();
            write_run(&path, &header, &rs);
            sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
            (i as i64 + 1, rs)
        })
        .collect();
    // they end at once, the newest first
    std::thread::scope(|s| {
        for (minute, rs) in runs.iter().rev() {
            let d = dir.path();
            s.spawn(move || shown(d, *minute, rs));
        }
    });
    let kept = fixloop::read(dir.path());
    for w in words {
        let id = format!("obs.hot|b/{w}");
        assert!(
            kept["job"].findings.contains_key(&id),
            "{id} in {:?}",
            kept["job"].findings.keys()
        );
    }
    assert_eq!(
        kept["job"].last.as_ref().map(|(_, run)| run.as_str()),
        Some("run-06.sonde")
    );
}

/// Findings kept under 19.0's rules are made again by these: kept, not
/// read as one fixed and another new; ones told apart by rank let go.
#[test]
fn findings_kept_under_older_rules_are_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let tracked = |text: &str| {
        serde_json::json!({
            "kind": "obs.hot", "text": text, "state": "fixed", "since": "run-01.sonde",
            "predicted": {"requests": 11, "ms": 0.0}, "fixedIn": ["2023-11-14T22:13:20+00:00"]
        })
    };
    let old = serde_json::json!({
        "job": {
            "last": ["2023-11-14T22:13:20+00:00", "run-01.sonde"],
            "findings": {
                "obs.hot|b/day={date}/part-00001": tracked("a"),
                "obs.hot|b/t/{n}/x": tracked("b"),
                "obs.hot|b/t/{n}/x#2": tracked("c"),
            }
        }
    });
    sonde_analysis::index::update(dir.path(), |_| {
        (
            vec![(
                "job".to_string(),
                sonde_analysis::index::Change::Findings(Some(old["job"].clone())),
            )],
            (),
        )
    })
    .unwrap();
    let kept = fixloop::read(dir.path());
    let job = &kept["job"];
    assert_eq!(job.rules, sonde_analysis::profile::IDENTITY_RULES);
    let ids: Vec<&String> = job.findings.keys().collect();
    assert_eq!(ids, ["obs.hot|b/day={v}/part-{n}"]);
    assert_eq!(
        job.findings["obs.hot|b/day={v}/part-{n}"].state,
        State::Fixed
    );
    // 28.0's `back` reads as open
    let back: fixloop::Tracked = serde_json::from_value(serde_json::json!({
        "kind": "obs.hot", "text": "a", "state": "back", "since": "run-01.sonde",
        "predicted": {"requests": 11, "ms": 0.0}
    }))
    .unwrap();
    assert_eq!(back.state, State::Open);
}

/// 24.0 said nothing of a finding that went under its threshold and then
/// was gone, kept it less, and called its return new.
#[test]
fn a_finding_under_its_threshold_and_then_gone_is_fixed_and_its_return_new() {
    let dir = tempfile::tempdir().unwrap();
    let first = ran(dir.path(), 1, &hot(30), Some(0));
    assert_eq!(state_of(&first.findings, "obs.hot"), State::New);
    let less = ran(dir.path(), 2, &hot(9), Some(0));
    assert_eq!(state_of(&less.findings, "obs.hot"), State::Less);
    let gone = ran(dir.path(), 3, &hot(1), Some(0));
    let f = gone
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.hot"))
        .unwrap_or_else(|| panic!("{:#?}", gone.findings));
    assert_eq!((f.state, f.counts), (State::Fixed, Some([9, 0])));
    assert_eq!(gone.change.as_ref().unwrap().resolved.len(), 1);
    let kept = &fixloop::read(dir.path())["job"];
    assert_eq!(kept.findings["obs.hot|b/hot"].state, State::Fixed);
    let back = ran(dir.path(), 4, &hot(30), Some(0));
    assert_eq!(state_of(&back.findings, "obs.hot"), State::New);
}

/// 24.0 called a run nothing reached a fix of every finding, and compared
/// the next run with it.
#[test]
fn a_run_nothing_reached_fixes_nothing_and_is_never_the_run_before() {
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot(30), Some(0));
    let kept = sonde_analysis::index::of(dir.path())
        .folder
        .findings
        .clone();
    let empty = ran(dir.path(), 2, &[], Some(0));
    assert!(empty.empty, "{empty:#?}");
    assert!(empty.change.is_none() && empty.findings.is_empty());
    assert_eq!(
        sonde_analysis::index::of(dir.path())
            .folder
            .findings
            .clone(),
        kept
    );
    let (path, header) = job(dir.path(), 3);
    assert_eq!(
        fixloop::previous_run(dir.path(), "job", &header, &path)
            .unwrap()
            .file_name()
            .unwrap(),
        "run-01.sonde"
    );
    let next = ran(dir.path(), 3, &hot(30), Some(0));
    assert!(next.previous.as_deref().unwrap().ends_with("run-01.sonde"));
    assert_eq!(state_of(&next.findings, "obs.hot"), State::Open);
}

/// `n` reads of `b/hot`, `gap` ms apart: a run of `job` whose wall time is
/// `gap` × (n − 1) + 5 ms.
fn hot_every(n: u64, gap: i64) -> Vec<Record> {
    (1..=n)
        .map(|i| Record {
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * gap).unwrap(),
            ..get(i, "hot")
        })
        .collect()
}

/// 29.0's eval: the noise band was the spread of the last runs, an earlier
/// fix among them, so a real fix read "within noise". The band is read
/// from the runs before alike in their findings (no fix between them), as
/// the band two of them differ within (`fixloop::spread_ms`); the run's time
/// is said once, for the run, never as a finding's saving.
#[test]
fn a_runs_time_is_judged_against_the_noise_of_runs_with_no_fix_between() {
    let dir = tempfile::tempdir().unwrap();
    // one run alike before: no band
    ran(dir.path(), 1, &hot_every(12, 30), Some(0));
    let second = ran(dir.path(), 2, &hot_every(12, 31), Some(0));
    assert_eq!(second.change.as_ref().unwrap().noise_ms, None);
    // three runs alike (335, 346, 335 ms): 1.64 × their 11 ms is 18 ms, under
    // half what a check allows one run over another (a tenth of 335 ms and 50 ms)
    ran(dir.path(), 3, &hot_every(12, 30), Some(0));
    // fixed, 330 ms sooner: well past the band; the finding says its prediction
    let fixed = ran(dir.path(), 4, &hot_every(1, 10), Some(0));
    let c = fixed.change.as_ref().unwrap();
    assert!((c.noise_ms.unwrap() - 41.75).abs() < 0.06, "{c:#?}");
    assert!(!c.within_noise);
    let f = fixed
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.hot"))
        .unwrap();
    assert_eq!(f.state, State::Fixed);
    assert_eq!(f.saved_requests, Some(11));
    assert_eq!(
        f.saved_text.as_deref(),
        Some("11 fewer requests (55 ms attributed)")
    );
    // the fix is no noise: the next run's band is not read across it
    let after = ran(dir.path(), 5, &hot_every(1, 10), Some(0));
    assert_eq!(after.change.as_ref().unwrap().noise_ms, None);
    let again = ran(dir.path(), 6, &hot_every(1, 10), Some(0));
    let c = again.change.as_ref().unwrap();
    // two runs to the millisecond the same say little of a third: the
    // check's room for 5 ms, never 0
    assert_eq!(c.noise_ms, Some(50.5));
    assert!(c.within_noise);
    // a run that moved by less than its runs vary is within noise
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot_every(12, 30), Some(0));
    ran(dir.path(), 2, &hot_every(12, 40), Some(0));
    let near = ran(dir.path(), 3, &hot_every(12, 35), Some(0));
    let c = near.change.as_ref().unwrap();
    // (335 ms, 445 ms: 2.46 × 110 ms)
    assert_eq!(c.noise_ms, Some(270.3));
    assert!(c.within_noise, "{c:#?}");
}

/// 37.0.1: a program's runs kept by 36.x had their time from the program's
/// start; 37.0 keeps it from the first request. The band of a run of a
/// known folder is read only of runs kept with theirs (37.0 on): the older
/// ones, a cold start apart, made it as wide as that.
#[test]
fn the_noise_band_is_not_read_across_times_kept_otherwise() {
    use sonde_analysis::fixloop::{Program, Recent, noise_ms};
    let at = |n: u32, wall_ms: f64, cwd: Option<&str>| Recent {
        run: format!("r{n}.sonde"),
        created: format!("2026-12-0{n}T00:00:00+00:00"),
        wall_ms,
        findings: "same".into(),
        cwd: cwd.map(str::to_string),
        pool: None,
    };
    let p = Program {
        recent: vec![
            at(1, 2400.0, None),
            at(2, 1700.0, None),
            at(3, 1000.0, Some("/w")),
            at(4, 1010.0, Some("/w")),
        ],
        ..Program::default()
    };
    let band = noise_ms(&p, "2026-12-09T00:00:00+00:00", "r9.sonde", Some("/w")).unwrap();
    // two runs alike: the check's room of their 1005 ms (a tenth), not 1.4 s
    assert!(band < 200.0, "{band}");
    // a run of no known folder reads them all, as before
    assert!(noise_ms(&p, "2026-12-09T00:00:00+00:00", "r9.sonde", None).unwrap() > 1000.0);
}

/// Runs written with `-o` under one name in folders of their own
/// (`out/1/r.sonde`, `out/2/r.sonde`) are each one of the program's runs:
/// 34.5.1 kept them by file name, each the last one's, and no band was
/// ever known.
#[test]
fn runs_of_one_name_written_elsewhere_have_a_noise_band() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut last = None;
    for (minute, every) in [(1, 30), (2, 31), (3, 30)] {
        let (_, header) = job(dir.path(), minute);
        let folder = out.path().join(minute.to_string());
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("r.sonde");
        let records = hot_every(12, every);
        write_run(&path, &header, &records);
        sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
        sonde_analysis::index::note_elsewhere(dir.path(), &path);
        last = fixloop::since_last(
            dir.path(),
            &path,
            &header,
            &records,
            run_of(&records),
            &|_: &str| RequestPrices::default(),
            None,
        );
    }
    let c = last.unwrap().change.unwrap();
    assert!(c.noise_ms.is_some(), "{c:#?}");
}

/// 33.0: the band was the largest move from one run to the next, so a time
/// drifting up 11 ms a run (a cache filling, a table growing) had a band of
/// 11 ms though its runs were 44 ms apart, and the next 11 ms were told
/// from noise. The band is read from how far apart the runs fall.
#[test]
fn a_time_that_drifts_run_after_run_is_not_a_quiet_program() {
    let dir = tempfile::tempdir().unwrap();
    // 335, 346, 357, 368, 379 ms
    for (i, gap) in (30..35).enumerate() {
        ran(dir.path(), i as i64 + 1, &hot_every(12, gap), Some(0));
    }
    // 390 ms: one step more of the same drift
    let next = ran(dir.path(), 6, &hot_every(12, 35), Some(0));
    let c = next.change.as_ref().unwrap();
    assert_eq!(c.wall_ms, (379.0, 390.0));
    // five runs 44 ms apart: 1.96 × √2 × 44 / 2.326
    assert_eq!(c.noise_ms, Some(52.4));
    assert!(c.within_noise, "{c:#?}");
    // a real move is still told from it
    let dir = tempfile::tempdir().unwrap();
    for (i, gap) in (30..35).enumerate() {
        ran(dir.path(), i as i64 + 1, &hot_every(12, gap), Some(0));
    }
    let slow = ran(dir.path(), 6, &hot_every(12, 45), Some(0));
    let c = slow.change.as_ref().unwrap();
    assert_eq!(c.wall_ms, (379.0, 500.0));
    assert!(!c.within_noise, "{c:#?}");
}

/// 33.0: two runs that happened to take the same time made a band of 0 ms,
/// and the third run's 11 ms were "its runs vary by 0 ms": a move. Two runs
/// say little: their band is never under what `check` allows one run over
/// another, three runs' never under half of it, and a band is past only when
/// the run moved by more than it.
#[test]
fn two_or_three_runs_alike_are_not_a_band_of_nothing() {
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot_every(12, 30), Some(0));
    // one run before: no band, judged against what `check` allows one run
    // over another (10% and 50 ms): the same time is within it (36.0)
    let second = ran(dir.path(), 2, &hot_every(12, 30), Some(0));
    assert_eq!(second.change.as_ref().unwrap().noise_ms, None);
    assert!(second.change.as_ref().unwrap().within_noise);
    // two before, 335 ms each: a tenth of it and 50 ms
    let third = ran(dir.path(), 3, &hot_every(12, 31), Some(0));
    let c = third.change.as_ref().unwrap();
    assert_eq!(c.wall_ms, (335.0, 346.0));
    assert_eq!(c.noise_ms, Some(83.5));
    assert!(c.within_noise, "{c:#?}");
    // three before (335, 335, 346 ms): 1.64 × 11 ms is 18 ms, under half the
    // room of their median (16.75 + 25 ms)
    let fourth = ran(dir.path(), 4, &hot_every(12, 30), Some(0));
    let c = fourth.change.as_ref().unwrap();
    assert!((c.noise_ms.unwrap() - 41.75).abs() < 0.06, "{c:#?}");
    assert!(c.within_noise, "{c:#?}");
    // four before (335, 335, 346, 335 ms): 1.35 × 11 ms is 15 ms, and more
    // runs never narrow the band under three's floor (half the room)
    let fifth = ran(dir.path(), 5, &hot_every(12, 34), Some(0));
    let c = fifth.change.as_ref().unwrap();
    assert_eq!(c.wall_ms, (335.0, 379.0));
    assert!((c.noise_ms.unwrap() - 41.75).abs() < 0.06, "{c:#?}");
    assert!(!c.within_noise, "{c:#?}");
    // the estimate itself: in any order, and none of one run
    assert_eq!(fixloop::spread_ms(&[]), None);
    assert_eq!(fixloop::spread_ms(&[335.0]), None);
    assert_eq!(
        fixloop::spread_ms(&[346.0, 335.0, 335.0, 335.0]),
        Some(41.8)
    );
    // past the floor, the range alone
    assert_eq!(
        fixloop::spread_ms(&[300.0, 335.0, 335.0, 335.0]),
        Some(47.1)
    );
    assert_eq!(fixloop::spread_ms(&[1000.0, 3000.0]), Some(4914.6));
    // a program of 10 s: more runs never narrow the band under three's floor
    let three = fixloop::spread_ms(&[10_000.0, 10_010.0, 10_000.0]).unwrap();
    let four = fixloop::spread_ms(&[10_000.0, 10_010.0, 10_000.0, 10_000.0]).unwrap();
    assert_eq!(three, 525.0);
    assert!(four >= three, "{four} under {three}");
    // runs alike to the millisecond are not a band of nothing
    for n in 3..=5 {
        assert_eq!(fixloop::spread_ms(&vec![335.0; n]), Some(41.8), "{n} runs");
    }
}

/// 28.0's eval: 6 polls of `_READY` under the 1% a finding needs in a run of
/// 1,000 requests, over it in a run of 30, read "back" with counts [6, 6]
/// and were listed as appeared. Judged by its counts, as much is open.
#[test]
fn a_finding_under_its_threshold_before_is_judged_by_its_counts_not_back() {
    let run = |others: u64| -> Vec<Record> {
        let mut rs: Vec<Record> = (1..=6)
            .map(|i| Record {
                method: "HEAD".into(),
                kind: "HeadObject".into(),
                status: Some(404),
                ..get(i, "out/_READY")
            })
            .collect();
        rs.extend((7..7 + others).map(|i| get(i, &format!("in/{i}.json"))));
        rs
    };
    let (big, small) = (run(1000), run(24));
    let a = run_of(&big);
    assert!(
        !a.observations.iter().any(|o| o.kind == "obs.polled")
            && a.traces.keys().any(|k| k.starts_with("obs.polled")),
        "under its threshold in the large run: {:?}",
        a.traces.keys()
    );
    let mut b = run_of(&small);
    assert!(b.observations.iter().any(|o| o.kind == "obs.polled"));
    b.measure(&small, &a);
    let c = compare_runs(&a, &b);
    let polled = c
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.polled"))
        .unwrap();
    assert_eq!((polled.state, polled.counts), (State::Open, Some([6, 6])));
    assert!(c.appeared.is_empty(), "{:#?}", c.appeared);
    // more of it, by its count: more, never back
    let mut more = run(24);
    more.extend((2000..2020).map(|i| Record {
        method: "HEAD".into(),
        kind: "HeadObject".into(),
        status: Some(404),
        ..get(i, "out/_READY")
    }));
    let mut b = run_of(&more);
    b.measure(&more, &a);
    let c = compare_runs(&a, &b);
    let polled = c
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.polled"))
        .unwrap();
    assert_eq!((polled.state, polled.counts), (State::More, Some([6, 26])));
}

/// 28.0's eval: `sonde run --trial -- etl.py 40` of a program run as
/// `etl.py` read "the command changed (— → 40)" and three less, and the
/// next run was compared with it. A trial's clean run of another command
/// is compared with none and is never the run before.
#[test]
fn a_trials_clean_run_of_another_command_is_not_the_programs_newest() {
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot(12), Some(0));
    // the trial's clean run, another command, kept with its trials
    let (path, mut header) = job(dir.path(), 2);
    header.command = Some("python job.py 40".into());
    let records = hot(3);
    write_run(&path, &header, &records);
    sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
    // while it is tried (`sonde run --trial`), before its verdicts are kept
    assert!(fixloop::tried_apart(&path, &header));
    let scenario = sonde_proxy::fault::scenarios()[0].clone();
    let t = sonde_analysis::trial::judge(&scenario, &records, 0, &records, 0);
    sonde_analysis::trial::save(&path, &[t]).unwrap();
    assert!(fixloop::tried_otherwise(
        &path,
        false,
        header.command.as_deref(),
        Some("python job.py")
    ));
    let kept = sonde_analysis::index::of(dir.path())
        .folder
        .findings
        .clone();
    let since = fixloop::since_last(
        dir.path(),
        &path,
        &header,
        &records,
        run_of(&records),
        &|_: &str| RequestPrices::default(),
        None,
    );
    assert!(since.is_none(), "{since:#?}");
    assert_eq!(
        sonde_analysis::index::of(dir.path())
            .folder
            .findings
            .clone(),
        kept
    );
    // the next run of the program is compared with its own run before
    let next = ran(dir.path(), 3, &hot(12), Some(0));
    assert!(next.previous.as_deref().unwrap().ends_with("run-01.sonde"));
    assert!(next.change.as_ref().unwrap().command_changed.is_none());
    assert_eq!(state_of(&next.findings, "obs.hot"), State::Open);
}

/// 29.0's eval: a finding was named once as it was made (`b/t{n}/`, what
/// the plan and `check` say) and again by the fix loop among the run's
/// findings at any threshold (`b/t00/`): a run again said it open and new.
/// A finding is named once, among the run's findings at any threshold; its
/// trace takes its name.
#[test]
fn a_finding_has_one_identity_in_the_plan_and_in_the_fix_loop() {
    let lists = |t00: usize, t01: usize| -> Vec<Record> {
        let mut out = Vec::new();
        for (prefix, n) in [("t00/", t00), ("t01/", t01)] {
            for _ in 0..n {
                out.push(list(out.len() as u64 + 1, prefix));
            }
        }
        out
    };
    // listed again and again, the other prefix twice: under its threshold
    let ra = lists(20, 2);
    let eps = sonde_analysis::episode::episodes(&ra);
    let plan = sonde_analysis::episode::observations(&ra, &eps);
    let a = run_of(&ra);
    assert_eq!(kinds(&a), ["obs.listed|b/t00/"]);
    assert_eq!(
        a.observations[0].identity, plan[0].identity,
        "the plan's and the loop's"
    );
    assert!(
        a.traces.contains_key("obs.listed|b/t00/"),
        "{:?}",
        a.traces.keys()
    );
    // the same again: open, nothing new
    let rb = lists(20, 2);
    let mut b = run_of(&rb);
    b.measure(&rb, &a);
    let c = compare_runs(&a, &b);
    assert!(c.findings.iter().all(|f| f.state == State::Open), "{c:#?}");
    // listed under its threshold now: less, not fixed and new
    let rc = lists(3, 2);
    let mut d = run_of(&rc);
    d.measure(&rc, &a);
    let c = compare_runs(&a, &d);
    assert_eq!(state_of(&c.findings, "obs.listed"), State::Less, "{c:#?}");
}

/// 29.0's eval: a footer read with one suffix GET in place of a HEAD and
/// two ranged GETs (91 requests, 31) read "the workload shrank: not counted
/// as a fix". The workload is the objects asked of, not the requests.
#[test]
fn the_same_objects_in_fewer_requests_is_no_smaller_workload() {
    let ranged = |id: u64, key: &str| {
        let mut r = get(id, key);
        r.lists = reqlog::Lists {
            request_headers: vec![reqlog::Header::new("Range", "bytes=-8")],
            ..Default::default()
        }
        .into();
        r
    };
    let footers = |old: bool| -> Vec<Record> {
        let mut rs = Vec::new();
        for i in 0..30 {
            let key = format!("t/part-{i:03}.parquet");
            if old {
                let mut h = get(rs.len() as u64 + 1, &key);
                h.method = "HEAD".into();
                h.kind = "HeadObject".into();
                rs.push(h);
                rs.push(ranged(rs.len() as u64 + 1, &key));
            }
            rs.push(ranged(rs.len() as u64 + 1, &key));
        }
        rs
    };
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &footers(true), Some(0));
    let after = ran(dir.path(), 2, &footers(false), Some(0));
    let c = after.change.as_ref().unwrap();
    assert_eq!(c.requests, (90, 30));
    assert_eq!(c.objects, (30, 30));
    assert!(c.workload_changed.is_none(), "{c:#?}");
}

/// After 30.0's merge: requests one after another counted 51 in one run and
/// 61 in the next of the same program, so no two runs read alike and no
/// noise band was known. A count that moves with the timing is not what
/// tells a fix.
#[test]
fn runs_alike_but_for_their_timing_have_a_noise_band() {
    let (a, b) = (run_of(&chain(20, 10)), run_of(&chain(17, 10)));
    assert!(
        a.observations
            .iter()
            .any(|o| o.identity.starts_with("obs.serial|"))
    );
    assert_eq!(
        fixloop::findings_of(Some("x"), &a.observations),
        fixloop::findings_of(Some("x"), &b.observations)
    );
    // a count of the program's own still tells them apart
    assert_ne!(
        fixloop::findings_of(Some("x"), &run_of(&hot(12)).observations),
        fixloop::findings_of(Some("x"), &run_of(&hot(13)).observations)
    );
}

/// 39.0's eval: 200 small files written, then each read three times, all
/// written as one JSONL file read three times. The writes' fix (obs.small)
/// does away with the reads of the files too: no smaller workload, a
/// verdict (38.0: unclear, exit 5, every time).
#[test]
fn small_files_written_as_one_take_their_reads_with_them() {
    let put = |id: u64, key: &str| {
        let mut r = get(id, key);
        r.method = "PUT".into();
        r.kind = "PutObject".into();
        r.request_bytes = Some(10).into();
        r
    };
    let mut before = Vec::new();
    for i in 0..200u64 {
        before.push(put(i + 1, &format!("in/part-{i:04}.json")));
    }
    for round in 0..3u64 {
        for i in 0..200u64 {
            before.push(get(1000 + round * 200 + i, &format!("in/part-{i:04}.json")));
        }
    }
    let mut after = vec![put(1, "in/part-0.jsonl")];
    for round in 0..3u64 {
        after.push(get(2 + round, "in/part-0.jsonl"));
    }
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &before, Some(0));
    let packed = ran(dir.path(), 2, &after, Some(0));
    let c = packed.change.as_ref().unwrap();
    assert!(c.workload_changed.is_none(), "{c:#?}");
    assert!(
        packed
            .findings
            .iter()
            .any(|f| f.identity.starts_with("obs.small|") && f.state == fixloop::State::Fixed),
        "{packed:#?}"
    );
}

/// 31.0's eval: 600 small reads packed into one shard, and 60 prefixes
/// listed one by one read as one listing, read "the workload shrank": the
/// objects a fixed finding named that the later run no longer asks of are
/// the fix's, whatever the operation, and its saving is counted.
#[test]
fn objects_a_fix_reads_or_lists_no_more_are_no_smaller_workload() {
    let sized = |id: u64, key: &str, bytes: u64| {
        let mut r = get(id, key);
        r.response_bytes = Some(bytes).into();
        r
    };
    let dir = tempfile::tempdir().unwrap();
    let samples: Vec<Record> = (0..600)
        .map(|i| sized(i + 1, &format!("img/{i:04}.jpg"), 10_000))
        .collect();
    ran(dir.path(), 1, &samples, Some(0));
    let packed = ran(
        dir.path(),
        2,
        &[sized(1, "shards/0.tar", 6_000_000)],
        Some(0),
    );
    let c = packed.change.as_ref().unwrap();
    assert!(c.workload_changed.is_none(), "{c:#?}");
    let f = packed
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.smallreads"))
        .unwrap();
    assert_eq!((f.state, f.saved_requests), (State::Fixed, Some(599)));

    let dir = tempfile::tempdir().unwrap();
    let crawl: Vec<Record> = (0..60).map(|i| list(i + 1, &format!("t/p={i}/"))).collect();
    ran(dir.path(), 1, &crawl, Some(0));
    let once = ran(dir.path(), 2, &[list(1, "t/")], Some(0));
    let c = once.change.as_ref().unwrap();
    assert!(c.workload_changed.is_none(), "{c:#?}");
    let f = once
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.crawl"))
        .unwrap();
    assert_eq!((f.state, f.saved_requests), (State::Fixed, Some(59)));
}

/// 31.0's eval: two keys read again and again, `t/00/x.json` and
/// `t/01/x.json`, were two findings; with the second read under its
/// threshold the first was named `t/{n}/x.json`, so the run said it fixed
/// and new at once, and kept both. A finding is told apart among the run's
/// findings at any threshold, not only among those over it.
#[test]
fn a_findings_identity_does_not_move_with_a_siblings_count() {
    let reads = |n01: u64| -> Vec<Record> {
        let mut rs: Vec<Record> = Vec::new();
        for i in 0..12u64 {
            rs.push(get(rs.len() as u64 + 1, "t/00/x.json"));
            if i < n01 {
                rs.push(get(rs.len() as u64 + 1, "t/01/x.json"));
            }
        }
        rs
    };
    let dir = tempfile::tempdir().unwrap();
    let first = ran(dir.path(), 1, &reads(12), Some(0));
    let hot = |f: &&fixloop::FindingChange| f.identity.starts_with("obs.hot");
    let mut ids: Vec<&str> = first
        .findings
        .iter()
        .filter(hot)
        .map(|f| f.identity.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["obs.hot|b/t/00/x.json", "obs.hot|b/t/01/x.json"]);
    let later = ran(dir.path(), 2, &reads(3), Some(0));
    let said: Vec<(&str, State)> = later
        .findings
        .iter()
        .filter(hot)
        .map(|f| (f.identity.as_str(), f.state))
        .collect();
    assert_eq!(
        said,
        [
            ("obs.hot|b/t/01/x.json", State::Less),
            ("obs.hot|b/t/00/x.json", State::Open),
        ],
        "{:#?}",
        later.findings
    );
    let kept = &fixloop::read(dir.path())["job"].findings;
    assert_eq!(kept.keys().filter(|k| k.starts_with("obs.hot")).count(), 2);
}

/// 32.0's eval: a hot key told apart from a one-off sibling of the run
/// (yesterday's `_SUCCESS` looked at once, the next Iceberg metadata
/// written once, the previous job's state read once) kept its date or id,
/// so each day's run read it fixed and new. A finding is told apart only
/// from the run's findings at any threshold, which a one-off is not.
#[test]
fn a_one_off_sibling_does_not_name_a_finding_by_its_date_or_id() {
    let put = |id: u64, key: &str| Record {
        method: "PUT".into(),
        kind: "PutObject".into(),
        request_bytes: Some(2_000).into(),
        ..get(id, key)
    };
    let day = |d: u64| -> Vec<Record> {
        let mut rs: Vec<Record> = Vec::new();
        let add = |rs: &mut Vec<Record>, r: fn(u64, &str) -> Record, key: String| {
            let id = rs.len() as u64 + 1;
            rs.push(r(id, &key));
        };
        // the day's marker read again and again, yesterday's looked at once
        add(
            &mut rs,
            get,
            format!("out/dt=2026-11-{:02}/_SUCCESS", d - 1),
        );
        for _ in 0..12 {
            add(&mut rs, get, format!("out/dt=2026-11-{d:02}/_SUCCESS"));
        }
        // Iceberg: this version's metadata read again and again, the next written
        for _ in 0..14 {
            add(&mut rs, get, format!("tbl/metadata/v{d}.metadata.json"));
        }
        let id = rs.len() as u64 + 1;
        rs.push(put(id, &format!("tbl/metadata/v{}.metadata.json", d + 1)));
        // the job's state read again and again, the previous job's once
        add(
            &mut rs,
            get,
            format!("jobs/{}/state.json", 1_794_558_000 + d - 1),
        );
        for _ in 0..16 {
            add(
                &mut rs,
                get,
                format!("jobs/{}/state.json", 1_794_558_000 + d),
            );
        }
        rs
    };
    let dir = tempfile::tempdir().unwrap();
    let first = ran(dir.path(), 1, &day(24), Some(0));
    let mut ids: Vec<&str> = first
        .findings
        .iter()
        .map(|f| f.identity.as_str())
        .filter(|i| i.starts_with("obs.hot"))
        .collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "obs.hot|b/jobs/{n}/state.json",
            "obs.hot|b/out/dt={v}/_SUCCESS",
            "obs.hot|b/tbl/metadata/v{n}.metadata.json",
        ]
    );
    let next = ran(dir.path(), 2, &day(25), Some(0));
    assert!(
        next.findings.iter().all(|f| f.state == State::Open),
        "{:#?}",
        next.findings
    );
    let kept = &fixloop::read(dir.path())["job"].findings;
    assert_eq!(kept.len(), next.findings.len(), "{kept:#?}");
}

/// 32.0's eval: two keys read again and again were two findings; with the
/// second gone the first was named as one alone (`t/{n}/x.json`), and
/// said open twice, once by each name. The finding the run before named
/// keeps its name, and the program keeps it once.
#[test]
fn a_finding_whose_sibling_is_gone_keeps_its_name() {
    let reads = |both: bool| -> Vec<Record> {
        let mut rs: Vec<Record> = Vec::new();
        for _ in 0..12u64 {
            rs.push(get(rs.len() as u64 + 1, "t/00/x.json"));
            if both {
                rs.push(get(rs.len() as u64 + 1, "t/01/x.json"));
            }
        }
        rs
    };
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &reads(true), Some(0));
    let hot = |f: &&fixloop::FindingChange| f.identity.starts_with("obs.hot");
    for minute in 2..=3 {
        let later = ran(dir.path(), minute, &reads(false), Some(0));
        let said: Vec<(&str, State)> = later
            .findings
            .iter()
            .filter(hot)
            .map(|f| (f.identity.as_str(), f.state))
            .collect();
        let expected: &[(&str, State)] = if minute == 2 {
            &[
                ("obs.hot|b/t/01/x.json", State::Fixed),
                ("obs.hot|b/t/00/x.json", State::Open),
            ]
        } else {
            &[("obs.hot|b/t/00/x.json", State::Open)]
        };
        assert_eq!(said, expected, "{:#?}", later.findings);
        let kept = &fixloop::read(dir.path())["job"].findings;
        assert_eq!(
            kept.keys().filter(|k| k.starts_with("obs.hot")).count(),
            2,
            "{kept:#?}"
        );
    }
}

/// 32.0's eval: 600 small reads then 60 of the same keys, and 60 prefixes
/// listed one by one then 6, with no fix, read "less, saved 540": what a
/// finding still there did away with is no fix's. Only a finding fixed
/// (gone at any threshold) frees the objects it named.
#[test]
fn a_workload_that_truly_shrank_is_no_fix() {
    let sized = |id: u64, key: &str| {
        let mut r = get(id, key);
        r.response_bytes = Some(10_000).into();
        r
    };
    let samples = |n: u64| -> Vec<Record> {
        (0..n)
            .map(|i| sized(i + 1, &format!("img/{i:04}.jpg")))
            .collect()
    };
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &samples(600), Some(0));
    let fewer = ran(dir.path(), 2, &samples(60), Some(0));
    let c = fewer.change.as_ref().unwrap();
    assert_eq!(
        c.uncounted(false).as_deref(),
        Some("the workload shrank"),
        "{c:#?}"
    );
    let f = fewer
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.smallreads"))
        .unwrap();
    assert_eq!(f.state, State::Less);
    assert!(f.saved_requests.is_none(), "{f:#?}");

    let dir = tempfile::tempdir().unwrap();
    let crawl =
        |n: u64| -> Vec<Record> { (0..n).map(|i| list(i + 1, &format!("t/p={i}/"))).collect() };
    ran(dir.path(), 1, &crawl(60), Some(0));
    let fewer = ran(dir.path(), 2, &crawl(6), Some(0));
    let c = fewer.change.as_ref().unwrap();
    assert_eq!(
        c.uncounted(false).as_deref(),
        Some("the workload shrank"),
        "{c:#?}"
    );
}

/// A request to `bucket/key`, the `id`th of its run.
fn to(id: u64, op: &str, bucket: &str, key: &str) -> Record {
    Record {
        method: match op {
            "PutObject" => "PUT",
            "DeleteObject" => "DELETE",
            _ => "GET",
        }
        .into(),
        kind: op.into(),
        bucket: Some(bucket.into()),
        status: Some(if op == "DeleteObject" { 204 } else { 200 }),
        ..get(id, key)
    }
}

/// `n` objects deleted one request each in each of `buckets`.
fn deleted(buckets: &[(&str, u64)]) -> Vec<Record> {
    let mut out = Vec::new();
    for (b, n) in buckets {
        for i in 0..*n {
            let id = out.len() as u64 + 1;
            out.push(to(id, "DeleteObject", b, &format!("tmp/{i}.bin")));
        }
    }
    out
}

fn identity_of(r: &Run, kind: &str) -> String {
    r.observations
        .iter()
        .find(|o| o.kind == kind)
        .unwrap_or_else(|| panic!("{kind} in {:?}", kinds(r)))
        .identity
        .clone()
}

/// 33.0: a finding about its bucket whose objects were in two buckets was
/// about the folder the two share, none: `obs.deletes|/`. With one of the
/// buckets cleaned up it was `obs.deletes|a`: one finding fixed and another
/// new, for less of the same. And a read written back was about the bucket
/// of the key written back the most, which is one bucket's this run and
/// another's the next. Several buckets are each named, and a finding with
/// one of them is the same finding.
#[test]
fn a_finding_about_several_buckets_is_one_finding_as_its_buckets_come_and_go() {
    let both = run_of(&deleted(&[("a", 30), ("b", 30)]));
    let one = run_of(&deleted(&[("a", 30)]));
    // one bucket's as it ever was; two named, sorted
    assert_eq!(identity_of(&one, "obs.deletes"), "obs.deletes|a");
    assert_eq!(identity_of(&both, "obs.deletes"), "obs.deletes|a,b");
    assert_eq!(
        identity_of(&run_of(&deleted(&[("b", 30), ("a", 30)])), "obs.deletes"),
        "obs.deletes|a,b"
    );
    // buckets named by the day are one, whatever the day
    let daily = |days: [u32; 2]| {
        let names = days.map(|d| format!("logs-2026-11-{d:02}"));
        run_of(&deleted(&[(&names[0], 30), (&names[1], 30)]))
    };
    assert_eq!(
        identity_of(&daily([25, 26]), "obs.deletes"),
        "obs.deletes|logs-{date}"
    );
    assert_eq!(
        identity_of(&daily([25, 26]), "obs.deletes"),
        identity_of(&daily([26, 27]), "obs.deletes")
    );
    // b cleaned up: less of the one finding, by the name it had
    let c = compare_runs(&both, &one);
    let of: Vec<_> = c
        .findings
        .iter()
        .filter(|f| f.identity.starts_with("obs.deletes"))
        .map(|f| (f.identity.as_str(), f.state, f.counts))
        .collect();
    assert_eq!(of, [("obs.deletes|a,b", State::Less, Some([60, 30]))]);
    // and back in both: more, not new
    let c = compare_runs(&one, &both);
    let of: Vec<_> = c
        .findings
        .iter()
        .filter(|f| f.identity.starts_with("obs.deletes"))
        .map(|f| (f.identity.as_str(), f.state))
        .collect();
    assert_eq!(of, [("obs.deletes|a", State::More)]);
    // other buckets altogether: another finding
    let c = compare_runs(&one, &run_of(&deleted(&[("c", 30)])));
    assert_eq!(state_of(&c.findings, "obs.deletes|a"), State::Fixed);
    assert_eq!(state_of(&c.findings, "obs.deletes|c"), State::New);
    // under its threshold in the one bucket left (a trace): less, not fixed
    let c = compare_runs(&both, &run_of(&deleted(&[("b", 5)])));
    let of: Vec<_> = c
        .findings
        .iter()
        .filter(|f| f.identity.starts_with("obs.deletes"))
        .map(|f| (f.identity.as_str(), f.state))
        .collect();
    assert_eq!(of, [("obs.deletes|a,b", State::Less)]);

    // a read written back in two buckets: whichever key is written back
    // the most, one finding
    let rmw = |cycles: &[(&str, u64)]| {
        let mut out = Vec::new();
        for (b, n) in cycles {
            for _ in 0..*n {
                for op in ["GetObject", "PutObject"] {
                    out.push(to(out.len() as u64 + 1, op, b, "state.json"));
                }
            }
        }
        run_of(&out)
    };
    let (x, y) = (rmw(&[("a", 4), ("b", 3)]), rmw(&[("a", 3), ("b", 4)]));
    assert_eq!(identity_of(&x, "obs.rmw"), "obs.rmw|a,b");
    assert_eq!(identity_of(&y, "obs.rmw"), "obs.rmw|a,b");
    assert_eq!(identity_of(&rmw(&[("a", 4)]), "obs.rmw"), "obs.rmw|a");
    let c = compare_runs(&x, &y);
    assert_eq!(state_of(&c.findings, "obs.rmw"), State::Open);
    assert_eq!(
        c.findings
            .iter()
            .filter(|f| f.identity.starts_with("obs.rmw"))
            .count(),
        1
    );

    // over a program's runs: kept by the name it was first known by
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &deleted(&[("a", 30), ("b", 30)]), Some(0));
    let less = ran(dir.path(), 2, &deleted(&[("a", 30)]), Some(0));
    let again = ran(dir.path(), 3, &deleted(&[("a", 30)]), Some(0));
    for (said, state) in [(&less, State::Less), (&again, State::Open)] {
        let of: Vec<_> = said
            .findings
            .iter()
            .filter(|f| f.identity.starts_with("obs.deletes"))
            .map(|f| (f.identity.as_str(), f.state))
            .collect();
        assert_eq!(of, [("obs.deletes|a,b", state)]);
    }
    let kept = fixloop::read(dir.path());
    let ids: Vec<&String> = kept["job"]
        .findings
        .keys()
        .filter(|k| k.starts_with("obs.deletes"))
        .collect();
    assert_eq!(ids, ["obs.deletes|a,b"]);
}

/// What a project wrote of a finding about several buckets by the rules
/// before (`obs.deletes|/`, a read written back by its first key's bucket)
/// names it still, in `[check] expect` and `[check.findings]`; a program's
/// kept `…|/`, which names no bucket, is let go.
#[test]
fn names_given_a_finding_about_several_buckets_by_older_rules_still_name_it() {
    use sonde_analysis::program::{expected, gated, loose};
    let both = run_of(&deleted(&[("a", 30), ("b", 30)]));
    let deletes: Vec<_> = both
        .observations
        .iter()
        .filter(|o| o.kind == "obs.deletes")
        .cloned()
        .collect();
    assert_eq!(deletes[0].identity, "obs.deletes|a,b");
    let known = |id: &str, n: usize| std::collections::BTreeMap::from([(id.to_string(), n)]);
    for id in [
        "obs.deletes|/",
        "obs.deletes|a,b",
        "obs.deletes|b",
        "obs.deletes|a,c",
    ] {
        assert!(gated(&deletes, &known(id, 60)).is_empty(), "{id}");
        assert!(loose(&deletes, &known(id, 60)).is_empty(), "{id}");
        assert_eq!(gated(&deletes, &known(id, 20))[0].known, Some(20), "{id}");
        let why =
            std::collections::BTreeMap::from([(id.to_string(), "a nightly sweep".to_string())]);
        assert_eq!(expected(&deletes[0], &why), Some("a nightly sweep"), "{id}");
    }
    // another bucket's, or another kind's, is not it
    for id in ["obs.deletes|c", "obs.small|/", "obs.small|a"] {
        assert_eq!(gated(&deletes, &known(id, 60))[0].known, None, "{id}");
    }
    // an entry of two buckets names the finding left in one of them
    let one = run_of(&deleted(&[("a", 30)]));
    let left: Vec<_> = one
        .observations
        .iter()
        .filter(|o| o.kind == "obs.deletes")
        .cloned()
        .collect();
    assert!(gated(&left, &known("obs.deletes|a,b", 60)).is_empty());
    assert_eq!(loose(&left, &known("obs.deletes|a,b", 60))[0].count, 30);

    // a program's findings kept by rules 5
    let tracked = |kind: &str| {
        serde_json::json!({
            "kind": kind, "text": "t", "state": "open", "since": "run-01.sonde",
            "predicted": {"requests": 11, "ms": 0.0}
        })
    };
    let mut kept: fixloop::Program = serde_json::from_value(serde_json::json!({
        "rules": 5,
        "findings": {
            "obs.deletes|/": tracked("obs.deletes"),
            "obs.small|data": tracked("obs.small"),
            "obs.rmw|a": tracked("obs.rmw"),
        }
    }))
    .unwrap();
    assert_eq!(kept.rekey(), 1);
    assert_eq!(kept.rules, 7);
    let ids: Vec<&String> = kept.findings.keys().collect();
    assert_eq!(ids, ["obs.rmw|a", "obs.small|data"]);
}

fn wrote(id: u64, key: &str) -> Record {
    let mut r = get(id, key);
    r.method = "PUT".into();
    r.kind = "PutObject".into();
    r
}

/// What a run leaves in the store is held against the run before, and said
/// only when it differs: the same outputs under keys that change every run
/// say nothing; an output no longer written is said, with which.
#[test]
fn a_run_that_leaves_other_objects_than_the_run_before_says_so() {
    let job = |uuid: &str, parts: u64, marker: bool| {
        let mut rs = hot(30);
        rs.extend((0..parts).map(|i| wrote(100 + i, &format!("out/part-{i:05}-{uuid}.parquet"))));
        if marker {
            rs.push(wrote(200, "out/_SUCCESS"));
        }
        rs
    };
    let dir = tempfile::tempdir().unwrap();
    ran(
        dir.path(),
        1,
        &job("3f2504e0-4f89-11d3-9a0c-0305e82c3301", 4, true),
        Some(0),
    );
    // the same job again: other keys, the same objects
    let again = ran(
        dir.path(),
        2,
        &job("9b2c1d7e-0a3f-4c55-8e21-77aa01bc9f10", 4, true),
        Some(0),
    );
    assert_eq!(again.change.as_ref().unwrap().left, None);
    // a "fix" that also stopped writing the marker, and one part fewer
    let after = ran(
        dir.path(),
        3,
        &job("0c1d2e3f-4a5b-4c6d-8e7f-001122334455", 3, false),
        Some(0),
    );
    let left = after
        .change
        .as_ref()
        .unwrap()
        .left
        .clone()
        .expect("it differs");
    assert_eq!((left.fewer, left.more, left.absent), (2, 0, 1));
    assert_eq!(left.key.as_deref(), Some("b/out/_SUCCESS"));
    // and more than before
    let more = ran(
        dir.path(),
        4,
        &job("aaaaaaaa-4a5b-4c6d-8e7f-001122334455", 5, false),
        Some(0),
    );
    let left = more
        .change
        .as_ref()
        .unwrap()
        .left
        .clone()
        .expect("it differs");
    assert_eq!((left.fewer, left.more, left.absent), (0, 2, 0));
}

/// 34.9.0: on a program's second run no noise band is known (one run
/// before), and the calibration still judged the time moved as if exact
/// ("more than predicted"). 36.0: it is judged against what one run can
/// tell (10% and 50 ms, as `check` allows) and said to be provisional.
#[test]
fn calibration_on_a_second_run_has_no_noise() {
    let dir = tempfile::tempdir().unwrap();
    let names = ["etl-2-again.sonde", "etl-3-no-head.sonde"];
    for n in names {
        std::fs::copy(fixture(n), dir.path().join(n)).unwrap();
    }
    let prices = |_: &str| RequestPrices::default();
    let mut last = None;
    for n in names {
        let path = dir.path().join(n);
        let s = RunFile::open_lean(&path).unwrap();
        let r = Run::analysed(
            &s.header,
            &s.records,
            &Default::default(),
            &RequestPrices::default(),
        );
        last = fixloop::since_last(dir.path(), &path, &s.header, &s.records, r, &prices, None);
    }
    let c = last.unwrap().change.unwrap();
    assert_eq!((c.noise_ms, c.within_noise), (None, false));
    let cal = c.calibration.expect("a fix predicted to save time");
    assert_eq!(cal.verdict, "within");
    assert!(cal.provisional);
    assert!(
        cal.text
            .ends_with("(one run before: judged against 10% and 50 ms, provisional)"),
        "{}",
        cal.text
    );
    assert!(cal.phrases.iter().any(|p| p.key == "calib.provisional"));
}

/// 34.9.0: two runs alike but for one 500 InternalError the SDK retried
/// into a 200 read `run --verdict` worse (exit 1), and the other way better:
/// a transient failure retried into a success is the store's noise.
#[test]
fn one_retried_500_makes_the_verdict_no_worse() {
    let mk = |with500: bool| {
        let mut rs: Vec<Record> = (0..200u64)
            .map(|i| Record {
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 10).unwrap(),
                ..get(i + 1, &format!("d/{i}"))
            })
            .collect();
        if with500 {
            let mut r = get(201, "d/0");
            r.time = rs[0].time - chrono::Duration::milliseconds(5);
            r.status = Some(500);
            r.rare_mut().error_body = Some("<Error><Code>InternalError</Code></Error>".into());
            rs.insert(0, r);
        }
        rs
    };
    let mut h =
        sonde_analysis::run::RunHeader::new("e", "http://e", "", Some("python etl.py".into()));
    h.name = Some("etl".into());
    let verdict = |a: &[Record], b: &[Record]| {
        let a = Run::analysed(&h, a, &Default::default(), &RequestPrices::default());
        let b = Run::analysed(&h, b, &Default::default(), &RequestPrices::default());
        let c = compare_runs(&a, &b);
        assert!(
            !c.findings
                .iter()
                .any(|f| f.identity.starts_with("obs.errors")),
            "{:#?}",
            c.findings
        );
        let s = fixloop::SinceLast {
            program: "etl".into(),
            failed: None,
            empty: false,
            all_failed: false,
            incomplete: false,
            previous: Some("a".into()),
            findings: c.findings.clone(),
            change: Some(c),
            unsaved: None,
        };
        fixloop::verdict(Some(&s))
    };
    let (clean, retried) = (mk(false), mk(true));
    assert_eq!(verdict(&clean, &retried), fixloop::Verdict::Same);
    assert_eq!(verdict(&retried, &clean), fixloop::Verdict::Same);
    // given up on (no retry) while the program went on: what it asked for
    // was never got, and the run is the worse for it (56.0; it was "the
    // same", one failure being chance)
    let mut gave_up = clean.clone();
    let mut r = get(201, "gone");
    r.status = Some(500);
    gave_up.push(r);
    assert_eq!(verdict(&clean, &gave_up), fixloop::Verdict::Worse);
}

/// A poll every tenth of a second, then backing off (from half a second,
/// doubling, as SDKs' waiters do): no poll left to act on, fixed; not less
/// for as long as the program waits for its marker.
#[test]
fn polling_that_backs_off_is_fixed() {
    let polls = |at_ms: &[i64]| -> Vec<Record> {
        let mut rs: Vec<Record> = (0..40u64)
            .map(|i| get(i + 1, &format!("in/{i}.json")))
            .collect();
        for (n, ms) in at_ms.iter().enumerate() {
            rs.push(Record {
                method: "HEAD".into(),
                kind: "HeadObject".into(),
                status: Some(404),
                time: DateTime::from_timestamp_millis(1_700_000_001_000 + ms).unwrap(),
                ..get(100 + n as u64, "out/_SUCCESS")
            });
        }
        rs
    };
    let fast: Vec<i64> = (0..30).map(|i| i * 100).collect();
    let a = run_of(&polls(&fast));
    assert!(a.observations.iter().any(|o| o.kind == "obs.polled"));
    for backoff in [
        vec![0, 500, 1_500, 3_500, 7_500],
        // jittered
        vec![0, 480, 1_470, 3_430, 7_390],
    ] {
        let rb = polls(&backoff);
        let mut b = run_of(&rb);
        b.measure(&rb, &a);
        let c = compare_runs(&a, &b);
        assert_eq!(
            state_of(&c.findings, "obs.polled"),
            State::Fixed,
            "{backoff:?}: {c:#?}"
        );
    }
}

/// 35.0's audit: 80 records written one PUT each, an object a folder
/// (`out/part-NNNN/rec.json`), then deleted one by one, then two config
/// files. Packed into one object deleted in one request, the run sent 4
/// requests of 162: judged on the findings whose requests went away (the
/// small files and the deletes fixed, their savings counted), not as a
/// smaller workload. A run that writes 20 of the 80 records is one.
#[test]
fn requests_a_fix_did_away_with_are_no_smaller_workload_and_less_work_is() {
    let put = |id: u64, key: &str, bytes: u64| Record {
        method: "PUT".into(),
        kind: "PutObject".into(),
        request_bytes: Some(bytes).into(),
        ..get(id, key)
    };
    let delete = |id: u64, key: &str| Record {
        method: "DELETE".into(),
        kind: "DeleteObject".into(),
        status: Some(204),
        ..get(id, key)
    };
    // (what a run itself deletes again is no small file, 47.0)
    let job = |n: usize, scratch: bool| -> Vec<Record> {
        let mut rs = Vec::new();
        for i in 0..n {
            rs.push(put(
                rs.len() as u64 + 1,
                &format!("out/part-{i:04}/rec.json"),
                8,
            ));
        }
        rs.push(put(rs.len() as u64 + 1, "cfg/a", 1));
        rs.push(put(rs.len() as u64 + 1, "cfg/b", 2));
        for i in 0..n * usize::from(scratch) {
            rs.push(delete(
                rs.len() as u64 + 1,
                &format!("out/part-{i:04}/rec.json"),
            ));
        }
        rs
    };
    let packed = [
        put(1, "out/records.jsonl", 640),
        put(2, "cfg/a", 1),
        put(3, "cfg/b", 2),
        Record {
            method: "POST".into(),
            kind: "DeleteObjects".into(),
            ..get(4, "")
        },
    ];
    for (kind, scratch) in [("obs.small", false), ("obs.deletes", true)] {
        let dir = tempfile::tempdir().unwrap();
        let before = ran(dir.path(), 1, &job(80, scratch), Some(0));
        let found = |k: &str| before.findings.iter().any(|f| f.identity.starts_with(k));
        assert!(found(kind), "{before:#?}");
        let packed = &packed[..packed.len() - usize::from(!scratch)];
        let after = ran(dir.path(), 2, packed, Some(0));
        let c = after.change.as_ref().unwrap();
        assert!(c.workload_changed.is_none(), "{c:#?}");
        let f = after
            .findings
            .iter()
            .find(|f| f.identity.starts_with(kind))
            .unwrap_or_else(|| panic!("{kind} in {after:#?}"));
        assert!(matches!(f.state, State::Fixed | State::Less), "{f:#?}");
        assert!(f.saved_requests.is_some_and(|n| n >= 78), "{f:#?}");
    }

    // a quarter of the records: less work, said so
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &job(80, true), Some(0));
    let fewer = ran(dir.path(), 2, &job(20, true), Some(0));
    let c = fewer.change.as_ref().unwrap();
    assert!(c.workload_changed.is_some(), "{c:#?}");
}

/// 35.1's eval: a finding fixed and the run ten times slower read "better"
/// (exit 0) on a program's second run: with one run before no band was known,
/// so the time was never weighed. It is weighed against what one run can tell
/// (10% + 50 ms, as `check` allows): a fix and a run slower past that is not
/// told (unclear, said why), nor slower with nothing fixed; slower past three
/// times it is worse (38.0).
#[test]
fn a_fix_and_a_run_slower_past_one_run_s_room_is_not_better() {
    let spaced = |keys: &[&str], gap: i64| -> Vec<Record> {
        keys.iter()
            .enumerate()
            .map(|(i, k)| Record {
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * gap).unwrap(),
                ..get(i as u64 + 1, k)
            })
            .collect()
    };
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot_every(12, 30), Some(0));
    // the hot key read once (fixed), the run 465 ms, not 335 ms: past the
    // room of one run, not three times it (38.0)
    let slower = ran(dir.path(), 2, &spaced(&["hot", "a", "b"], 230), Some(0));
    assert_eq!(state_of(&slower.findings, "obs.hot"), State::Fixed);
    let c = slower.change.as_ref().unwrap();
    assert_eq!(c.noise_ms, None);
    assert!(!c.within_noise, "{c:#?}");
    assert_eq!(fixloop::verdict(Some(&slower)), fixloop::Verdict::Unclear);
    let why = fixloop::unclear_why(&slower).expect("said why");
    assert!(
        why.contains("a finding fixed, but the time is up, 335 ms → 465 ms"),
        "{why}"
    );
    // 3 s, not 335 ms: slower, fix or none
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot_every(12, 30), Some(0));
    let slower = ran(dir.path(), 2, &spaced(&["hot", "a", "b"], 1_500), Some(0));
    assert_eq!(fixloop::verdict(Some(&slower)), fixloop::Verdict::Worse);
    // the same faster: better
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot_every(12, 30), Some(0));
    let faster = ran(dir.path(), 2, &spaced(&["hot", "a", "b"], 10), Some(0));
    assert_eq!(fixloop::verdict(Some(&faster)), fixloop::Verdict::Better);
    // slower and nothing fixed: worse; within the room: the same
    let dir = tempfile::tempdir().unwrap();
    ran(dir.path(), 1, &hot_every(12, 30), Some(0));
    let worse = ran(dir.path(), 2, &hot_every(12, 300), Some(0));
    assert_eq!(fixloop::verdict(Some(&worse)), fixloop::Verdict::Worse);
    let same = ran(dir.path(), 3, &hot_every(12, 300), Some(0));
    assert_eq!(fixloop::verdict(Some(&same)), fixloop::Verdict::Same);
}

/// 35.1's eval: a chain of requests one after another from three lines (a
/// download, a read and write back, a pointer followed from object to object)
/// was one finding, "35 requests … 8 at once", at the first line. Requests of
/// one line and one shape of key are a loop, a finding of its own; another
/// line's in the same chain are never sent at once with them. Sending one
/// loop at once reads it fixed, not the chain's one finding less.
#[test]
fn each_loop_of_a_chain_is_a_finding_of_its_own_and_fixed_alone() {
    let step = |rs: &mut Vec<Record>, key: String, place: &str, at: i64| {
        let mut r = Record {
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            latency_ms: 30.0,
            ..get(rs.len() as u64 + 1, &key)
        };
        r.lists_mut().request_headers = vec![reqlog::Header::new("x-sonde-caller", place)];
        rs.push(r);
    };
    let mut before = Vec::new();
    for i in 0..20 {
        step(
            &mut before,
            format!("in/{i}.json"),
            "job.py:10 load",
            i * 62,
        );
        step(
            &mut before,
            format!("ptr/{i}"),
            "job.py:21 follow",
            i * 62 + 31,
        );
    }
    let a = run_of(&before);
    let mut loops: Vec<(&str, usize)> = a
        .observations
        .iter()
        .filter(|o| o.kind == "obs.serial")
        .map(|o| (o.identity.as_str(), o.impact))
        .collect();
    loops.sort();
    assert_eq!(
        loops,
        [
            ("obs.serial|b/in/{n}.json|read|job.py load", 20),
            ("obs.serial|b/ptr/{n}|read|job.py follow", 20)
        ]
    );
    // the reads of in/ sent eight at once; the pointers still one by one
    let mut after = Vec::new();
    for i in 0..20 {
        step(
            &mut after,
            format!("in/{i}.json"),
            "job.py:10 load",
            (i / 8) * 31,
        );
    }
    for i in 0..20 {
        step(
            &mut after,
            format!("ptr/{i}"),
            "job.py:21 follow",
            100 + i * 31,
        );
    }
    let mut b = run_of(&after);
    b.measure(&after, &a);
    let c = compare_runs(&a, &b);
    assert_eq!(
        state_of(&c.findings, "obs.serial|b/in/"),
        State::Fixed,
        "{c:#?}"
    );
    assert_eq!(state_of(&c.findings, "obs.serial|b/ptr/"), State::Open);
}

/// Two loops of one shape of key that ask the same, from two places in the
/// code, are two findings (identity rules 7: by file and function): neither
/// is dropped where findings are kept by identity, and sending one at once
/// reads it fixed and the other open. A line moved by an edit above it is
/// the same loop; two lines of one function, one loop.
#[test]
fn two_loops_of_one_shape_in_two_places_are_two_findings() {
    let step = |rs: &mut Vec<Record>, key: String, place: &str, at: i64| {
        let mut r = Record {
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            latency_ms: 30.0,
            ..get(rs.len() as u64 + 1, &key)
        };
        r.lists_mut().request_headers = vec![reqlog::Header::new("x-sonde-caller", place)];
        rs.push(r);
    };
    let two = |first_at_once: bool, second: &str| {
        let mut rs = Vec::new();
        for i in 0..20 {
            let at = if first_at_once { (i / 8) * 31 } else { i * 31 };
            step(&mut rs, format!("in/{i}.json"), "job.py:10 load", at);
        }
        for i in 0..20 {
            step(
                &mut rs,
                format!("in/{}.json", 100 + i),
                second,
                1_000 + i * 31,
            );
        }
        rs
    };
    let before = two(false, "job.py:30 reload");
    let a = run_of(&before);
    let mut loops: Vec<&str> = a
        .observations
        .iter()
        .filter(|o| o.kind == "obs.serial")
        .map(|o| o.identity.as_str())
        .collect();
    loops.sort();
    assert_eq!(loops.len(), 2, "{loops:?}");
    assert_ne!(loops[0], loops[1]);
    assert_eq!(
        loops,
        [
            "obs.serial|b/in/{n}.json|read|job.py load",
            "obs.serial|b/in/{n}.json|read|job.py reload"
        ]
    );
    // each kept, by its identity, where the fix loop reads it
    assert_eq!(
        a.traces
            .keys()
            .filter(|k| k.starts_with("obs.serial"))
            .count(),
        2,
        "{:?}",
        a.traces.keys().collect::<Vec<_>>()
    );
    // the first sent at once, the second moved down by an edit above it
    let after = two(true, "job.py:34 reload");
    let mut b = run_of(&after);
    b.measure(&after, &a);
    let c = compare_runs(&a, &b);
    let states: Vec<(String, State)> = c
        .findings
        .iter()
        .filter(|f| f.identity.starts_with("obs.serial"))
        .map(|f| (f.identity.clone(), f.state))
        .collect();
    assert!(states.iter().any(|(_, s)| *s == State::Fixed), "{states:?}");
    assert!(states.iter().any(|(_, s)| *s == State::Open), "{states:?}");
    assert!(!states.iter().any(|(_, s)| *s == State::New), "{states:?}");
    // two lines of one function: one loop, both lines' requests
    let one = run_of(&two(false, "job.py:30 load"));
    let loops: Vec<(&str, usize)> = one
        .observations
        .iter()
        .filter(|o| o.kind == "obs.serial")
        .map(|o| (o.identity.as_str(), o.impact))
        .collect();
    assert_eq!(loops, [("obs.serial|b/in/{n}.json|read|job.py load", 40)]);
}

/// 35.1's eval: a key checked with HEAD and read with GET 50 times, then read
/// once: the key read again (98 requests) and HEAD before GET (50) both
/// counted the HEADs, 148 requests saved of 99 gone. Each request gone is
/// credited once, whichever finding names it.
#[test]
fn a_request_gone_is_credited_to_one_finding() {
    let pair = |n: u64| -> Vec<Record> {
        (0..n)
            .flat_map(|i| {
                let mut h = get(2 * i + 1, "conf");
                h.method = "HEAD".into();
                h.kind = "HeadObject".into();
                [h, get(2 * i + 2, "conf")]
            })
            .collect()
    };
    let before = pair(50);
    let a = run_of(&before);
    let kinds: Vec<&str> = a.observations.iter().map(|o| o.phrases[0].key).collect();
    assert!(kinds.contains(&"obs.headget.one"), "{kinds:?}");
    // (the HEADs paired with a GET are that finding's, not the key read again's)
    assert!(kinds.contains(&"obs.hot"), "{kinds:?}");
    let after = vec![get(1, "conf")];
    let mut b = run_of(&after);
    b.measure(&after, &a);
    let c = compare_runs(&a, &b);
    let credited: usize = c.findings.iter().filter_map(|f| f.saved_requests).sum();
    assert_eq!(credited, 99, "{c:#?}");
}

/// 37.0: a finding there before and after, more of it or less, flipped the
/// verdict between runs of the same code (requests one after another, as a
/// pool's threads fell): its count says worse or better only when the run's
/// requests moved the same way. The time is weighed with the project's
/// tolerance, and two programs' runs are not judged.
#[test]
fn a_findings_count_alone_moves_no_verdict() {
    let h = sonde_analysis::run::RunHeader::new("e", "http://e", "", Some("python etl.py".into()));
    let rs: Vec<Record> = (0..50u64).map(|i| get(i + 1, &format!("d/{i}"))).collect();
    let a = Run::analysed(&h, &rs, &Default::default(), &RequestPrices::default());
    let since = |state: State, requests: (usize, usize)| {
        let mut c = compare_runs(&a, &a);
        c.requests = requests;
        let f = fixloop::FindingChange {
            identity: "obs.serial|b/d/{n}|read|etl.py load".into(),
            state,
            level: "warn",
            text: String::new(),
            phrases: Vec::new(),
            was: None,
            counts: None,
            predicted: Default::default(),
            saved_requests: None,
            saved: None,
            saved_text: None,
        };
        fixloop::SinceLast {
            program: "etl".into(),
            failed: None,
            empty: false,
            all_failed: false,
            incomplete: false,
            previous: Some("a".into()),
            findings: vec![f],
            change: Some(c),
            unsaved: None,
        }
    };
    let v = |s: &fixloop::SinceLast| fixloop::verdict(Some(s));
    assert_eq!(v(&since(State::More, (50, 50))), fixloop::Verdict::Same);
    assert_eq!(v(&since(State::Less, (50, 50))), fixloop::Verdict::Same);
    assert_eq!(v(&since(State::More, (50, 60))), fixloop::Verdict::Worse);
    assert_eq!(v(&since(State::Less, (50, 40))), fixloop::Verdict::Better);
    // new and fixed say it whatever the requests
    assert_eq!(v(&since(State::New, (50, 50))), fixloop::Verdict::Worse);
    assert_eq!(v(&since(State::Fixed, (50, 50))), fixloop::Verdict::Better);
    // but not a client's pool too small: of the timing near its threshold
    // always, the time says whether its fix worked (39.0: identical runs
    // said worse, then better)
    for state in [State::New, State::Fixed] {
        let mut pool = since(state, (50, 50));
        pool.findings[0].identity = "obs.pool".into();
        assert_eq!(v(&pool), fixloop::Verdict::Same, "{state:?}");
    }
    // 18% slower: past 10% + 50 ms of one run before, not three times
    // it (38.0: the time alone said worse of the same code); 50% slower is
    // past that; within a project's 25%, the same
    let mut slower = since(State::Open, (50, 50));
    slower.change.as_mut().unwrap().wall_ms = (1000.0, 1180.0);
    assert_eq!(v(&slower), fixloop::Verdict::Unclear);
    let why = fixloop::unclear_why(&slower).expect("said why");
    assert!(
        why.starts_with("only the time moved, 1.00 s → 1.18 s"),
        "{why}"
    );
    slower.change.as_mut().unwrap().wall_ms = (1000.0, 1500.0);
    assert_eq!(v(&slower), fixloop::Verdict::Worse);
    slower.change.as_mut().unwrap().wall_ms = (1000.0, 1180.0);
    slower.change.as_mut().unwrap().tolerance = Some(0.25);
    assert_eq!(v(&slower), fixloop::Verdict::Same);
    assert_eq!(fixloop::unclear_why(&slower), None);
    // a band of three runs or more: past half as much again of it says it,
    // either way; past the band and short of that is not told
    let banded = |wall: f64, band: f64, runs: usize| {
        let mut s = since(State::Open, (50, 50));
        let c = s.change.as_mut().unwrap();
        c.wall_ms = (1000.0, wall);
        fixloop::within_noise(c, Some((band, runs)));
        v(&s)
    };
    assert_eq!(banded(1180.0, 100.0, 3), fixloop::Verdict::Worse);
    assert_eq!(banded(820.0, 100.0, 5), fixloop::Verdict::Better);
    assert_eq!(banded(1120.0, 100.0, 5), fixloop::Verdict::Unclear);
    assert_eq!(banded(880.0, 100.0, 5), fixloop::Verdict::Unclear);
    assert_eq!(banded(1080.0, 100.0, 5), fixloop::Verdict::Same);
    // (a band of two runs is no surer than one run's room)
    assert_eq!(banded(1180.0, 100.0, 2), fixloop::Verdict::Unclear);
    // 43.0: a run whose time alone says something is run again, and judged
    // by the nearest of its times: a machine busy for a moment is no change
    let mut busy = since(State::Open, (50, 50));
    busy.change.as_mut().unwrap().wall_ms = (1000.0, 1500.0);
    assert!(fixloop::on_time_alone(&busy));
    let again = |s: &fixloop::SinceLast, now: f64| {
        let mut s = s.clone();
        let c = s.change.as_mut().unwrap();
        c.again_ms = Some(now);
        s
    };
    assert_eq!(v(&again(&busy, 1010.0)), fixloop::Verdict::Same);
    assert_eq!(v(&again(&busy, 1180.0)), fixloop::Verdict::Unclear);
    // slow again: it stands, and slower yet says no more
    let slow = again(&busy, 1490.0);
    assert_eq!(v(&slow), fixloop::Verdict::Worse);
    assert!(fixloop::on_time_alone(&slow));
    assert_eq!(
        fixloop::nearer(slow.change.as_ref().unwrap(), 1700.0),
        1490.0
    );
    assert_eq!(
        fixloop::nearer(slow.change.as_ref().unwrap(), 1020.0),
        1020.0
    );
    // and the run before is compared by its own time run again: a run slow
    // once is not what the next, slow each time, is held to
    let mut after = since(State::Open, (50, 50));
    let c = after.change.as_mut().unwrap();
    c.wall_ms = (1500.0, 1510.0);
    fixloop::as_confirmed(c, Some(1000.0), Some(1500.0));
    assert_eq!(c.wall_ms, (1000.0, 1510.0));
    assert_eq!(v(&after), fixloop::Verdict::Worse);
    let mut quick = busy.clone();
    quick.change.as_mut().unwrap().wall_ms = (1800.0, 1000.0);
    let quick = again(&quick, 1010.0);
    assert_eq!(v(&quick), fixloop::Verdict::Better);
    assert_eq!(
        fixloop::nearer(quick.change.as_ref().unwrap(), 1400.0),
        1400.0
    );
    assert_eq!(fixloop::time_gap(quick.change.as_ref().unwrap()), -790.0);
    // a finding says it too: running it again would tell nothing
    let mut found = since(State::New, (50, 60));
    found.change.as_mut().unwrap().wall_ms = (1000.0, 1500.0);
    assert!(!fixloop::on_time_alone(&found));
    assert!(!fixloop::on_time_alone(&since(State::Open, (50, 50))));
    assert!(!fixloop::another_run(40, 42) && !fixloop::another_run(100, 109));
    assert!(fixloop::another_run(40, 0) && fixloop::another_run(100, 111));
    // another program's run: not judged
    let mut other = since(State::Open, (50, 50));
    other.change.as_mut().unwrap().same_program = false;
    other.change.as_mut().unwrap().wall_ms = (1000.0, 100.0);
    assert_eq!(v(&other), fixloop::Verdict::Unclear);
    let why = fixloop::unclear_why(&other).expect("said why");
    assert!(why.contains("another program's"), "{why}");
    // 38.0's review: the command changed and the time moved far past what a
    // verdict needs read "only the time moved … run it again", and an agent
    // ran the changed command again and again: the reason is the command
    let mut changed = since(State::Open, (50, 50));
    changed.change.as_mut().unwrap().command_changed = Some("0.1 → 1.5".into());
    changed.change.as_mut().unwrap().wall_ms = (343.0, 1780.0);
    assert_eq!(v(&changed), fixloop::Verdict::Unclear);
    let why = fixloop::unclear_why(&changed).expect("said why");
    assert!(why.starts_with("the command changed (0.1 → 1.5)"), "{why}");
    assert!(!why.contains("run it again"), "{why}");
    // and so of a workload that grew, the time moved or not
    let mut grew = since(State::Open, (50, 50));
    grew.change.as_mut().unwrap().workload_changed = Some("objects 120 → 402, 3.4×".into());
    grew.change.as_mut().unwrap().objects = (120, 402);
    let why = fixloop::unclear_why(&grew).expect("said why");
    assert!(
        why.starts_with("the workload grew (objects 120 → 402, 3.4×)"),
        "{why}"
    );
}

/// 37.0: "the run before" was the newest run of the program's name in any
/// folder (an agent's `etl.py` compared with another session's): it is the
/// newest run in the same folder, or the one named (`run --since`).
#[test]
fn the_run_before_is_of_the_same_folder_or_the_one_named() {
    let dir = tempfile::tempdir().unwrap();
    let at = |minute: i64, cwd: &str| {
        let (path, mut header) = job(dir.path(), minute);
        header.cwd = Some(cwd.into());
        write_run(&path, &header, &[get(1, "a")]);
        (path, header)
    };
    let (here1, _) = at(1, "/work/a");
    let (_there, _) = at(2, "/work/b");
    let (here3, h3) = at(3, "/work/a");
    let before = fixloop::previous_run(dir.path(), "job", &h3, &here3).unwrap();
    assert_eq!(before.file_name(), here1.file_name());
    // named: that one, whatever the folder
    let named = dir.path().join("run-02.sonde");
    let s = fixloop::since_last(
        dir.path(),
        &here3,
        &h3,
        &[get(1, "a")],
        run_of(&[get(1, "a")]),
        &|_: &str| RequestPrices::default(),
        Some(&named),
    )
    .unwrap();
    assert_eq!(
        s.previous.as_deref(),
        Some(std::path::absolute(&named).unwrap().to_str().unwrap())
    );
}

/// 37.0 on Windows: the run before was said by `std::path::absolute`, which
/// there turns a data folder of `C:/…/data` (Git Bash's) into `C:\…\data`:
/// no path the runs list has, so the app's History compared the two the
/// wrong way round (the fixed finding new, with no saving). A whole path is
/// said as the folder lists it (here a `.` that `absolute` would drop).
#[test]
fn the_run_before_is_said_as_its_folder_lists_it() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(".");
    let (first, h1) = job(&dir, 1);
    write_run(&first, &h1, &[get(1, "a")]);
    let (path, header) = job(&dir, 2);
    write_run(&path, &header, &[get(1, "a")]);
    let s = fixloop::since_last(
        &dir,
        &path,
        &header,
        &[get(1, "a")],
        run_of(&[get(1, "a")]),
        &|_: &str| RequestPrices::default(),
        None,
    )
    .unwrap();
    let listed: Vec<String> = sonde_analysis::index::runs(&dir)
        .into_iter()
        .map(|(p, _)| p.to_string_lossy().into_owned())
        .collect();
    let previous = s.previous.expect("a run before");
    assert!(listed.contains(&previous), "{previous} in {listed:?}");
}

/// 38.0's eval: a key checked with a HEAD and read 40 times one after
/// another was planned to save 108 ms (`diagnoses[0].savesMs`), and its
/// fix was then predicted to save 155 ms: each finding's own saving added
/// up, the key read again and the reads one after another both credited
/// the time of the same 40 GETs. What a fix is predicted to save is the
/// plan's figure, each request's time credited once; and a time saved past
/// the prediction's high within the noise is said so, not "within".
#[test]
fn a_fix_is_predicted_to_save_what_its_plan_said_once() {
    let dir = tempfile::tempdir().unwrap();
    let prices = |_: &str| RequestPrices::default();
    let mut before = Vec::new();
    let mut at = 0i64;
    for _ in 0..40 {
        for kind in ["HeadObject", "GetObject"] {
            let id = before.len() as u64 + 1;
            before.push(Record {
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
                method: if kind == "HeadObject" { "HEAD" } else { "GET" }.into(),
                kind: kind.into(),
                latency_ms: 5.0,
                ..get(id, "conf.json")
            });
            at += 6;
        }
    }
    let after = vec![get(1, "conf.json")];
    let since = |minute: i64, records: &[Record]| {
        let (path, header) = job(dir.path(), minute);
        write_run(&path, &header, records);
        sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
        let r = Run::analysed(
            &header,
            records,
            &Default::default(),
            &RequestPrices::default(),
        );
        fixloop::since_last(dir.path(), &path, &header, records, r, &prices, None).unwrap()
    };
    let (_, h) = job(dir.path(), 1);
    let plan = sonde_analysis::view::Analysis::of_records(&h, &before, &RequestPrices::default());
    let planned: f64 = plan.diagnoses.iter().map(|d| d.saves_ms).sum();
    let own: f64 = plan
        .observations
        .iter()
        .filter(|o| o.saves_ms > 0.0)
        .map(|o| o.saves_ms)
        .sum();
    assert!(
        own > planned + 1.0,
        "the findings' own overlap: {own} of {planned}"
    );
    since(1, &before);
    let fixed = since(2, &after);
    let c = fixed.change.as_ref().unwrap();
    assert!(
        fixed.findings.iter().all(|f| f.state == State::Fixed),
        "{:#?}",
        fixed.findings
    );
    let cal = c
        .calibration
        .as_ref()
        .expect("a fix predicted to save time");
    assert!(
        (cal.predicted_ms - planned).abs() < 0.15,
        "predicted {} of the plan's {planned}",
        cal.predicted_ms
    );
    // measured past the high, within the noise: said so
    let mut c = c.clone();
    c.within_noise = false;
    c.noise_ms = Some(100.0);
    c.noise_runs = Some(5);
    c.wall_ms.1 = c.wall_ms.0 - cal.predicted.high - 50.0;
    let over = sonde_analysis::depth::calibrate(&c, &c.findings).unwrap();
    assert_eq!(over.verdict, "within");
    assert!(
        over.text
            .ends_with(": more than predicted, within the runs' noise"),
        "{}",
        over.text
    );
    c.wall_ms.1 = c.wall_ms.0 - cal.predicted.high;
    let within = sonde_analysis::depth::calibrate(&c, &c.findings).unwrap();
    assert!(
        within.text.ends_with(": within the prediction"),
        "{}",
        within.text
    );
}

/// 38.0's eval: requests one after another saving about 100 ms, the
/// threshold, were a finding in 6 runs of 10 of the same code, and
/// `[check.findings]` failed a run in two. Hysteresis: a loop the program's
/// run before found is found down to half the threshold; one under twice it
/// is near it, and `check` fails no run for it.
#[test]
fn a_loop_near_its_threshold_is_held_and_never_fails_a_check() {
    // keys read one after another, 8 ms each: 8 at once saves 7 of each 8
    let reads = |n: u64| -> Vec<Record> {
        (1..=n)
            .map(|i| Record {
                latency_ms: 8.0,
                ..get(i, &format!("d/{i}.json"))
            })
            .collect()
    };
    let serial = |os: &[sonde_analysis::episode::Observation]| {
        os.iter()
            .find(|o| o.kind == "obs.serial")
            .map(|o| (o.identity.clone(), o.near_threshold))
    };
    let eps = |rs: &[Record]| sonde_analysis::episode::episodes(rs);
    // 12 reads save 80 ms: no finding, unless the run before had it
    let rs = reads(12);
    assert_eq!(
        serial(&sonde_analysis::episode::observations(&rs, &eps(&rs))),
        None
    );
    let id = serial(&sonde_analysis::episode::traces(&rs, &eps(&rs)))
        .expect("a trace of it")
        .0;
    let held =
        sonde_analysis::episode::held_observations(&rs, &eps(&rs), std::slice::from_ref(&id));
    assert_eq!(serial(&held), Some((id.clone(), true)));
    // as the run's header says it, read whenever it is
    let mut h =
        sonde_analysis::run::RunHeader::new("e", "http://e", "", Some("python job.py".into()));
    h.held_findings = vec![id.clone()];
    let of = sonde_analysis::episode::observations_of(&h, &rs, &eps(&rs));
    assert_eq!(serial(&of), Some((id.clone(), true)));
    // 20 save 136 ms: found, near it; 40 save 280 ms: not near
    let rs = reads(20);
    assert_eq!(
        serial(&sonde_analysis::episode::observations(&rs, &eps(&rs))).map(|s| s.1),
        Some(true)
    );
    let rs = reads(40);
    assert_eq!(
        serial(&sonde_analysis::episode::observations(&rs, &eps(&rs))).map(|s| s.1),
        Some(false)
    );
    // `[check.findings]` without it: one near its threshold does not fail,
    // and is said; one past twice it does
    let known: std::collections::BTreeMap<String, usize> = Default::default();
    let check = |rs: &[Record]| {
        let os = sonde_analysis::episode::observations(rs, &eps(rs));
        (
            sonde_analysis::program::gated(&os, &known).len(),
            sonde_analysis::program::near_gated(&os, &known).len(),
        )
    };
    assert_eq!(check(&reads(20)), (0, 1));
    assert_eq!(check(&reads(40)), (1, 0));
    // known, and gone from a run: not said loose (its timing's doing)
    let known: std::collections::BTreeMap<String, usize> = [(id.clone(), 12)].into();
    let rs = reads(12);
    let os = sonde_analysis::episode::observations(&rs, &eps(&rs));
    assert!(sonde_analysis::program::loose(&os, &known).is_empty());
    // the program keeps what its newest run found of its timing alone:
    // what its next run is held to
    let mut p = fixloop::Program::default();
    let found =
        sonde_analysis::episode::held_observations(&rs, &eps(&rs), std::slice::from_ref(&id));
    p.take("r1.sonde", "2026-12-01T00:00:00Z", &found, &[], None);
    assert_eq!(p.timed, vec![id.clone()]);
    p.take("r2.sonde", "2026-12-02T00:00:00Z", &[], &[], None);
    assert!(p.timed.is_empty(), "under half its threshold: let go");
}

/// A run limited by its client's pool of 16 (`obs.pool`): `waves` of each
/// many at once, each as fast (as `a_pool_too_small_is_in_the_plan_with_its_setting`).
fn pooled(waves: &[(u64, usize)]) -> Vec<Record> {
    pooled_at(waves, 50.0)
}

/// [`pooled`], each request taking `ms`.
fn pooled_at(waves: &[(u64, usize)], ms: f64) -> Vec<Record> {
    let t0 = DateTime::from_timestamp_millis(1_700_000_000_000).unwrap();
    let (mut at, mut id, mut out) = (0.0f64, 0u64, Vec::new());
    for &(k, waves) in waves {
        for _ in 0..waves {
            for _ in 0..k {
                id += 1;
                let mut r = Record {
                    id,
                    time: t0 + chrono::Duration::microseconds((at * 1000.0) as i64),
                    method: "GET".into(),
                    kind: "GetObject".into(),
                    bucket: Some("b".into()),
                    key: Some(format!("k{id}").into()),
                    status: Some(200),
                    latency_ms: ms,
                    ..Default::default()
                };
                r.first_byte_ms = Some(ms - 5.0).into();
                r.lists_mut().request_headers.push(reqlog::Header::new(
                    "user-agent",
                    "Boto3/1.44.2 md/Botocore#1.44.2 Botocore/1.44.2",
                ));
                out.push(r);
            }
            at += ms;
        }
    }
    out
}

/// 38.0: two runs of unchanged code both limited by their pool, more at
/// once getting more done (a saving modelled) or always at its 16 (none):
/// the run before's `obs.pool` is made as the run's own is, so it is open,
/// not new, and the verdict is not worse.
#[test]
fn a_pool_too_small_in_two_runs_alike_is_open_not_new() {
    pool_in_two_runs_alike(&[(4, 20), (8, 20), (16, 60)]);
    pool_in_two_runs_alike(&[(16, 100)]);
}

fn pool_in_two_runs_alike(waves: &[(u64, usize)]) {
    let dir = tempfile::tempdir().unwrap();
    let rs = pooled(waves);
    let prices = |_: &str| RequestPrices::default();
    let mut last = None;
    for minute in [1, 2] {
        let (path, header) = job(dir.path(), minute);
        write_run(&path, &header, &rs);
        sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
        let a = sonde_analysis::view::Analysis::of_records(&header, &rs, &RequestPrices::default());
        assert!(
            a.observations.iter().any(|o| o.kind == "obs.pool"),
            "{:?}",
            a.observations.iter().map(|o| &o.kind).collect::<Vec<_>>()
        );
        last = a.since_last(dir.path(), &path, &header, &rs, &prices);
    }
    let since = last.expect("a run of a program");
    let pool = since
        .findings
        .iter()
        .find(|f| f.identity.starts_with("obs.pool"))
        .expect("obs.pool compared");
    assert_eq!(pool.state, State::Open, "{waves:?}: {:#?}", since.findings);
    assert_eq!(pool.counts.map(|c| c[0] == c[1]), Some(true), "{pool:#?}");
    assert_ne!(
        fixloop::verdict(Some(&since)),
        fixloop::Verdict::Worse,
        "{waves:?}"
    );
}

/// 38.0's DuckDB chase: each run offered twice the pool, 4 → 128, and the
/// time never moved. A pool larger than the run before's that made the run
/// no faster is the store's limit: no larger pool offered, and the next
/// run, as slow and unable to tell, holds that (39.0).
#[test]
fn a_larger_pool_no_faster_is_the_stores_limit_and_held() {
    let dir = tempfile::tempdir().unwrap();
    let prices = |_: &str| RequestPrices::default();
    let mut said = Vec::new();
    // 16 at once; then 32, each request twice as slow: as long
    for (minute, rs) in [
        (1, pooled_at(&[(16, 60)], 50.0)),
        (2, pooled_at(&[(32, 30)], 100.0)),
        (3, pooled_at(&[(32, 30)], 100.0)),
    ] {
        let (path, mut header) = job(dir.path(), minute);
        // as `sonde run` and the app's Run read the run before's when it begins
        fixloop::hold(&mut header, &[dir.path()]);
        write_run(&path, &header, &rs);
        sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
        let a = sonde_analysis::view::Analysis::of_records(&header, &rs, &RequestPrices::default());
        let l = a.limit.clone().expect("a limit");
        // queued for the pool each time; the client's limit only where a
        // larger pool is offered, the store's after (40.0: one verdict)
        let kind = if minute == 1 {
            "concurrency"
        } else {
            "firstByte"
        };
        assert_eq!(l.kind, kind, "{minute}: {}", l.text);
        assert!(
            minute == 1 || !l.text.contains("client's concurrency"),
            "{minute}: {}",
            l.text
        );
        let pool = a.observations.iter().any(|o| o.kind == "obs.pool");
        said.push((pool, l.fixes.is_empty(), l.text.clone()));
        a.since_last(dir.path(), &path, &header, &rs, &prices);
    }
    assert!(said[0].0 && !said[0].1, "{said:#?}");
    assert!(!said[1].0 && said[1].1, "{said:#?}");
    assert!(
        said[1]
            .2
            .contains("16 → 32 at once, and no faster than the run before's"),
        "{}",
        said[1].2
    );
    assert!(
        said[1].2.contains("the store is the limit"),
        "{}",
        said[1].2
    );
    // held: not offered again, nor said again
    assert!(!said[2].0 && said[2].1, "{said:#?}");
}
