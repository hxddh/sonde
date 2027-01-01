//! `sonde check`: a run held to a budget and a baseline.

use sonde_analysis::program::{money_text, ms_text};
use sonde_proxy::callers::code_place;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use sonde_analysis::project::Project;
use sonde_analysis::run::{RunFile, RunHeader};
use sonde_analysis::view::Analysis;
use sonde_core::Sonde;

use crate::output;

use super::record::*;

#[derive(Args)]
pub struct CheckArgs {
    /// The run to check (default: the newest run of
    /// sonde.toml's program, else the newest recorded in this folder; said
    /// on stderr).
    file: Option<PathBuf>,
    /// A run to hold it to: its requests, waiting, cost and errors with
    /// sonde.toml's `tolerance` of room (10%), and no warning it did not
    /// have. `auto` is the
    /// baseline set for the run's program (in the app, or with --set-baseline);
    /// `none`, no baseline (sonde.toml's left out).
    #[arg(long)]
    baseline: Option<String>,
    /// Make this run its program's baseline, for later `--baseline auto` (and the app).
    #[arg(long)]
    set_baseline: bool,
    /// The project's budget file (default: `sonde.toml` here or in a folder
    /// above): its `[check]` is the budget (`max-requests`, `max-waiting`,
    /// `max-errors`, `max-transfer`), the `tolerance` over the baseline and
    /// the baseline `--baseline` leaves out.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Write `sonde.toml` here (or at --config) with a `[check]` that this
    /// run passes: the program's baseline (this run, when it has none yet)
    /// with 10% of room (`tolerance`), and its findings known
    /// (`[check.findings]`); a run of no program, its requests and errors
    /// as a budget. Refused when
    /// the file is there. Trials are not written: `sonde run --trial` tries
    /// the program, and a `[[scenario]]` is the project's own to add.
    #[arg(long)]
    init: bool,
    /// The format written: text, json, markdown (a pull request's comment) or github (annotations).
    #[arg(
        long,
        short = 'f',
        value_enum,
        default_value_t,
        hide_possible_values = true
    )]
    format: Format,
}

/// What `check` writes: text and JSON, as every command, and for CI a pull
/// request's comment and GitHub Actions annotations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Default)]
pub enum Format {
    #[default]
    Text,
    Json,
    /// A pull request's comment.
    Markdown,
    /// GitHub Actions annotations: on the run's summary and, where a finding
    /// names its code, on that line of the diff.
    Github,
}

/// A run as `check` reads it: its figures, profile, findings and header,
/// and the run as `show --since` holds it when it is compared.
type Checked = (
    sonde_analysis::program::RunPoint,
    sonde_analysis::profile::Profile,
    Vec<sonde_analysis::episode::Observation>,
    RunHeader,
    Option<sonde_analysis::profile::Run>,
);

/// The text table's rows, a figure held to the same limit by the budget
/// and the baseline said once, from both (`budget, baseline`): `check
/// --init` writes `max-requests` as the baseline's with its room, and 38.0
/// printed `requests 40 ≤ 44` twice. JSON keeps a row each.
fn one_row_a_figure(rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    for r in rows {
        let same = |o: &Vec<String>| o[..4] == r[..4] && o[5] == r[5];
        match out.iter_mut().find(|o| same(o)) {
            Some(o) => o[4] = format!("{}, {}", o[4], r[4]),
            None => out.push(r),
        }
    }
    out
}

/// What the project a run is of keeps on purpose (`[check.findings]` reasons, each
/// with why): the sonde.toml of the folder the run ran in (else this one),
/// when the run is that project's ([`sonde_analysis::project::holds`]). A sonde.toml that
/// cannot be read keeps nothing here, said once on stderr (`run` and
/// `check` refuse it).
pub(super) fn expect_of(h: &RunHeader) -> std::collections::BTreeMap<String, String> {
    let here = std::env::current_dir().ok();
    let from = h
        .cwd
        .as_deref()
        .and_then(|d| sonde_analysis::code::local_dir(std::path::Path::new(d)))
        .or(here.clone());
    if let Some(Err(e)) = from
        .as_deref()
        .and_then(sonde_analysis::project::find)
        .map(|f| sonde_analysis::project::read(&f))
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            eprintln!(
                "sonde: {} (its [check.findings] is not read)",
                e.lines().next().unwrap_or_default()
            )
        });
        return Default::default();
    }
    sonde_analysis::project::of_run(h, here)
        .map(|p| p.file.check.expect)
        .unwrap_or_default()
}

use sonde_analysis::program::Held;

/// `sonde check --init`: a `sonde.toml` whose `[check]` this run passes,
/// with room to grow, and its findings known (`[check.findings]`: a new
/// one, or more of one, fails); and the CI step that holds every run to
/// it, with the program's own command.
fn init_project(
    a: &CheckArgs,
    runs: &Path,
    checked: &Checked,
    base: Option<&Checked>,
    held_to: Held,
) -> anyhow::Result<i32> {
    let (run, findings, header) = (&checked.0, &checked.2[..], &checked.3);
    let path = a
        .config
        .clone()
        .unwrap_or_else(|| PathBuf::from("sonde.toml"));
    if path.exists() {
        return Err(super::usage_hint(
            format!(
                "{} exists: edit its [check], or remove it first",
                path.display()
            ),
            format!(
                "edit {}'s [check]; or --config OTHER.toml writes another",
                path.display()
            ),
        ));
    }
    let tolerance = sonde_analysis::program::DEFAULT_TOLERANCE * 100.0;
    // one text with the app's "Write sonde.toml…" (History)
    let init = sonde_analysis::program::init_file(
        run,
        base.map(|b| &b.0),
        findings,
        header,
        tolerance,
        held_to,
    );
    // what `check` will say of this run against the file: a program's
    // baseline set before may be below it
    let over = over_baseline(checked, base, &init.text, tolerance);
    let (max_requests, max_errors, known, wrong) =
        (init.max_requests, init.max_errors, init.known, init.wrong);
    std::fs::write(&path, &init.text)?;
    // the program's own command, and the store it ran against as the run
    // said it (`-e NAME`, `--url URL`): nothing to fill in
    let command = header
        .command
        .clone()
        .unwrap_or_else(|| "<your command>".into());
    let run_args = super::record::store_args(header);
    let uses = action_line();
    // what a committed file may hold: a variable set to a secret read from
    // the repository's secrets, any other secret hidden (`…`); of the
    // command as typed, when recorded here
    let ci = sonde_analysis::program::ci_command_of(runs, header);
    if a.format == Format::Json {
        let mut doc = serde_json::json!({
            "wrote": path.to_string_lossy(),
            "maxRequests": max_requests,
            "maxErrors": max_errors,
            "findings": known,
            "command": ci.run,
            "uses": uses,
        });
        if !ci.secrets.is_empty() {
            doc["secrets"] = ci.secrets.clone().into();
        }
        if ci.hidden {
            doc["hidden"] = true.into();
        }
        if let Some(r) = &run_args {
            doc["runArgs"] = r.clone().into();
        }
        if !wrong.is_empty() {
            doc["notKnown"] = wrong.iter().map(|(id, _)| id.clone()).collect();
        }
        if !over.is_empty() {
            doc["overBaseline"] = over.clone().into();
        }
        output::print_json(&doc);
        return Ok(0);
    }
    eprintln!(
        "wrote {}: a [check] {} ({}, {} of room{}) and its {} known",
        path.display(),
        if wrong.is_empty() && over.is_empty() {
            "this run passes"
        } else {
            "this run fails"
        },
        output::count(run.requests, "request"),
        format_args!("{tolerance}%"),
        match held_to {
            Held::Set => ", this run the program's baseline",
            Held::Baseline => ", against the program's baseline",
            Held::Budget => "",
        },
        output::count(known.len(), "finding"),
    );
    if !over.is_empty() {
        eprintln!(
            "  over its baseline ({}): `sonde check` says `over its baseline` until a run is within it (`--set-baseline` makes another run the baseline)",
            over.join(", ")
        );
    }
    for (_, text) in &wrong {
        eprintln!("  not known, a fault to fix (the check fails until it is): {text}");
    }
    // production's logs: the loop is the next import, not a run
    if let Some(src) = command.strip_prefix(sonde_analysis::program::LOGS_OF) {
        let store = run_args
            .as_deref()
            .map(|a| format!(" {a}"))
            .unwrap_or_default();
        eprintln!(
            "After a change has shipped: `sonde import {src}{store}` reads what arrived since, then `sonde check` holds it to this file."
        );
        return Ok(0);
    }
    eprintln!("  no trials: `sonde run --trial` tries the program under faults");
    let mut step = vec![
        String::new(),
        "In GitHub Actions, the sonde action records the program, checks it against".into(),
        "the base branch's run and keeps one comment on the pull request (docs/ci.md):".into(),
        String::new(),
    ];
    step.extend(
        sonde_analysis::program::ci_step(&uses, &ci, run_args.as_deref())
            .into_iter()
            .map(|l| format!("      {l}")),
    );
    step.push(String::new());
    eprintln!("{}", step.join("\n"));
    if !ci.secrets.is_empty() {
        eprintln!(
            "  env: reads {} from the repository's secrets: add {} there (Settings > Secrets and variables > Actions)",
            ci.secrets.join(", "),
            if ci.secrets.len() == 1 { "it" } else { "them" },
        );
    }
    if ci.hidden {
        eprintln!(
            "  the command held a secret, hidden as `…`: replace each `…` in run: with $NAME and add NAME: ${{{{ secrets.NAME }}}} under env: (a secret written into run: is kept in the run sonde uploads)"
        );
    }
    let store = run_args.map(|r| format!("{r} ")).unwrap_or_default();
    eprintln!(
        "Elsewhere: `sonde run {store}-- {}`, then `sonde check -f markdown`.",
        sonde_analysis::program::scrub_command(&command)
    );
    Ok(0)
}

/// What of the run is over its program's baseline (`requests`, `waiting`,
/// `cost`, `errors`, `warnings`: one it did not have) as `check` will hold
/// it to the `[check]` of `text`: none when it is within it, or has no
/// baseline set before.
fn over_baseline(run: &Checked, base: Option<&Checked>, text: &str, tolerance: f64) -> Vec<String> {
    let Some(base) = base else {
        return Vec::new();
    };
    let known = sonde_analysis::project::parse(text)
        .ok()
        .and_then(|p| p.file.check.known());
    let budget = sonde_analysis::program::Budget {
        tolerance: Some(tolerance / 100.0),
        known,
        ..Default::default()
    }
    .timed_by(&run.3, Some(&base.3));
    let c = sonde_analysis::program::check(
        (&run.0, &[][..], &run.1, &run.2),
        Some((&base.0, &[][..], &base.1, &base.2[..])),
        &budget,
    );
    let mut over: Vec<String> = c
        .verdicts
        .iter()
        .filter(|v| !v.ok && v.against == "baseline")
        .map(|v| v.what.to_string())
        .collect();
    if !c.new_warnings.is_empty() {
        over.push("warnings".into());
    }
    over
}

/// Makes `file` the baseline of program `key` in the runs folder `dir`: a
/// run of the folder by its name, one written elsewhere (-o) by its whole
/// path, listed with the folder's.
fn make_baseline(dir: &Path, file: &Path, key: &str) -> anyhow::Result<()> {
    // a run cut short is no baseline: what it did not get to would read as fixed
    if sonde_analysis::fixloop::all_failed(file) {
        return Err(super::usage_hint(
            format!(
                "{}: every request failed, so it is no baseline",
                file.display()
            ),
            "fix what the store said (`sonde show RUN`), record the program again, then set that run",
        ));
    }
    if sonde_analysis::fixloop::incomplete(file) {
        return Err(super::usage_hint(
            format!(
                "{} is {}: it is no baseline",
                file.display(),
                sonde_analysis::fixloop::INCOMPLETE
            ),
            "record the program again (`sonde run -- <command>`), then set that run",
        ));
    }
    // compared whole: `x.sonde` given from inside the directory has an empty parent
    let parent = std::path::absolute(file)
        .ok()
        .and_then(|f| f.parent().and_then(|p| p.canonicalize().ok()));
    let name = file.file_name().unwrap_or_default();
    let name = match parent {
        Some(p) if Some(&p) != dir.canonicalize().ok().as_ref() => {
            sonde_analysis::index::note_elsewhere(dir, file);
            p.join(name).to_string_lossy().into_owned()
        }
        _ => name.to_string_lossy().into_owned(),
    };
    sonde_analysis::program::set_baseline(dir, key, Some(&name))?;
    Ok(())
}

/// The action at this sonde's major version (`hxddh/sonde@v20` for 20.x),
/// the tag each release moves: the workflow step's `uses`.
fn action_line() -> String {
    let major = env!("CARGO_PKG_VERSION")
        .split('.')
        .next()
        .unwrap_or_default();
    format!("hxddh/sonde@v{major}")
}

/// The runs of `key` up to `upto` (oldest first, 30 at most) of its folder
/// and store, each with the commit it recorded: what
/// [`sonde_analysis::program::since`] walks.
fn program_runs(
    s: &Sonde,
    key: &str,
    upto: (&Path, &RunHeader, &sonde_analysis::program::RunPoint),
) -> Vec<(
    sonde_analysis::program::RunPoint,
    Option<sonde_analysis::run::GitStamp>,
)> {
    let (upto, upto_header, upto_point) = upto;
    let mut found =
        sonde_analysis::program::runs_upto(&s.paths().runs(), key, upto, upto_header.created);
    // the run checked is the newest, wherever its file is: its own point
    found.pop();
    // an earlier run's figures are kept in its folder's index once
    // reckoned: thirty runs are thirty entries, not thirty runs read whole
    // of the same folder and store as the run checked, as the run before is
    // (D-594): another checkout's run of a program of that name, or one on
    // another store, is no step of this one's (40.0: "over the baseline
    // since" named them)
    let mut runs: Vec<_> = found
        .iter()
        .filter_map(|p| {
            let h = sonde_analysis::run::read_header(p)?;
            let alike =
                sonde_analysis::fixloop::same_folder(upto_header.cwd.as_deref(), h.cwd.as_deref())
                    && h.endpoint == upto_header.endpoint;
            if !alike {
                return None;
            }
            let endpoint = h.endpoint;
            let (counted, figures) =
                sonde_analysis::summary::figures(p, &request_prices_for(s, &endpoint))?;
            Some((figures.point, counted.git))
        })
        .collect();
    runs.push((upto_point.clone(), upto_header.git.clone()));
    runs
}

/// [`sonde_analysis::program::Since`] in a line: "over the baseline since
/// a1b2c3d, 2 runs ago; within at 9f8e7d6", or "the run before, at
/// 9f8e7d6, was within it" when this run is the first past it. None when
/// this run is the only one known: the verdict says it all.
fn since_line(s: &sonde_analysis::program::Since) -> Option<String> {
    let short = |g: &Option<sonde_analysis::run::GitStamp>, path: &str| match g {
        Some(g) => format!(
            "{}{}",
            &g.commit[..g.commit.len().min(7)],
            if g.dirty { " (with changes)" } else { "" }
        ),
        None => Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let within = s
        .last_within
        .as_ref()
        .map(|good| short(&s.last_within_commit, good));
    if s.runs_ago == 0 {
        return within.map(|w| format!("the run before, at {w}, was within it"));
    }
    let mut t = format!(
        "over the baseline since {}, {} ago",
        short(&s.first_past_commit, &s.first_past),
        output::count(s.runs_ago, "run")
    );
    if let Some(w) = within {
        t.push_str(&format!("; within at {w}"));
    }
    Some(t)
}

/// A code place's file as the repository has it: the program ran in `cwd`
/// (perhaps a folder of the repository), annotations name files from its root.
/// A folder that is not this machine's ([`sonde_analysis::code::local_dir`])
/// is not looked into: git is not run there, and the place stays as written.
fn repo_path(cwd: Option<&str>, file: &str) -> String {
    let Some(cwd) = cwd
        .and_then(|d| sonde_analysis::code::local_dir(Path::new(d)))
        .filter(|_| sonde_analysis::code::local_file(file))
    else {
        return file.to_string();
    };
    let full = cwd.join(file);
    let root = std::process::Command::new("git")
        .arg("-C")
        .arg(&cwd)
        .args(["-c", "core.fsmonitor=false", "rev-parse", "--show-toplevel"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .or_else(|| std::env::var_os("GITHUB_WORKSPACE").map(PathBuf::from));
    root.and_then(|r| {
        let r = r.canonicalize().unwrap_or(r);
        let f = full.canonicalize().unwrap_or(full.clone());
        f.strip_prefix(&r)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    })
    .unwrap_or_else(|| file.to_string())
}

/// A workflow command's message: `%`, CR and LF escaped.
fn gh_escape(t: &str) -> String {
    t.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// A workflow command's property value: `:` and `,` escaped too.
fn gh_property(t: &str) -> String {
    gh_escape(t).replace(':', "%3A").replace(',', "%2C")
}

/// A URL as it may be printed: without its query, which may be a presigned
/// URL's signature, and without the user and password of its authority.
pub(super) fn url_shown(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or(url);
    if let Some((scheme, rest)) = url.split_once("://") {
        let end = rest.find('/').unwrap_or(rest.len());
        if let Some(at) = rest[..end].rfind('@') {
            return format!("{scheme}://{}", &rest[at + 1..]);
        }
    }
    url.to_string()
}

/// A baseline at an https URL (a CI artifact, a presigned URL), fetched to a
/// temporary file: in a minute at most, and 1 GiB at most.
pub(super) async fn fetch_baseline(url: &str) -> anyhow::Result<tempfile::TempPath> {
    const MAX: u64 = 1 << 30;
    let shown = url_shown(url);
    if !url.starts_with("https://") {
        return Err(super::usage_hint(
            format!("baseline {shown}: only https URLs are fetched"),
            "--baseline https://…, or download it and give its path",
        ));
    }
    let client = s3raw::http_client()
        .timeout(std::time::Duration::from_secs(60))
        // a redirect keeps to https
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.url().scheme() == "https" && a.previous().len() < 10 {
                a.follow()
            } else {
                a.stop()
            }
        }))
        .build()?;
    let fail = |e: reqwest::Error| anyhow::anyhow!("baseline {shown}: {}", e.without_url());
    let mut resp = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(fail)?;
    if resp.content_length().is_some_and(|n| n > MAX) {
        anyhow::bail!("baseline {shown}: larger than 1 GiB");
    }
    let mut f = tempfile::Builder::new().suffix(".sonde").tempfile()?;
    let mut got = 0u64;
    while let Some(chunk) = resp.chunk().await.map_err(fail)? {
        got += chunk.len() as u64;
        if got > MAX {
            anyhow::bail!("baseline {shown}: larger than 1 GiB");
        }
        std::io::Write::write_all(&mut f, &chunk)?;
    }
    Ok(f.into_temp_path())
}

pub async fn check(s: &Arc<Sonde>, a: &CheckArgs) -> anyhow::Result<i32> {
    use sonde_analysis::program::{Budget, check, run_point};
    // --init writes the [check] from the run: a limit or a baseline given
    // with it would not be in the file, and `check` would hold the next run
    // to another than the one said
    if a.init {
        let given: Vec<&str> = [
            (a.baseline.is_some(), "--baseline"),
            (a.set_baseline, "--set-baseline"),
        ]
        .into_iter()
        .filter_map(|(on, flag)| on.then_some(flag))
        .collect();
        if !given.is_empty() {
            return Err(super::usage_hint(
                format!(
                    "--init writes the [check] from the run, not {}: edit the file it writes",
                    given.join(", ")
                ),
                format!("`sonde check RUN --init` without {}", given.join(", ")),
            ));
        }
    }
    // the project's budget, which the flags override
    // --init writes the file: there is none to read yet; --set-baseline
    // checks nothing (the file names the program, when no run is named)
    let loaded = if a.init || (a.set_baseline && a.file.is_some()) {
        Project::default()
    } else {
        load_project(a.config.as_ref())?
    };
    let project_path = loaded.path.clone();
    let project_name = loaded
        .file
        .program
        .name
        .clone()
        .filter(|n| !n.trim().is_empty());
    let file = match &a.file {
        Some(f) => super::runs::resolve(s, f),
        None => {
            // (`--init` writes the folder's program's step: never the tour's)
            let (file, why) = super::record::which_run_of(s, project_name.as_deref(), !a.init)?;
            // (the run is named first in what check writes: its path, not again)
            eprintln!("checking {why}");
            file
        }
    };
    // another program's run is not held to the sonde.toml found here (one
    // given with --config is the one asked for)
    let mut project = loaded.file.check;
    if a.config.is_none()
        && let Some(toml) = &project_path
        && let Some(h) = sonde_analysis::run::read_header(&file)
        && !sonde_analysis::project::holds(&h, toml, project_name.as_deref())
    {
        let whose = match &project_name {
            Some(n) => format!("not of program \"{n}\" ({})", toml.display()),
            None => format!("recorded outside the folder of {}", toml.display()),
        };
        eprintln!(
            "note: the run is of `{}`, {whose}: its [check] is not applied",
            sonde_analysis::program::key_of(&h)
                .as_deref()
                .unwrap_or("no command"),
        );
        project = Default::default();
    }
    // a path in sonde.toml is the project's: relative to the file, not to
    // the folder `sonde check` runs in
    let project_baseline = project.baseline.clone().map(|b| {
        let path_like = b != "auto" && !b.starts_with("https://") && !b.starts_with("http://");
        match project_path.as_ref().and_then(|p| p.parent()) {
            Some(dir)
                if path_like
                    && Path::new(&b).is_relative()
                    && !dir.as_os_str().is_empty()
                    && dir.join(&b).exists() =>
            {
                dir.join(&b).to_string_lossy().into_owned()
            }
            _ => b,
        }
    });
    // `none`: no baseline, whatever sonde.toml says
    let baseline_arg = a
        .baseline
        .clone()
        .or(project_baseline)
        .filter(|b| b != "none");
    let mut fetched: Option<tempfile::TempPath> = None;
    // (--set-baseline sets this run: no other is fetched)
    if let Some(u) = baseline_arg
        .as_deref()
        .filter(|_| !a.set_baseline && !a.init)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
    {
        fetched = Some(fetch_baseline(u).await?);
    }
    // against a baseline its findings are said as `run` and `show --since`
    // say them: at any threshold too (less, not fixed)
    let traced = baseline_arg.is_some() && matches!(a.format, Format::Markdown | Format::Json);
    // read once, for what it amounts to: its figures, its findings, its header
    let read = |p: &PathBuf| -> anyhow::Result<Checked> {
        let opened = super::runs::read(p, sonde_analysis::run::Keep::Analysis)?;
        let Analysis {
            profile: pr,
            observations: ob,
            episodes,
            ..
        } = Analysis::of(&opened, &request_prices_for(s, &opened.header.endpoint));
        let mut point = run_point(
            &p.to_string_lossy(),
            &opened.header.created.to_rfc3339(),
            &opened.records,
            &pr,
            &ob,
        );
        // its time the program's, from its first request to its exit, where
        // sonde ran it: as `show`'s `since.change.wallMs` (37.0: the
        // requests' span here)
        if let Some(ms) = sonde_analysis::run::compared_ms(&opened.header, &opened.records) {
            point.wall_ms = ms;
        }
        let run = traced.then(|| {
            sonde_analysis::profile::Run::of_run(
                &opened.header,
                &opened.records,
                &episodes,
                pr.clone(),
                ob.clone(),
            )
        });
        // (its records are let go here: two runs are never held at once)
        Ok((point, pr, ob, opened.header, run))
    };
    let no_run = |f: &Path| super::runs::no_such_run(s, f);
    if !file.exists() {
        return Err(no_run(&file));
    }
    let mut run = read(&file)?;
    // what the project keeps on purpose, each finding with why
    sonde_analysis::program::mark_expected(&mut run.2, &project.expect);
    let header = run.3.clone();
    let program = sonde_analysis::program::key_of(&header);
    let dir = s.paths().runs();
    // the program failed: as the run's folder kept it when the program ended
    let failed = sonde_analysis::fixloop::failed(&file);
    // a run that failed holds nothing to: what it did not get to is not there
    if let Some(x) = failed.filter(|_| a.init || a.set_baseline) {
        return Err(super::usage_hint(
            format!(
                "the run failed (exit {x}): it is no {}; record one that succeeds",
                if a.init {
                    "budget's source"
                } else {
                    "baseline"
                }
            ),
            "fix the program, then `sonde run -- <command>` records a run that succeeds",
        ));
    }
    // a run cut short is no budget's source, as it is no baseline: what it
    // did not get to would be over the limits written of it, and `check`
    // passes it none (40.0: written, and the file's promise false)
    if a.init && sonde_analysis::fixloop::incomplete(&file) {
        return Err(super::usage_hint(
            format!(
                "{} is {}: it is no budget's source; what it did not get to would be over the limits written of it",
                file.display(),
                sonde_analysis::fixloop::INCOMPLETE
            ),
            "record the program again (`sonde run -- <command>`), then `sonde check RUN --init` of that run",
        ));
    }
    // a run whose every request failed is no budget's source either (41.0)
    if a.init && sonde_analysis::fixloop::all_failed(&file) {
        return Err(super::usage_hint(
            format!(
                "{}: every request failed, so it is no budget's source",
                file.display()
            ),
            "fix what the store said (`sonde show RUN`), record the program again, then `sonde check RUN --init` of that run",
        ));
    }
    // a run that sent nothing is no program's figures to hold another to
    if run.0.requests == 0 && (a.init || a.set_baseline) {
        return Err(super::usage_hint(
            format!(
                "{}: the run recorded no request, so it is no {}. {}",
                sonde_analysis::program::NOTHING_REACHED,
                if a.init {
                    "budget's source"
                } else {
                    "baseline"
                },
                NOT_THROUGH_SONDE
            ),
            "point the program's S3 client at sonde's endpoint (AWS_ENDPOINT_URL: `sonde run` says how), then record it again",
        ));
    }
    if a.init {
        // a file imported is no program's run: no next file is held to
        // what is written from it (the logs where they are delivered are)
        // (a run of no command, a proxy left listening, is the program `proxy`'s)
        if header.command.is_some() && sonde_analysis::program::key_of(&header).is_none() {
            return Err(super::usage_hint(
                format!(
                    "this run is no program's ({}): a sonde.toml made of it would hold no later run. To check production each day, import its logs where they are delivered (`sonde import s3://BUCKET/PREFIX -e E`): each import is a run of program `logs of s3://…`, and `check --init` on one holds the next",
                    header.command.as_deref().unwrap_or("no command")
                ),
                "`sonde import s3://BUCKET/PREFIX -e E`, then `sonde check --init` on that import; or `sonde run -- <command>` records the program",
            ));
        }
        // the tour's job is sonde's own, played in sonde: no step runs it
        if sonde_core::tour::is_tour(header.command.as_deref()) {
            return Err(super::usage_hint(
                "this run is the tour's (sonde's own job): a sonde.toml made of it would hold your program to it. Record your program first: `sonde run -- <command>` (`-e demo` for the built-in store), then `sonde check --init`",
                "`sonde run -e demo -o run.sonde -- <command>`, then `sonde check run.sonde --init`",
            ));
        }
        // the program's baseline, this run when it has none yet
        let set = program
            .as_ref()
            .and_then(|k| {
                sonde_analysis::program::baselines(&dir)
                    .get(k)
                    .map(|n| dir.join(n))
            })
            .filter(|p| p.is_file() && !sonde_analysis::fixloop::incomplete(p));
        let held = match (&program, &set) {
            (None, _) => Held::Budget,
            (Some(_), Some(_)) => Held::Baseline,
            (Some(_), None) => Held::Set,
        };
        // the baseline's figures: what a later run is held to
        let base = set.as_ref().map(read).transpose()?;
        let code = init_project(a, &dir, &run, base.as_ref(), held)?;
        // the program's baseline, this run when it has none yet (once the file is written)
        if code == 0
            && held == Held::Set
            && let Some(key) = &program
        {
            make_baseline(&dir, &file, key)?;
        }
        return Ok(code);
    }
    if a.set_baseline {
        let Some(key) = &program else {
            return Err(super::usage_hint(
                "this run has no command, so it is no program's baseline",
                "`sonde run -- <command>` records a program's run; `--baseline FILE` holds a run to this one",
            ));
        };
        make_baseline(&dir, &file, key)?;
        // what was set, once: a run checked against itself says nothing more
        eprintln!("baseline for `{key}`: {}", file.display());
        return Ok(0);
    }
    let mut no_baseline: Option<String> = None;
    // a baseline set for this program is its own, whatever it ran as then
    // (a run of before it had a name)
    let by_program = baseline_arg.as_deref() == Some("auto") && fetched.is_none();
    let base_path = match baseline_arg.as_deref() {
        None => None,
        Some(_) if fetched.is_some() => fetched.as_ref().map(|p| p.to_path_buf()),
        Some("auto") => {
            let all = sonde_analysis::program::baselines(&dir);
            // (never one cut short: 39.0)
            let found = program.as_ref().and_then(|k| {
                all.get(k)
                    .map(|n| dir.join(n))
                    .filter(|p| p.is_file() && !sonde_analysis::fixloop::incomplete(p))
            });
            if found.is_none() {
                // no baseline yet is not a mistake: a first run in CI has
                // none. The budget is checked, and this is said
                no_baseline = Some(no_baseline_text(program.as_deref()));
            }
            found
        }
        Some(p) => {
            let found = super::runs::resolve(s, &PathBuf::from(p));
            if !found.is_file() {
                return Err(no_run(&found));
            }
            Some(found)
        }
    };
    // a run cut short is held to nothing: what it did not get to would read
    // as fixed (`auto` passes over one; one named is refused)
    if let Some(p) = base_path
        .as_deref()
        .filter(|p| sonde_analysis::fixloop::incomplete(p))
    {
        return Err(super::usage_hint(
            format!(
                "the baseline {} is {}: no run is compared with it",
                p.display(),
                sonde_analysis::fixloop::INCOMPLETE
            ),
            "give a run that ended whole (`sonde runs` lists them), or `--baseline auto`",
        ));
    }
    // the baseline: its figures and its findings
    let base = base_path.as_ref().map(read).transpose()?;
    let base_program = match &base {
        Some(_) if by_program => program.clone(),
        Some(b) => sonde_analysis::program::key_of(&b.3),
        None => None,
    };
    if let Some(b) = &base {
        let bp = sonde_analysis::program::key_of(&b.3);
        if !by_program && bp != program {
            eprintln!(
                "note: the baseline ran `{}`, this run `{}`",
                bp.as_deref().unwrap_or("no command"),
                program.as_deref().unwrap_or("no command")
            );
        }
    }
    // a mistake in sonde.toml names the file it is in
    let in_project = |e: String| match &project_path {
        Some(p) => super::usage(format!("{}: {e}", p.display())),
        None => super::usage(e),
    };
    // the built-in demo store's times are not meaningful (`run --demo`
    // says so): no row holds a demo run's waiting, nor a run's against a
    // demo baseline
    let budget = Budget {
        max_requests: project.max_requests,
        max_waiting_ms: project.max_waiting_ms().map_err(in_project)?,
        max_errors: project.max_errors,
        max_transfer: project.max_transfer_bytes().map_err(in_project)?,
        tolerance: base
            .as_ref()
            .map(|_| project.tolerance.unwrap_or(10.0) / 100.0),
        known: project.known(),
        ..Default::default()
    }
    .timed_by(&header, base.as_ref().map(|b| &b.3));
    let untimed = budget.untimed;
    if untimed && budget.max_waiting_ms.is_some() {
        eprintln!(
            "note: {}: its times are not meaningful, so max-waiting is not checked",
            if header.whole_seconds {
                "an imported log, to the second"
            } else {
                "a run on the built-in demo store (-e demo)"
            }
        );
    }
    if budget.demo_run && run.2.iter().any(sonde_analysis::program::by_time_alone) {
        eprintln!(
            "note: a run on the built-in demo store (-e demo): requests one after another are found by their times, so that finding is not held"
        );
    }
    // (a run is held by its figures and its findings: `check` reads no
    // record of it, nor of its baseline)
    let mut c = check(
        (&run.0, &[][..], &run.1, &run.2),
        base.as_ref().map(|b| (&b.0, &[][..], &b.1, &b.2[..])),
        &budget,
    );
    // a run that did not end whole ([`sonde_analysis::fixloop::incomplete`])
    let incomplete = sonde_analysis::fixloop::incomplete(&file);
    // a run that failed or sent nothing has its findings gone for that
    // reason: no tightening is made of it, nor of one cut short (what it
    // did not get to)
    if failed.is_some() || c.empty || incomplete {
        c.loose.clear();
    }
    // a known finding gone reads as its program kept it: kept where `show`
    // keeps it (the runs folder for a run written with `-o` and listed there)
    if let Some(kept) = program.as_ref().and_then(|p| {
        sonde_analysis::fixloop::read(&super::fixloop::history_of(s, &file)).remove(p)
    }) {
        sonde_analysis::program::kept_texts(&mut c.loose, &kept.findings);
    }
    // what the run's last trial found: a program that broke fails the
    // check, with a budget or without one
    use sonde_analysis::program::{run_closing, run_passed};
    // each scenario with what it was before ("broke on 12 Nov, survived since")
    let trials = sonde_analysis::trial::load_with_history(&file, program.as_deref());
    // what did not survive is among the run's findings, as `show` says them
    // (held to the trial's verdict, not to `[check.findings]`)
    run.2.extend(sonde_analysis::trial::findings(&trials));
    // `c.passed` is of its rows; the whole check also fails on a trial that
    // broke, and on a program that failed
    let passed = run_passed(&c, &trials, failed);
    let closing = match &no_baseline {
        // said in every format: the rows held to a baseline are not there
        Some(_) => {
            format!("{} (no baseline yet)", run_closing(&c, &trials, failed))
        }
        _ => run_closing(&c, &trials, failed),
    };
    // a run that did not end whole passes nothing: what it did not get to
    // would read as within its limits. Unclear (5), as its verdict is (39.0)
    // nor does a run whose every request failed, or one held to such a
    // baseline: nothing in it says what the program does (41.0)
    let all_failed = sonde_analysis::fixloop::all_failed(&file)
        || base_path
            .as_deref()
            .is_some_and(sonde_analysis::fixloop::all_failed);
    let unclear = passed && (incomplete || all_failed);
    let (passed, closing) = if unclear && !incomplete {
        (
            false,
            "unclear: every request failed (the run or its baseline); fix what the store said, then record the program again".to_string(),
        )
    } else if unclear {
        (false, sonde_analysis::program::unclear_closing())
    } else {
        (passed, closing)
    };
    let code = if passed {
        0
    } else if unclear {
        5
    } else {
        1
    };
    // nothing reached sonde: said on stderr in every format, the verdict says it too
    if c.empty {
        eprintln!(
            "{}: the run recorded no request. {}",
            sonde_analysis::program::NOTHING_REACHED,
            NOT_THROUGH_SONDE
        );
    }
    // nothing to hold the run to is a mistake in the command, in every
    // format; a program that failed is held to its exit
    if c.verdicts.is_empty() && trials.is_empty() && failed.is_none() && !c.empty && !all_failed {
        // a demo run held to its waiting alone: asked for, and not meaningful
        // (said above); it passes, as a first run with nothing to hold it to
        let waived = untimed && budget.max_waiting_ms.is_some();
        if waived && a.format == Format::Text {
            println!(
                "nothing checked: {} waiting is not held to a limit",
                if header.whole_seconds {
                    "a log's"
                } else {
                    "a demo run's"
                }
            );
            return Ok(0);
        }
        // nothing to hold the run to: a mistake, with `baseline = "auto"`
        // and none found as with `--baseline none` (37.0: the first passed,
        // and a regression in CI's new data folder with it)
        // (its own code, 38.0: CI tells a first run, which has nothing
        // to hold it to yet, from a mistake in the command)
        if !waived {
            let has_baseline = no_baseline.is_none()
                && baseline_arg.is_none()
                && a.baseline.as_deref() != Some("none")
                && program
                    .as_ref()
                    .is_some_and(|k| sonde_analysis::program::baselines(&dir).contains_key(k));
            return Err(super::usage_as(
                NOTHING_TO_CHECK,
                match &no_baseline {
                    Some(_) => format!(
                        "nothing checked: no baseline yet for program `{}` in this data folder (`auto` is the one set on this machine; a new data folder, as CI's, has none), and sonde.toml has no limit (max-requests, max-errors, [check.findings]): `sonde check --init` writes them, or give a baseline with --baseline FILE|URL",
                        program.as_deref().unwrap_or("no command")
                    ),
                    // a baseline set (`--set-baseline`) is held to with `auto`
                    None if has_baseline => format!(
                        "nothing to check: program `{}` has a baseline, which `sonde check --baseline auto` holds the run to (or `baseline = \"auto\"` in sonde.toml's [check]); or give a budget there",
                        program.as_deref().unwrap_or_default()
                    ),
                    None => "nothing to check: give a budget (sonde.toml's [check]: max-requests, max-waiting, max-errors, max-transfer) or a --baseline, or try the program (`sonde run --trial`); `sonde check --init` writes a sonde.toml from a run".into(),
                },
                Some(if incomplete {
                    // (`--init` refuses a run cut short: the next step is a whole one)
                    format!(
                        "{} is {}: record the program again (`sonde run -- <command>`), then `sonde check RUN --init` of that run",
                        file.display(),
                        sonde_analysis::fixloop::INCOMPLETE
                    )
                } else if has_baseline {
                    format!(
                        "`sonde check {} --baseline auto` holds it to the baseline set",
                        sonde_analysis::program::shell_join(&[file.to_string_lossy().into_owned()])
                    )
                } else {
                    format!(
                        "`sonde check {} --init` writes a sonde.toml this run passes; or give a baseline with --baseline FILE|URL",
                        sonde_analysis::program::shell_join(&[file.to_string_lossy().into_owned()])
                    )
                }),
            ));
        }
    }
    // (said once the run is held to something: before a refusal it read as
    // "held to sonde.toml's limits", and then "nothing checked")
    if let Some(why) = &no_baseline {
        eprintln!("{why}");
    }
    // which program this is, and what it goes by: a baseline is a program's
    let named = match (&program, header.name.as_deref().map(str::trim)) {
        (Some(p), Some(n)) if !n.is_empty() => format!("program `{p}` (its name)"),
        (Some(p), _) => format!("program `{p}` (what its command runs)"),
        // one word for each run that is no program's
        (None, _) => match header.command.as_deref().map(str::trim) {
            Some(c) if c.starts_with("imported from ") => "no program (a file imported)",
            Some(c) if c.starts_with("replay of ") => "no program (a replay)",
            _ => "no program (the run has no command)",
        }
        .to_string(),
    };
    // past the baseline: since which run, and the commits around it
    let since = match (&base, &program) {
        (Some(b), Some(key)) if !c.passed => {
            let runs = program_runs(s, key, (&file, &header, &run.0));
            sonde_analysis::program::since(&runs, &b.0, budget.tolerance.unwrap_or(0.1))
        }
        _ => None,
    };
    let since_text = since.as_ref().and_then(since_line);
    // the run against its baseline, by kind and by finding (a finding gone
    // is gone, not measured: no record is counted here)
    // (as `run --verdict` and `show --since` read it: a command or
    // workload changed is unclear, the time against the project's
    // tolerance, 37.0)
    let change = match (&base, &run.4) {
        (Some(b), Some(r)) => b.4.as_ref().map(|br| {
            let mut c = sonde_analysis::profile::compare_runs(br, r)
                .of_programs(base_program.as_deref(), program.as_deref());
            if c.same_program {
                c = c.of_commands(b.3.command.as_deref(), header.command.as_deref());
            }
            c.tolerance = budget.tolerance;
            sonde_analysis::fixloop::within_noise(&mut c, None);
            c.of_exits((
                base_path
                    .as_deref()
                    .and_then(sonde_analysis::fixloop::failed),
                sonde_analysis::fixloop::failed(&file),
            ))
        }),
        _ => None,
    };
    // what records it again, as `show` says it
    let verify = super::show::verify_of(s, &file, &header, &trials, true);
    if matches!(a.format, Format::Json) {
        // the run against its baseline as `show` writes a run against
        // another: one comparison, its verdict and change the same reading
        let compared = change
            .as_ref()
            .map(|ch| sonde_analysis::fixloop::SinceLast {
                program: program.clone().unwrap_or_default(),
                failed,
                empty: c.empty,
                all_failed: sonde_analysis::fixloop::all_failed(&file),
                // (a baseline cut short is refused: this run's)
                incomplete,
                previous: Some(match (&fetched, baseline_arg.as_deref()) {
                    (Some(_), Some(u)) => url_shown(u),
                    _ => base_path
                        .as_deref()
                        .map(|p| {
                            std::path::absolute(p)
                                .unwrap_or_else(|_| p.to_path_buf())
                                .to_string_lossy()
                                .into_owned()
                        })
                        .unwrap_or_default(),
                }),
                change: Some(ch.clone()),
                findings: ch.findings.clone(),
                unsaved: None,
            });
        // the rows (each limit held), not the run's findings again: those
        // new to the baseline are `since.findings`
        let mut rows = serde_json::json!(c);
        if let Some(m) = rows.as_object_mut() {
            m.remove("newWarnings");
            if let Some(v) = m.remove("verdicts") {
                m.insert("rows".into(), v);
            }
        }
        let mut doc = serde_json::json!({
            "run": run.0,
            "program": program,
            "programNamed": header.name.is_some(),
            "check": rows,
            "trials": trials.iter().map(|t| t.verdict()).collect::<Vec<_>>(),
            "passed": passed,
            "since": super::show::since_json(compared.as_ref(), true),
            "pastSince": since,
        });
        // why it failed, in words: the verdict of a check that did not pass
        if !passed {
            doc["reason"] = serde_json::json!(closing);
        }
        // `baseline = "auto"` found none: the rows held to one are not there
        if let Some(why) = &no_baseline {
            doc["noBaseline"] = serde_json::json!(why);
        }
        if let Some(code) = failed {
            doc["programExit"] = serde_json::json!(code);
        }
        // as `show -f json` says it: the run did not end whole (39.0)
        if incomplete {
            doc["run"]["incomplete"] = serde_json::json!(true);
        }
        if let Some(v) = &verify {
            doc["verify"] = serde_json::json!(v);
            doc["verifyArgv"] = serde_json::json!(sonde_analysis::program::shell_argv(v));
        } else if let Some(why) = super::show::verify_missing(s, &header) {
            doc["verifyMissing"] = serde_json::json!(why);
        }
        output::rounded(&mut doc, "");
        output::print_json(&doc);
        return Ok(code);
    }
    let color = std::io::stdout().is_terminal();
    let judged = run_line(&file, Some(&header));
    let shown = |what: &str, v: f64| match what {
        "waiting" => ms_text(v),
        "cost" => money_text(v, &run.0.currency),
        "transfer" => sonde_fmt::bytes(v as u64),
        _ => format!("{v:.0}"),
    };
    // GitHub Actions: each verdict that failed on the run, each finding on
    // the line of code that sent its requests
    if matches!(a.format, Format::Github) {
        // a baseline asked for and not found: a warning on the run, not a
        // pass in silence
        if let Some(why) = &no_baseline {
            println!("::warning title=sonde check::{}", gh_escape(why));
        }
        if c.empty {
            println!(
                "::error title=sonde check::{}",
                gh_escape(&format!(
                    "{}: the run recorded no request. {NOT_THROUGH_SONDE}",
                    sonde_analysis::program::NOTHING_REACHED
                ))
            );
        }
        // cut short: what it did not get to is not within its limits
        if incomplete {
            println!(
                "::warning title=sonde check::{}",
                gh_escape(&format!(
                    "the run is {}: its figures stop where it was cut short; record the program again",
                    sonde_analysis::fixloop::INCOMPLETE
                ))
            );
        }
        if let Some(x) = failed {
            println!(
                "::error title=sonde check::{}",
                gh_escape(&match run.0.refused.as_deref() {
                    Some(w) => format!("the program failed (exit {x}): {w}"),
                    None => format!("the program failed (exit {x})"),
                })
            );
        }
        // since when it is past its baseline: said once, on the first row
        // the baseline failed
        let mut since_said = false;
        for v in sonde_analysis::program::rows_said(&c.verdicts)
            .iter()
            .filter(|v| !v.ok)
        {
            let since = match &since_text {
                Some(t) if v.against == "baseline" && !since_said => {
                    since_said = true;
                    format!(" · {t}")
                }
                _ => String::new(),
            };
            println!(
                "::error title=sonde check::{}",
                gh_escape(&format!(
                    "{} {} > {} ({}, {}){since}",
                    v.label(),
                    shown(v.what, v.value),
                    shown(v.what, v.limit),
                    v.over().unwrap_or_default(),
                    v.against,
                ))
            );
        }
        for t in trials
            .iter()
            .filter(|t| t.standing == sonde_analysis::trial::Standing::Broke)
        {
            println!(
                "::error title=sonde check::{}",
                gh_escape(&format!("broke under {}: {}", t.scenario, t.line()))
            );
        }
        for t in &trials {
            let said = match t.standing {
                sonde_analysis::trial::Standing::Degraded => "degraded under",
                sonde_analysis::trial::Standing::Refused => "refused by the policy under",
                _ => continue,
            };
            println!(
                "::warning title=sonde check::{}",
                gh_escape(&format!("{said} {}: {}", t.scenario, t.line()))
            );
        }
        // each finding once, at its most: one sonde.toml does not know is an
        // error below; a warning new since the baseline is that warning, on
        // its line, and not again among the run's findings
        let gated = |text: &str| c.findings.iter().any(|g| g.text == text);
        for w in c.new_warnings.iter().filter(|w| !gated(w)) {
            let title = "sonde: new since the baseline";
            match run
                .2
                .iter()
                .find(|o| &o.text == w)
                .and_then(|o| o.callers.first())
                .and_then(|c| code_place(&c.place))
            {
                Some((file, line)) => println!(
                    "::warning file={},line={line},title={title}::{}",
                    gh_property(&repo_path(header.cwd.as_deref(), &file)),
                    gh_escape(w)
                ),
                None => println!("::warning title={title}::{}", gh_escape(w)),
            }
        }
        // each on the line of code that sent it, when the run names one, and
        // with what to do: fix it, or keep it on purpose
        for g in &c.findings {
            let title = match g.known {
                Some(_) => "sonde: a known finding grew",
                None => "sonde: a finding sonde.toml does not know",
            };
            let text = format!(
                "{}. Fix it (`sonde show` has the change and the line), or, kept on purpose, give it its count or a reason in [check.findings]",
                gated_line(g)
            );
            let place = run
                .2
                .iter()
                .find(|o| sonde_analysis::profile::finding_identity(o) == g.identity)
                .and_then(|o| o.callers.first())
                .and_then(|c| code_place(&c.place));
            match place {
                Some((file, line)) => println!(
                    "::error file={},line={line},title={title}::{}",
                    gh_property(&repo_path(header.cwd.as_deref(), &file)),
                    gh_escape(&text)
                ),
                None => println!("::error title={title}::{}", gh_escape(&text)),
            }
        }
        if let Some(t) = sonde_analysis::program::loose_line(&c.loose) {
            println!("::notice title=sonde check::{}", gh_escape(&t));
        }
        if let Some(t) = sonde_analysis::program::near_line(&c.near) {
            println!("::notice title=sonde check::{}", gh_escape(&t));
        }
        // what it went through to pass
        if let Some(t) = sonde_analysis::program::retried_line(&run.0, base.as_ref().map(|b| &b.0))
        {
            println!("::notice title=sonde check::{}", gh_escape(&t));
        }
        if let Some(t) = sonde_analysis::program::bytes_line(&run.0, base.as_ref().map(|b| &b.0)) {
            println!("::notice title=sonde check::{}", gh_escape(&t));
        }
        for f in run
            .2
            .iter()
            .filter(|f| !gated(&f.text) && !c.new_warnings.contains(&f.text))
            .take(10)
        {
            // what the project keeps on purpose is said with why, never warned of
            let level = if f.level == "warn" && f.expected.is_none() {
                "warning"
            } else {
                "notice"
            };
            let text = match &f.expected {
                Some(why) => format!("{} (expected: {why})", f.text),
                None => f.text.clone(),
            };
            match f.callers.first().and_then(|c| code_place(&c.place)) {
                Some((file, line)) => println!(
                    "::{level} file={},line={line},title=sonde::{}",
                    gh_property(&repo_path(header.cwd.as_deref(), &file)),
                    gh_escape(&text)
                ),
                None => println!("::{level} title=sonde::{}", gh_escape(&text)),
            }
        }
        println!("sonde: {closing} · {judged}");
        return Ok(code);
    }
    // a pull request's comment: the verdicts, what is new, and the run's
    // findings; it ends with the link to the whole report CI keeps
    // (SONDE_REPORT_URL, which the Action sets)
    if matches!(a.format, Format::Markdown) {
        let report_url = std::env::var("SONDE_REPORT_URL")
            .ok()
            .filter(|u| !u.trim().is_empty());
        // the command a person runs to see a fix work: no `-o` beside CI's
        // own file, the verdict its exit, its secrets hidden
        let again = super::show::verify_of(
            s,
            &s.paths().runs().join("run.sonde"),
            &header,
            &trials,
            false,
        )
        .map(|v| sonde_analysis::program::scrub_command(&v));
        print!(
            "{}",
            sonde_analysis::program::check_comment(
                &c,
                &sonde_analysis::program::Comment {
                    currency: &run.0.currency,
                    since: since_text.as_deref(),
                    findings: &run.2,
                    trials: &trials,
                    change: change.as_ref(),
                    no_baseline: no_baseline.as_deref(),
                    report_url: report_url.as_deref(),
                    failed: failed.map(|code| (code, run.0.refused.as_deref())),
                    points: Some((&run.0, base.as_ref().map(|b| &b.0))),
                    verify: again.as_deref(),
                    incomplete,
                }
            )
        );
        println!("\n*{}*", sonde_analysis::program::md_text(&judged));
        return Ok(code);
    }
    let rows: Vec<Vec<String>> = sonde_analysis::program::rows_said(&c.verdicts)
        .iter()
        .map(|v| {
            vec![
                if v.unclear {
                    // past its limit, not clearly: not failed
                    paint("unclear", "33", color)
                } else if v.ok {
                    paint("within", "32", color)
                } else {
                    paint("over", "31", color)
                },
                v.label().to_string(),
                shown(v.what, v.value),
                format!("≤ {}", shown(v.what, v.limit)),
                v.against.to_string(),
                if v.unclear {
                    "not clearly: run it again".into()
                } else {
                    v.over().unwrap_or_default()
                },
            ]
        })
        .collect();
    let rows = one_row_a_figure(rows);
    // which run this is about comes first: "the newest" is not a name
    println!("{judged}");
    println!("{named}");
    if let (Some(b), Some(base)) = (&base_path, &base) {
        println!("against {}", run_line(b, Some(&base.3)));
    }
    if !rows.is_empty() {
        println!(
            "{}",
            output::table(&["", "", "run", "limit", "from", "over"], &rows)
        );
    }
    // what did not survive, said once: its finding (why, at which request
    // and line) in place of its row
    let found = |t: &sonde_analysis::trial::Trial| {
        run.2
            .iter()
            .find(|o| o.kind == sonde_analysis::trial::TRIAL && o.identity == t.identity())
    };
    for t in &trials {
        use sonde_analysis::trial::Standing;
        if let Some(o) = found(t) {
            let mark = if o.level == "warn" { "!" } else { "·" };
            println!("{} {}", paint(mark, "33", color), o.text);
            for c in &o.callers {
                println!("{}", paint(&format!("    at {}", c.place), "2", color));
            }
            continue;
        }
        println!(
            "{}  {}{}",
            paint(
                &format!("{:<9}", t.standing.label()),
                match t.standing {
                    Standing::Broke => "31",
                    Standing::Degraded => "33",
                    Standing::Untested | Standing::Unclear => "2",
                    Standing::Survived | Standing::Leftovers | Standing::Told => "32",
                    Standing::Refused => "33",
                },
                color
            ),
            t.asked(),
            if t.line().is_empty() {
                String::new()
            } else {
                format!(" · {}", t.line())
            }
        );
    }
    // each finding once: one sonde.toml does not know is said as that
    for w in c
        .new_warnings
        .iter()
        .filter(|w| !c.findings.iter().any(|g| &g.text == *w))
    {
        println!("{} {w}", paint("!", "33", color));
    }
    for g in &c.findings {
        println!("{} {}", paint("!", "33", color), gated_line(g));
    }
    if let Some(t) = sonde_analysis::program::loose_line(&c.loose) {
        println!("{} {t}", paint("·", "2", color));
    }
    if let Some(t) = sonde_analysis::program::near_line(&c.near) {
        println!("{} {t}", paint("·", "2", color));
    }
    if let Some(t) = sonde_analysis::program::retried_line(&run.0, base.as_ref().map(|b| &b.0)) {
        println!("{}", paint(&t, "2", color));
    }
    if let Some(t) = sonde_analysis::program::bytes_line(&run.0, base.as_ref().map(|b| &b.0)) {
        println!("{}", paint(&t, "2", color));
    }
    for e in &c.expected {
        println!(
            "{} {} (expected: {})",
            paint("·", "2", color),
            e.text,
            e.expected
        );
    }
    if let Some(t) = &since_text {
        println!("{}", paint(t, "33", color));
    }
    println!(
        "{}",
        paint(&closing, if passed { "32" } else { "31" }, color)
    );
    if !passed {
        println!(
            "{}",
            paint(
                &next_line(
                    &c,
                    failed,
                    trials
                        .iter()
                        .any(|t| matches!(t.standing, sonde_analysis::trial::Standing::Broke)),
                    verify.as_deref()
                ),
                "2",
                color
            )
        );
    }
    Ok(code)
}

/// What a failed check's text ends with, as its comment and annotations
/// say it: where the fix is, and what records the change again.
fn next_line(
    c: &sonde_analysis::program::Check,
    failed: Option<i32>,
    tried: bool,
    verify: Option<&str>,
) -> String {
    let first = if !c.findings.is_empty() {
        "`sonde show` has each finding's fix and its line (kept on purpose: its count or a reason in [check.findings])"
    } else if failed.is_some() {
        "the program failed: fix what it says"
    } else if tried {
        "`sonde show` has what the trial did not survive and what to change"
    } else {
        "`sonde show` says where the requests and the time went"
    };
    match verify {
        Some(v) => format!(
            "next: {first}; after a change, `{v}` records it again and `sonde check` holds it"
        ),
        None => format!("next: {first}"),
    }
}

/// A finding `[check.findings]` does not know, or knows with less of it:
/// `new: …`, `grew 6 → 10: …`.
fn gated_line(g: &sonde_analysis::program::Gated) -> String {
    match g.known {
        Some(n) => format!("grew {n} → {}: {}", g.count, g.text),
        None => format!("new: {}", g.text),
    }
}

/// `-f json`'s code for a run with nothing to hold it to: no limit, no
/// baseline, no trial (64, as any usage error). 38.0.
pub(crate) const NOTHING_TO_CHECK: &str = "nothing-to-check";

/// Why a run records nothing, and where to look.
const NOT_THROUGH_SONDE: &str = "The program's S3 client did not use the endpoint sonde gave it (AWS_ENDPOINT_URL; `sonde run` says how each SDK is pointed at it), or it sent nothing.";

/// Why `baseline = "auto"` found none: which program this is.
fn no_baseline_text(program: Option<&str>) -> String {
    match program {
        Some(key) => format!(
            "no baseline yet for program `{key}` in this data folder (`auto` is the one set on this machine; a new data folder, as CI's, has none): held to sonde.toml's limits alone. Set one with `sonde check FILE --set-baseline` or in the app, or give one with --baseline FILE|URL"
        ),
        None => "no baseline yet: this run has no command, so it is no program's run".into(),
    }
}

/// A run by name and time, as `sonde check` says which run it judged:
/// `run 20261110-091555-etl.sonde · recorded 2026-11-10 09:15`, the time
/// as `sonde runs` lists it.
pub(super) fn run_line(file: &Path, header: Option<&sonde_analysis::run::RunHeader>) -> String {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.display().to_string());
    let read;
    let header = match header {
        Some(h) => Some(h),
        None => {
            read = RunFile::open(file).ok().map(|s| s.header);
            read.as_ref()
        }
    };
    match header {
        Some(h) => format!(
            "run {name} · recorded {}",
            h.created
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
        ),
        None => format!("run {name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_held_to_one_limit_twice_is_one_row() {
        let row = |w: &str, v: &str, l: &str, f: &str| -> Vec<String> {
            ["within", w, v, l, f, ""].map(String::from).to_vec()
        };
        let r = vec![
            row("requests", "20", "≤ 22", "budget"),
            row("errors", "0", "≤ 0", "budget"),
            row("requests", "20", "≤ 22", "baseline"),
            row("cost", "1", "≤ 2", "baseline"),
        ];
        let out = one_row_a_figure(r);
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[0][4], "budget, baseline");
    }
    use sonde_analysis::program::md_text;

    #[test]
    fn a_findings_text_is_shown_as_written_in_a_pr_comment() {
        assert_eq!(
            md_text("key `a|b` <b>x</b> @team *hot*"),
            "key \\`a\\|b\\` \\<b\\>x\\</b\\> @\u{2060}team \\*hot\\*"
        );
        // sonde's own sentence keeps its code spans spans: 20.0 escaped
        // their backticks, and the comment showed them
        use sonde_analysis::program::md_said;
        assert_eq!(
            md_said("no baseline yet for program `python etl_job.py --x *`"),
            "no baseline yet for program `python etl_job.py --x *`"
        );
        assert_eq!(md_said("a_b `c_d` e*"), "a\\_b `c_d` e\\*");
        // unpaired: all text
        assert_eq!(md_said("a `b"), "a \\`b");
    }

    #[test]
    fn a_code_place_is_its_file_and_line_spaces_and_drives_too() {
        assert_eq!(
            code_place("etl/load.py:212 read"),
            Some(("etl/load.py".into(), 212))
        );
        assert_eq!(
            code_place("my dir/x.py:3 f"),
            Some(("my dir/x.py".into(), 3))
        );
        assert_eq!(
            code_place(r"C:\src\x.py:9 main"),
            Some((r"C:\src\x.py".into(), 9))
        );
        assert_eq!(code_place("no line here"), None);
    }

    #[test]
    fn since_says_the_runs_and_commits_around_and_never_this_run_as_a_commit() {
        use sonde_analysis::program::Since;
        use sonde_analysis::run::GitStamp;
        let at = |c: &str| {
            Some(GitStamp {
                commit: c.into(),
                branch: None,
                dirty: false,
            })
        };
        let s = |runs_ago, within: Option<&str>| Since {
            runs_ago,
            first_past: "/s/pr2.sonde".into(),
            first_past_commit: at("a1b2c3d4e5"),
            last_within: within.map(String::from),
            last_within_commit: within.and(at("9f8e7d6c5b")),
        };
        // this run alone: the verdict says it, nothing more to say
        assert_eq!(since_line(&s(0, None)), None);
        assert_eq!(
            since_line(&s(0, Some("/s/pr1.sonde"))).as_deref(),
            Some("the run before, at 9f8e7d6, was within it")
        );
        assert_eq!(
            since_line(&s(2, Some("/s/pr1.sonde"))).as_deref(),
            Some("over the baseline since a1b2c3d, 2 runs ago; within at 9f8e7d6")
        );
    }

    #[test]
    fn a_presigned_url_is_printed_without_its_signature() {
        assert_eq!(
            url_shown("https://b.s3.amazonaws.com/base.sonde?X-Amz-Signature=abc"),
            "https://b.s3.amazonaws.com/base.sonde"
        );
        // nor its user and password
        assert_eq!(
            url_shown("https://me:pw@ci.example.com:8443/a@b/base.sonde?sig=1"),
            "https://ci.example.com:8443/a@b/base.sonde"
        );
        assert_eq!(
            url_shown("http://127.0.0.1:9000/"),
            "http://127.0.0.1:9000/"
        );
    }

    #[tokio::test]
    async fn a_baseline_is_fetched_over_https_only() {
        // this machine's own names too
        for url in ["http://localhost:8080/base.sonde", "http://127.0.0.1/b"] {
            let e = fetch_baseline(url).await.unwrap_err();
            assert!(e.to_string().contains("only https"), "{e}");
        }
        let e = fetch_baseline("http://me:hunter2@example.com/base.sonde?sig=1")
            .await
            .unwrap_err();
        assert!(e.to_string().contains("only https"), "{e}");
        assert!(!e.to_string().contains("sig=1"));
        assert!(
            !e.to_string().contains("hunter2") && !e.to_string().contains("me@"),
            "{e}"
        );
    }
}
