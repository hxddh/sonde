//! The engines as they are: a recording of a job of each (`tools/engines/jobs.py`) held to what is true of it
//! (`tools/engines/jobs.toml`). Those of `tests/fixtures/engines` on every change; with `SONDE_ENGINES=DIR`, those
//! there instead, as the nightly run made them with the engines' releases of `tools/engines/requirements`.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use sonde_analysis::run::RunFile;
use sonde_analysis::view::Analysis;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    #[allow(dead_code)]
    env: String,
    #[allow(dead_code)]
    #[serde(default)]
    args: Vec<String>,
    format: Option<String>,
    guard: Option<String>,
    commits: Option<usize>,
    free: Option<usize>,
    #[serde(default)]
    premises: Vec<String>,
    #[serde(default)]
    says: Vec<String>,
    #[serde(default)]
    apart: bool,
}

fn json(v: impl serde::Serialize) -> String {
    serde_json::to_value(v).unwrap().as_str().unwrap().into()
}

/// What a recording says that is not so, a line each.
fn wrong(file: &Path, job: &Job) -> Vec<String> {
    let run = match RunFile::open(file) {
        Ok(r) => r,
        Err(e) => return vec![format!("not read: {e}")],
    };
    let mut out = Vec::new();
    let a = Analysis::of(&run, &Default::default());
    if run.header.program_exit != Some(0) {
        out.push(format!("its exit: {:?}", run.header.program_exit));
    }
    let titles: Vec<String> = a.episodes.iter().map(|e| e.title()).collect();
    for t in &titles {
        if t.contains("no commit") || t.contains("not said here") {
            out.push(format!("said of a job that committed all it wrote: {t}"));
        }
    }
    for s in &job.says {
        if !titles.iter().any(|t| t.contains(s.as_str())) {
            out.push(format!("no operation says {s:?}: {titles:#?}"));
        }
    }
    for o in a.observations.iter().filter(|o| o.level == "warn") {
        out.push(format!("warned of: {}", o.text));
    }
    if job.apart {
        let named: std::collections::BTreeSet<String> = (run.records.iter())
            .filter(|r| {
                let agent = r
                    .request_headers()
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case("user-agent"));
                !agent.is_some_and(|h| h.value.contains("Botocore"))
            })
            .filter_map(sonde_proxy::callers::caller)
            .filter(|c| !c.contains(" sh"))
            .collect();
        if !named.is_empty() {
            out.push(format!("sent by lines that sent nothing: {named:?}"));
        }
        for o in a.observations.iter().filter(|o| o.saves_requests > 0) {
            out.push(format!("a saving no one can make: {}", o.text));
        }
    }
    if let Some(f) = &job.format
        && !a
            .episodes
            .iter()
            .any(|e| e.format.is_some_and(|g| g.name() == f))
    {
        out.push(format!("no operation is {f}'s: {titles:#?}"));
    }
    let tables = (a.why.publishing.as_ref()).map_or(&[][..], |p| &p.tables);
    match (&job.guard, tables) {
        (None, []) => {}
        (Some(g), [t, ..]) => {
            if json(t.guard) != *g {
                out.push(format!(
                    "its guard is {}, not {g}: {}",
                    json(t.guard),
                    t.text
                ));
            }
            if job.commits.is_some_and(|n| n != t.commits) {
                out.push(format!(
                    "{} commits, not {:?}: {:?}",
                    t.commits, job.commits, t.versions
                ));
            }
            if job.free.is_some_and(|n| n != t.free) {
                out.push(format!(
                    "{} with nothing to hold them, not {:?}: {:?}",
                    t.free, job.free, t.versions
                ));
            }
            if Some(t.format.name()) != job.format.as_deref() {
                out.push(format!("its table is {}'s", t.format.name()));
            }
        }
        (g, t) => out.push(format!("a guard {g:?}, and tables {t:?}")),
    }
    let mut premises: Vec<String> = (a.why.premises.as_ref())
        .map(|p| p.premises.iter().map(|x| json(x.kind)).collect())
        .unwrap_or_default();
    premises.dedup();
    if premises != job.premises {
        out.push(format!("it rests on {premises:?}, not {:?}", job.premises));
    }
    out
}

#[test]
fn each_engine_is_read_as_it_is() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let jobs = std::fs::read_to_string(here.join("../../tools/engines/jobs.toml")).unwrap();
    let jobs: std::collections::BTreeMap<String, Job> = toml::from_str(&jobs).unwrap();
    let folder = std::env::var_os("SONDE_ENGINES")
        .map_or_else(|| here.join("tests/fixtures/engines"), PathBuf::from);
    let mut out = String::new();
    for (name, job) in &jobs {
        for w in wrong(&folder.join(format!("{name}.sonde")), job) {
            out.push_str(&format!("{name}: {w}\n"));
        }
    }
    assert!(out.is_empty(), "{out}");
}
