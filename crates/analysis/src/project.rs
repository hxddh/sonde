//! A project's `sonde.toml`: its budget (`[check]`), its program's name
//! (`[program]`), how it is recorded (`[record]`) and its fault scenarios
//! (`[[scenario]]`). One reading for the CLI and the app, strict: a key
//! sonde does not know is an error in both, never passed over in one.
//! docs/configuration.md names every key.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::program::Budget;
use sonde_proxy::Policy;
use sonde_proxy::fault::Scenario;

/// The `[check]` table: a run's budget, kept with the code it is about
/// (`max-waiting` in ms, or "2s"; `baseline` a run,
/// `auto`, or an https URL of one).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Check {
    pub max_requests: Option<usize>,
    pub max_waiting: Option<toml::Value>,
    pub max_errors: Option<usize>,
    /// Bytes read out of the store, at most: bytes as a number, or "10 GiB".
    pub max_transfer: Option<toml::Value>,
    /// `[check.findings]` as written: each finding the project knows, by
    /// identity, with its count (written by `sonde check --init`: a run with
    /// a finding of another identity, or more of one, fails), or with why it
    /// is kept on purpose (a string; an identity or a kind for all of it:
    /// never a warning, and every output says the reason). Read into
    /// [`Check::findings`] and [`Check::expect`].
    #[serde(default, rename = "findings")]
    written: std::collections::BTreeMap<String, Known>,
    /// 38.0's `[check] expect`, now strings in `[check.findings]`: refused,
    /// with where it went.
    #[serde(default, rename = "expect")]
    expect_before: Option<toml::Value>,
    /// The findings known with their count.
    #[serde(skip)]
    pub findings: std::collections::BTreeMap<String, usize>,
    /// The findings kept on purpose, each with why.
    #[serde(skip)]
    pub expect: std::collections::BTreeMap<String, String>,
    /// The file has an empty `[check.findings]` table: what `check --init`
    /// writes of a run with no finding. It knows none, and any finding
    /// fails (37.0: it checked none). A table with a count holds every
    /// finding it does not name too ([`Check::known`]); one of reasons
    /// alone holds none.
    #[serde(skip)]
    pub findings_listed: bool,
    pub tolerance: Option<f64>,
    pub baseline: Option<String>,
}

impl Check {
    /// `max-waiting` in ms.
    pub fn max_waiting_ms(&self) -> Result<Option<f64>, String> {
        self.max_waiting
            .as_ref()
            .map(|v| duration_ms("max-waiting", v))
            .transpose()
    }

    /// `max-transfer` in bytes.
    pub fn max_transfer_bytes(&self) -> Result<Option<u64>, String> {
        self.max_transfer
            .as_ref()
            .map(|v| size_bytes("max-transfer", v))
            .transpose()
    }

    /// The limits a run is held to alone (no baseline: no tolerance).
    pub fn budget(&self) -> Result<Budget, String> {
        Ok(Budget {
            max_requests: self.max_requests,
            max_waiting_ms: self.max_waiting_ms()?,
            max_errors: self.max_errors,
            max_transfer: self.max_transfer_bytes()?,
            tolerance: None,
            known: self.known(),
            ..Default::default()
        })
    }

    /// `[check.findings]`, when the file has one (empty: no finding known).
    pub fn known(&self) -> Option<std::collections::BTreeMap<String, usize>> {
        (self.findings_listed || !self.findings.is_empty()).then(|| self.findings.clone())
    }
}

/// The `[program]` table: a name of the project's own for the program its
/// commands run (`runs`: `etl` for `python3 etl.py 5`), which that
/// program's runs, baseline and trial verdicts go by. A command that runs
/// another program goes by its own.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Program {
    pub name: Option<String>,
    pub runs: Option<String>,
    /// How many times a month the program runs: a run's cost and each
    /// finding's saving are then said a month (`show`, `run`).
    pub runs_per_month: Option<f64>,
}

impl Program {
    /// The name a run of `command` goes by: `name`, when the command runs
    /// the program `runs` names ([`crate::program::program_key`]).
    pub fn name_for(&self, command: &str) -> Option<String> {
        let runs = self.runs.as_deref()?.trim();
        (crate::program::program_key(Some(command)).as_deref() == Some(runs))
            .then(|| self.name.as_deref().map(|n| n.trim().to_string()))
            .flatten()
    }

    /// Both or neither: a name with no program to be for would name every
    /// command run in the folder.
    fn check(&self) -> Result<(), String> {
        if let Some(n) = self.runs_per_month
            && !(n.is_finite() && n > 0.0)
        {
            return Err(format!(
                "[program] runs-per-month = {n}: a number of runs, more than 0"
            ));
        }
        let given = |v: &Option<String>| v.as_deref().map(|v| !v.trim().is_empty());
        match (given(&self.name), given(&self.runs)) {
            (None, None) | (Some(true), Some(true)) => Ok(()),
            (Some(false), _) | (_, Some(false)) => Err(
                "[program]: an empty name or runs; give both or leave the table out".into(),
            ),
            (Some(true), None) => Err(
                "[program] name needs `runs`, what the program's commands run (`runs = \"etl\"` for `python3 etl.py`): a command that runs something else is not this program".into(),
            ),
            (None, Some(true)) => Err("[program] runs needs a `name` to give those runs".into()),
        }
    }
}

/// The `[record]` table: what a recording of the project lets through
/// (`allow`, `no-delete`, `read-only`), and whether its runs name the code
/// that sent each request (`name-callers`) and keep what it printed
/// (`output`), each on unless `false`.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Record {
    pub policy: Option<String>,
    /// Runs name the place in the program's code that sent each request
    /// (hooks that add `x-sonde-caller`: Python's boto3 on PYTHONPATH, the
    /// AWS SDK for JavaScript v3 with NODE_OPTIONS, the AWS SDK for Java 2
    /// with JAVA_TOOL_OPTIONS); `false` turns it off, as `--no-callers`.
    pub name_callers: Option<bool>,
    /// What the program prints is kept in its run; `false` turns it off, as
    /// `--no-output`.
    pub output: Option<bool>,
    /// The endpoint in TLS too, as `--tls`.
    #[serde(default)]
    pub tls: bool,
}

/// A fault scenario of the project's own, a `[[scenario]]`:
/// `fault = "503 SlowDown"` (or `500`, `lost-answer`, `cut-body`,
/// `lost-race`, `stale-list`, `late-object`, `other-writer`, `new-file`,
/// `delay 200ms`), `on` the kinds of request it is for, `prefix` the
/// keys, `times` the attempts at each request that meet it (1 unless said;
/// 0 is every attempt).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ScenarioTable {
    pub name: String,
    pub fault: String,
    #[serde(default)]
    pub on: Vec<String>,
    #[serde(default)]
    pub prefix: String,
    pub times: Option<u32>,
}

impl ScenarioTable {
    pub fn scenario(&self) -> Result<Scenario, String> {
        sonde_proxy::fault::project_scenario(
            &self.name,
            &self.fault,
            &self.on,
            &self.prefix,
            self.times,
        )
    }
}

/// An entry of `[check.findings]`: a count, or why it is kept.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Known {
    Count(usize),
    Why(String),
}

/// `sonde.toml` as written.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct File {
    #[serde(default)]
    pub check: Check,
    #[serde(default)]
    pub program: Program,
    #[serde(default)]
    pub record: Record,
    /// What the trials of the data take as right ([`crate::data::Rules`]).
    #[serde(default)]
    pub data: crate::data::Rules,
    #[serde(default)]
    pub scenario: Vec<ScenarioTable>,
}

/// `sonde.toml`, read and checked.
#[derive(Debug, Default, Clone)]
pub struct Project {
    pub path: Option<PathBuf>,
    pub file: File,
    pub scenarios: Vec<Scenario>,
    /// `[record] policy`, when it says one.
    pub policy: Option<Policy>,
}

/// What 38.0's `[check] expect` is now (39.0).
pub const EXPECT_MOVED: &str = "[check] expect is now [check.findings] (39.0): move each entry there as it was, `\"obs.hot|bucket/key\" = \"the reason\"`; a count there is a finding known, a reason one kept on purpose";

/// `sonde.toml` in `from` or a folder above it, to the repository's root.
pub fn find(from: &Path) -> Option<PathBuf> {
    let mut dir = from.to_path_buf();
    loop {
        let f = dir.join("sonde.toml");
        if f.is_file() {
            return Some(f);
        }
        if dir.join(".git").exists() || !dir.pop() {
            return None;
        }
    }
}

/// Reads and checks `sonde.toml`'s text: every key known, every scenario
/// one sonde can run, the program's name not empty, the policy one of three.
/// Durations are [`Check::budget`]'s to read: a run is not refused for its
/// budget, only `check` is.
pub fn parse(text: &str) -> Result<Project, String> {
    let mut file: File = toml::from_str(text).map_err(|e| {
        let hint = if text.contains("[[scenarios]]") {
            "\na scenario is a [[scenario]] table, one for each"
        } else {
            ""
        };
        format!("{}{hint}", e.to_string().trim_end())
    })?;
    file.program.check()?;
    // a table of reasons alone holds no other finding: kept on purpose is
    // said, not a gate (38.0's `expect` without `[check.findings]`)
    file.check.findings_listed = file.check.written.is_empty()
        && toml::from_str::<toml::Table>(text).is_ok_and(|t| {
            t.get("check")
                .and_then(toml::Value::as_table)
                .is_some_and(|c| c.contains_key("findings"))
        });
    if let Some(t) = file.check.tolerance {
        tolerance(t).map_err(|e| format!("[check] {e}"))?;
    }
    if file.check.expect_before.is_some() {
        return Err(EXPECT_MOVED.into());
    }
    for (k, v) in std::mem::take(&mut file.check.written) {
        match v {
            Known::Count(n) => {
                file.check.findings.insert(k, n);
            }
            Known::Why(why) => {
                if let Some(e) = crate::program::expect_error(&k, &why) {
                    return Err(e);
                }
                file.check.expect.insert(k, why);
            }
        }
    }
    let scenarios =
        sonde_proxy::fault::project_scenarios(file.scenario.iter().map(ScenarioTable::scenario))?;
    let policy = file
        .record
        .policy
        .as_deref()
        .map(|p| {
            Policy::named(p).ok_or_else(|| {
                format!("[record] policy = {p:?}: one of allow, no-delete, read-only")
            })
        })
        .transpose()?;
    Ok(Project {
        path: None,
        file,
        scenarios,
        policy,
    })
}

/// A tolerance as `[check] tolerance` takes it: a percent,
/// 0 or more.
pub fn tolerance(t: f64) -> Result<f64, String> {
    if t.is_finite() && t >= 0.0 {
        Ok(t)
    } else {
        Err(format!("tolerance = {t}: a percent, 0 or more"))
    }
}

/// [`parse`] of the file at `path`; an error names the file.
pub fn read(path: &Path) -> Result<Project, String> {
    let said = |e: String| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| said(e.to_string()))?;
    let mut p = parse(&text).map_err(said)?;
    p.path = Some(path.to_path_buf());
    Ok(p)
}

/// The project `from` is in: its `sonde.toml`, or none.
pub fn of(from: &Path) -> Result<Option<Project>, String> {
    find(from).map(|f| read(&f)).transpose()
}

/// Whether a run is the project's (`sonde.toml` at `toml`): of its program
/// by name when it names one, else recorded in the project's folder or
/// below it. Another program's run is never held to the project's `[check]`.
/// A proxy left listening recorded before 35.1 names no folder: it is no
/// program's, so a project of no program's name holds it.
pub fn holds(h: &crate::run::RunHeader, toml: &Path, name: Option<&str>) -> bool {
    match name {
        Some(n) => crate::program::key_of(h).as_deref() == Some(n),
        None if h.command.is_none() && h.cwd.is_none() => true,
        None => {
            let root = toml.parent().map(|d| d.canonicalize().unwrap_or(d.into()));
            let cwd = h
                .cwd
                .as_deref()
                .and_then(|d| crate::code::local_dir(Path::new(d)));
            let cwd = cwd.map(|c| c.canonicalize().unwrap_or(c));
            matches!((root, cwd), (Some(r), Some(c)) if c.starts_with(&r))
        }
    }
}

/// The project a run is of: the `sonde.toml` of the folder it ran in (else
/// of `here`), when the run is that project's ([`holds`]). One that cannot
/// be read is none here: `run` and `check` say what is wrong with it.
pub fn of_run(h: &crate::run::RunHeader, here: Option<PathBuf>) -> Option<Project> {
    let from = h
        .cwd
        .as_deref()
        .and_then(|d| crate::code::local_dir(Path::new(d)))
        .or(here)?;
    let p = of(&from).ok()??;
    let name = p
        .file
        .program
        .name
        .as_deref()
        .filter(|n| !n.trim().is_empty());
    holds(h, p.path.as_deref()?, name).then_some(p)
}

/// The room a run of `h` is allowed over its run before's time with no
/// noise known, a fraction: its project's `[check] tolerance` (none when it
/// says none, or the run is no project's: 10%).
pub fn tolerance_of(h: &crate::run::RunHeader) -> Option<f64> {
    of_run(h, None)?.file.check.tolerance.map(|t| t / 100.0)
}

/// "250ms", "2s", "1.5 s", or ms as a number.
pub fn duration_text(text: &str) -> Option<f64> {
    let t = text.trim();
    let (n, scale) = if let Some(n) = t.strip_suffix("ms") {
        (n, 1.0)
    } else if let Some(n) = t.strip_suffix('s') {
        (n, 1000.0)
    } else {
        (t, 1.0)
    };
    n.trim()
        .parse::<f64>()
        .ok()
        .map(|v| v * scale)
        .filter(|v| v.is_finite() && *v >= 0.0)
}

/// "10 GiB", "500 MB", "2048" (bytes): a size as sonde writes it, in
/// units of 1000 (`kB`, `MB`, `GB`, `TB`) or 1024 (`KiB`, `MiB`, `GiB`,
/// `TiB`).
pub fn size_text(text: &str) -> Option<u64> {
    let t = text.trim();
    let at = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(t.len());
    let (n, unit) = t.split_at(at);
    let scale: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        "kib" => 1024.0,
        "mib" => 1024.0 * 1024.0,
        "gib" => 1024.0 * 1024.0 * 1024.0,
        "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    n.parse::<f64>()
        .ok()
        .map(|v| v * scale)
        .filter(|v| v.is_finite() && *v >= 0.0 && *v <= u64::MAX as f64)
        .map(|v| v.round() as u64)
}

/// A size as `sonde.toml` writes it: bytes as a number, or "10 GiB".
pub fn size_bytes(name: &str, v: &toml::Value) -> Result<u64, String> {
    match v {
        toml::Value::Integer(n) if *n >= 0 => Ok(*n as u64),
        toml::Value::String(s) => {
            size_text(s).ok_or_else(|| format!("{name}: {s:?} is not a size"))
        }
        other => Err(format!(
            "{name}: {other} is not a size (\"10 GiB\", or bytes)"
        )),
    }
}

/// A duration as `sonde.toml` writes it: ms as a number, or "250ms", "2s".
pub fn duration_ms(name: &str, v: &toml::Value) -> Result<f64, String> {
    match v {
        // a time: 0 or more, and a number (`nan` failed every run, `inf`
        // passed every one, `-1` failed every one)
        toml::Value::Integer(n) if *n >= 0 => Ok(*n as f64),
        toml::Value::Float(f) if f.is_finite() && *f >= 0.0 => Ok(*f),
        toml::Value::Integer(_) | toml::Value::Float(_) => {
            Err(format!("{name}: {v} is not a duration (ms, 0 or more)"))
        }
        toml::Value::String(s) => {
            duration_text(s).ok_or_else(|| format!("{name}: {s:?} is not a duration"))
        }
        other => Err(format!("{name}: {other} is not a duration")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// docs/configuration.md's `sonde.toml` is one sonde reads as it says.
    #[test]
    fn the_documented_example_reads() {
        let doc = include_str!("../../../docs/configuration.md");
        let example = doc
            .split("```toml\n")
            .nth(2)
            .and_then(|b| b.split("```").next())
            .unwrap();
        let p = parse(example).unwrap();
        assert_eq!(p.file.program.name.as_deref(), Some("nightly-etl"));
        assert_eq!(p.policy, Some(Policy::NoDelete));
        assert_eq!(
            (p.file.record.name_callers, p.file.record.tls),
            (Some(true), false)
        );
        assert_eq!(p.scenarios.len(), 1);
    }

    /// 37.0: an empty `[check.findings]` (what `check --init` writes of a
    /// run with none) knew nothing and checked nothing; it knows none.
    #[test]
    fn an_empty_findings_table_knows_no_finding() {
        let empty = parse("[check]\nmax-requests = 10\n\n[check.findings]\n").unwrap();
        assert_eq!(empty.file.check.known(), Some(Default::default()));
        assert!(empty.file.check.budget().unwrap().known.is_some());
        let none = parse("[check]\nmax-requests = 10\n").unwrap();
        assert_eq!(none.file.check.known(), None);
    }

    #[test]
    fn every_table_reads_and_what_sonde_does_not_know_is_refused() {
        let p = parse(
            "[check]\nmax-requests = 10\nmax-waiting = \"2s\"\nmax-errors = 0\n\n[program]\nname = \"nightly\"\nruns = \"etl\"\n\n[record]\npolicy = \"allow\"\nname-callers = false\n\n[[scenario]]\nname = \"flaky\"\nfault = \"503 SlowDown\"\non = [\"PutObject\"]\n",
        )
        .unwrap();
        assert_eq!(p.policy, Some(Policy::Allow));
        assert_eq!(p.file.record.name_callers, Some(false));
        assert_eq!(p.file.program.name.as_deref(), Some("nightly"));
        assert_eq!(p.scenarios.len(), 1);
        // the name is for the commands that run its program, not every one
        let names = |c: &str| p.file.program.name_for(c);
        assert_eq!(names("python3 etl.py 5").as_deref(), Some("nightly"));
        assert_eq!(names("aws s3 ls"), None);
        let b = p.file.check.budget().unwrap();
        assert_eq!(
            (b.max_requests, b.max_waiting_ms, b.max_errors),
            (Some(10), Some(2000.0), Some(0))
        );
        for (text, says) in [
            ("[chek]\n", "chek"),
            ("[check]\nmax-p95 = 250\n", "max-p95"),
            ("[record]\npolicy = \"none\"\n", "one of allow"),
            ("[record]\nmode = \"allow\"\n", "mode"),
            ("[[scenarios]]\nname = \"x\"\n", "[[scenario]]"),
            (
                "[[scenario]]\nname = \"x\"\nfault = \"500\"\nwhen = 1\n",
                "when",
            ),
            ("[program]\nname = \"\"\nruns = \"etl\"\n", "an empty name"),
            ("[program]\nname = \"etl\"\n", "needs `runs`"),
            ("[program]\nruns = \"etl\"\n", "needs a `name`"),
            // room to grow: never less than none
            ("[check]\ntolerance = -5\n", "0 or more"),
            ("[check]\ntolerance = nan\n", "0 or more"),
            // words of a finding's text are no identity
            (
                "[check.findings]\n\"read again\" = \"kept\"\n",
                "not a finding's identity",
            ),
            (
                "[check.findings]\n\"obs.retried\" = \"kept\"\n",
                "obs.retried",
            ),
            // each says why it is kept
            (
                "[check.findings]\n\"obs.listed\" = \" \"\n",
                "needs its reason",
            ),
            // 38.0's `[check] expect` says where it went
            (
                "[check]\nexpect = { \"obs.listed\" = \"kept\" }\n",
                "[check] expect is now [check.findings]",
            ),
            (
                "[check]\nexpect = [\"obs.listed\"]\n",
                "is now [check.findings]",
            ),
        ] {
            let e = parse(text).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        }
        // a count is a finding known, a reason one kept on purpose
        let p = parse(
            "[check.findings]\n\"obs.listed|b/\" = 2\n\"obs.hot\" = \"read by every worker\"\n",
        )
        .unwrap();
        assert!(p.file.check.known().is_some());
        // reasons alone: said, and no other finding held
        let why = parse("[check.findings]\n\"obs.hot\" = \"read by every worker\"\n").unwrap();
        assert_eq!(why.file.check.known(), None);
        assert_eq!(p.file.check.findings.get("obs.listed|b/"), Some(&2));
        assert_eq!(
            p.file.check.expect.get("obs.hot").map(String::as_str),
            Some("read by every worker")
        );
        // a budget's durations are check's to refuse, not a run's
        let p = parse("[check]\nmax-waiting = \"soon\"\n").unwrap();
        assert!(p.file.check.budget().unwrap_err().contains("soon"));
        assert_eq!(parse("").unwrap().policy, None);
    }

    #[test]
    fn found_from_a_folder_upwards_and_not_above_the_repository() {
        let t = tempfile::tempdir().unwrap();
        let sub = t.path().join("repo/etl");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(t.path().join("repo/.git")).unwrap();
        std::fs::write(t.path().join("sonde.toml"), "[[scenario]]\n").unwrap();
        assert!(of(&sub).unwrap().is_none());
        std::fs::write(
            t.path().join("repo/sonde.toml"),
            "[record]\npolicy = \"read-only\"\n",
        )
        .unwrap();
        let p = of(&sub).unwrap().unwrap();
        assert_eq!(p.policy, Some(Policy::ReadOnly));
        assert_eq!(p.path, Some(t.path().join("repo/sonde.toml")));
    }

    #[test]
    fn durations_as_sonde_toml_writes_them() {
        assert_eq!(duration_text("250ms"), Some(250.0));
        assert_eq!(duration_text("1.5 s"), Some(1500.0));
        assert_eq!(duration_text("40"), Some(40.0));
        assert_eq!(duration_text("-1"), None);
        assert_eq!(duration_text("soon"), None);
        // past what a number holds once in ms, as a number undefined or
        // endless, or below 0: no time (34.5.1 read `max-waiting = nan`)
        assert_eq!(duration_text("1e307s"), None);
        for v in ["nan", "inf", "-1", "-0.5"] {
            let t: toml::Value =
                toml::from_str::<toml::Table>(&format!("x = {v}")).unwrap()["x"].clone();
            assert!(duration_ms("max-waiting", &t).is_err(), "{v}");
        }
        assert_eq!(
            duration_ms("max-waiting", &toml::Value::Integer(250)),
            Ok(250.0)
        );
        let p = parse("[check]\nmax-waiting = nan\n").unwrap();
        assert!(p.file.check.budget().is_err());
    }
}
