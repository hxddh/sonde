//! `sonde show <run>`: a run's operations, requests and findings.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use reqlog::Record;
use sonde_analysis::episode::{Episode, Outcome};
use sonde_analysis::split::Dimension;
use sonde_analysis::view::Analysis;
use sonde_core::Sonde;

use crate::output::{self, Format};

use super::record::*;

#[derive(Args)]
pub struct ShowArgs {
    /// A run's file or name (default: the newest run of
    /// sonde.toml's program, else the newest recorded in this folder; said
    /// on stderr).
    pub(super) file: Option<PathBuf>,
    /// Only the operations that failed (with --requests, the requests).
    #[arg(long)]
    pub(super) errors: bool,
    /// Each request on its line, then the summary (with `-f json`, the
    /// requests whole).
    #[arg(long)]
    pub(super) requests: bool,
    /// Everything: each operation on its line, then the summary with every
    /// kind of request, the signals over the run, first byte and cost. With
    /// `-f json`: every operation, and each finding's operations and fixes
    /// whole.
    #[arg(long)]
    pub(super) all: bool,
    /// What changed since another run (a file or a name), in place of the
    /// program's run before: the figures, each kind of request that moved,
    /// and each finding fixed, less, more or new.
    #[arg(long, value_name = "RUN")]
    pub(super) since: Option<PathBuf>,
    /// The requests split by kind, prefix, size, caller or key, and where
    /// the slow and the costly requests are; `path`, what called what down to
    /// the line that sent them; `state`, what the whole run went to, and each
    /// of its processes.
    #[arg(long, value_name = "DIMENSION", value_parser = by_arg,
          conflicts_with_all = ["errors", "requests", "all", "since"])]
    pub(super) by: Option<By>,
    /// The format written: text or json.
    #[arg(
        long,
        short = 'f',
        value_enum,
        default_value_t,
        hide_possible_values = true
    )]
    pub(super) format: Format,
}

/// What `--by` splits by. Not the SDK, which the summary's head line
/// names, nor the status, which its error lines count.
const BY: [Dimension; 5] = [
    Dimension::Kind,
    Dimension::Prefix,
    Dimension::Size,
    Dimension::Caller,
    Dimension::Key,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum By {
    Requests(Dimension),
    Path,
    State,
    Critical,
    Retry,
    Data,
    Order,
    Publish,
    History,
    Origin,
    Failure,
    Overwrite,
    Premise,
    Arrival,
    Listing,
    Lineage,
}

fn by_arg(text: &str) -> Result<By, String> {
    match text {
        "path" => return Ok(By::Path),
        "state" => return Ok(By::State),
        "critical" => return Ok(By::Critical),
        "retry" => return Ok(By::Retry),
        "data" => return Ok(By::Data),
        "order" => return Ok(By::Order),
        "publish" => return Ok(By::Publish),
        "history" => return Ok(By::History),
        "origin" => return Ok(By::Origin),
        "failure" => return Ok(By::Failure),
        "overwrite" => return Ok(By::Overwrite),
        "premise" => return Ok(By::Premise),
        "arrival" => return Ok(By::Arrival),
        "listing" => return Ok(By::Listing),
        "lineage" => return Ok(By::Lineage),
        _ => {}
    }
    Dimension::parse(text)
        .filter(|d| BY.contains(d))
        .map(By::Requests)
        .ok_or_else(|| {
            let mut all: Vec<&str> = BY.iter().map(|d| d.name()).collect();
            all.extend([
                "path",
                "state",
                "critical",
                "retry",
                "data",
                "order",
                "publish",
                "history",
                "origin",
                "failure",
                "overwrite",
                "premise",
                "arrival",
                "listing",
                "lineage",
            ]);
            format!("{text:?} is not one of {}", all.join(", "))
        })
}

/// `sonde show --by`: the operations table split by one dimension, and the
/// sentence that says where the slow and the costly requests are.
fn print_split(
    split: &sonde_analysis::split::Split,
    header: &sonde_analysis::run::RunHeader,
    requests: usize,
    seconds: f64,
    callers: (usize, bool),
    color: bool,
) {
    use sonde_analysis::program::money_text;
    if let Some(c) = &header.command {
        println!("{}", paint(&format!("$ {c}"), "1", color));
    }
    let from = super::record::from_whom(split.sdk.as_deref(), header, callers.0, callers.1);
    // a source with no times (CloudTrail's) says none: not 0 ms (39.0)
    let timed = split.rows.iter().any(|r| r.p50_ms.is_some());
    let took = if timed {
        format!(" in {}", output::duration(seconds * 1000.0))
    } else {
        String::new()
    };
    println!(
        "{}",
        paint(
            &format!(
                "{}{from} to {}{took}",
                output::count(requests, "request"),
                header.endpoint,
            ),
            "1",
            color
        )
    );
    // an imported log's waiting is not known: no column says it
    let waiting = !header.whole_seconds && timed;
    let rows: Vec<Vec<String>> = split
        .rows
        .iter()
        .map(|r| {
            let mut row = vec![
                if r.other {
                    format!("other ({})", output::count(r.requests, "request"))
                } else {
                    r.key.clone()
                },
                output::grouped(r.requests as u64),
                if r.errors > 0 {
                    format!(
                        "{} ({})",
                        output::grouped(r.errors as u64),
                        share_text(r.error_share)
                    )
                } else {
                    String::new()
                },
                // (an untimed source's, as show says it: no time, not 0 ms)
                r.p50_ms.map_or("—".into(), output::duration),
                r.p95_ms.map_or("—".into(), output::duration),
                r.p99_ms.map_or("—".into(), output::duration),
            ];
            if waiting {
                row.push(share_text(r.share));
            }
            row.push(money_text(r.cost, &split.currency));
            row
        })
        .collect();
    let mut heads = vec![split.by.name(), "requests", "errors", "p50", "p95", "p99"];
    if waiting {
        heads.push("waiting");
    }
    heads.push("cost");
    println!("{}", output::table(&heads, &rows));
    if !split.text.is_empty() {
        println!("{}", split.text);
    }
}

/// One operation on one line: time, format, what happened, size of it, notes.
/// `width` pads the title; `hide` lists notes said once for the run.
/// `formats`: whether the run has format steps (else no format column).
pub fn episode_line(
    e: &Episode,
    width: usize,
    hide: &[String],
    formats: bool,
    color: bool,
) -> String {
    let time = e
        .start
        .with_timezone(&chrono::Local)
        .format("%H:%M:%S%.3f")
        .to_string();
    let format = e.format.map(|f| f.name()).unwrap_or("");
    let n = e.requests();
    let meta = format!(
        "{} req{} · {}",
        output::grouped(n as u64),
        if n == 1 { "" } else { "s" },
        output::duration(e.millis())
    );
    let pad = width.saturating_sub(e.title().chars().count());
    let column = if formats {
        format!(
            "{}{}  ",
            paint(format, "36", color),
            " ".repeat(7usize.saturating_sub(format.len()))
        )
    } else {
        String::new()
    };
    let mut line = format!(
        "{}  {column}{}{}  {}",
        paint(&time, "2", color),
        e.title(),
        " ".repeat(pad),
        paint(&format!("{meta:>16}"), "2", color),
    );
    match e.outcome() {
        Outcome::Ok => {}
        Outcome::Failed(why) => line.push_str(&paint(&format!("  ✗ {why}"), "31", color)),
        Outcome::Refused => line.push_str(&paint("  refused by sonde", "33", color)),
    }
    let notes: Vec<String> = e
        .notes()
        .into_iter()
        .filter(|n| !hide.contains(n))
        .collect();
    if !notes.is_empty() {
        line.push_str(&paint(&format!("  · {}", notes.join(" · ")), "2", color));
    }
    line
}

/// Past this many lines `sonde show` prints the first and the last
/// [`SHOW_ENDS`] and says how many are between (`--all` prints them).
const SHOW_LINES: usize = 2000;
const SHOW_ENDS: usize = 100;

/// Prints `n` lines, each made when it is its turn: all of them, or the two
/// ends of a long list with what is between them said, not printed.
fn print_lines(n: usize, all: bool, what: &str, line: &dyn Fn(usize) -> String) {
    if all || n <= SHOW_LINES {
        for i in 0..n {
            println!("{}", line(i));
        }
        return;
    }
    for i in 0..SHOW_ENDS {
        println!("{}", line(i));
    }
    println!(
        "  … {} between these: `--all` prints them, `-f json` writes them",
        output::count(n - 2 * SHOW_ENDS, what)
    );
    for i in n - SHOW_ENDS..n {
        println!("{}", line(i));
    }
}

pub async fn show(s: &Arc<Sonde>, a: &ShowArgs) -> anyhow::Result<i32> {
    let file = match &a.file {
        Some(f) => {
            // (one written with -o that sonde was stopped in is put there first)
            super::runs::recover(s, f);
            super::runs::resolve(s, f)
        }
        None => {
            // which run, said as `check` says it (38.0: another program's
            // run, shown without a word)
            let (file, why) = which_run(s, project_name().as_deref())?;
            eprintln!("showing {why}");
            file
        }
    };
    // one sonde was stopped in is finished as such ([`sonde_analysis::run::settle`])
    sonde_analysis::run::settle(&file);
    // a run in a folder sonde keeps no index in (a file sent, fixtures) is
    // only read: no cache or history is left beside it
    // (both folders as they are: a bare `x.sonde` has an empty parent, and a
    // runs folder not made yet is no folder a file is in)
    let here = std::path::absolute(&file)
        .ok()
        .and_then(|f| f.parent().and_then(|d| d.canonicalize().ok()));
    let in_runs = here.is_some() && here == s.paths().runs().canonicalize().ok();
    if !in_runs {
        sonde_analysis::index::leave_alone(&file);
    }
    // the run to compare with, read and let go first
    let other = match &a.since {
        Some(o) => Some(super::fixloop::Other::read(s, &super::runs::resolve(s, o))?),
        None => None,
    };
    // read for what it amounts to: a request in full (`-f json`) is written
    // from the file, never held with the rest
    let (file, run) = super::runs::open_lean(s, &file)?;
    let all = &run.records;
    let prices = request_prices_for(s, &run.header.endpoint);
    // what it amounts to, once: every part below reads this
    let mut analysis = Analysis::of(&run, &prices);
    // what the project keeps on purpose, each finding with why
    sonde_analysis::program::mark_expected(
        &mut analysis.observations,
        &super::check::expect_of(&run.header),
    );
    if let Some(by) = a.by.filter(|b| !matches!(b, By::Requests(_))) {
        return super::whole::print(&analysis, &run.header, &file, by, a.format);
    }
    if let Some(By::Requests(by)) = a.by {
        let split = sonde_analysis::split::split(all, by, &prices);
        match a.format {
            Format::Json => {
                // rounded as every other `show -f json` (docs/agents.md)
                let mut doc = serde_json::json!({
                    "run": run_json(&run.header, &file, analysis.summary.requests == 0, true),
                    "split": split,
                });
                output::rounded(&mut doc["split"], "split");
                output::print_json(&doc)
            }
            _ => print_split(
                &split,
                &run.header,
                all.len(),
                analysis.summary.wall_ms() / 1000.0,
                (analysis.profile.callers.len(), analysis.profile.callers_cut),
                std::io::stdout().is_terminal(),
            ),
        }
        return Ok(0);
    }
    // how its program stood under faults, each scenario since when
    let trials = sonde_analysis::trial::load_with_history(
        &file,
        sonde_analysis::program::key_of(&run.header).as_deref(),
    );
    // against the program's run before it, as `run` said it, or against
    // the run asked for: in every format
    let mut since = match other {
        Some(other) => Some(super::fixloop::since_other(
            s,
            &file,
            &run.header,
            all,
            &analysis,
            other,
        )),
        None => super::fixloop::since_last(s, &file, &run.header, all, &analysis),
    };
    // what did not survive is among its findings, and in its fix loop
    // against the program's trial before
    analysis.add_trials(&trials);
    // what is kept on purpose is acted on last, after every finding is in
    // (a trial's among them, and adding them orders them again): an agent
    // applying `diagnoses[0]` does not undo it
    sonde_analysis::program::mark_expected(
        &mut analysis.observations,
        &super::check::expect_of(&run.header),
    );
    sonde_analysis::program::expected_last(&mut analysis.diagnoses, &analysis.observations);
    let eps = &analysis.episodes;
    if let Some(since) = &mut since {
        since
            .findings
            .extend(sonde_analysis::trial::changes(&trials));
    }
    // what records it again, in every format: with what its trial did not
    // survive; a trial's own run, its clean run's command under its fault
    let (verify, verify_why) = match trial_source(&file, &run.header) {
        Some((clean, fault)) => match super::runs::open_lean(s, &clean) {
            Ok((clean, c)) => (
                verify_command(s, &clean, &c.header, &[fault], true),
                verify_missing(s, &c.header),
            ),
            Err(_) => (None, None),
        },
        None => (
            verify_of(s, &file, &run.header, &trials, true),
            verify_missing(s, &run.header),
        ),
    };
    let trials: Vec<_> = trials.iter().map(|t| t.verdict()).collect();
    let missing = since_missing(s, &file, &run.header, since.as_ref());
    let review = sonde_analysis::review::load(&file);
    match a.format {
        // the answer: the summary, the findings each cut to what to change
        // and where; every operation (--all), the failed ones (--errors), the
        // requests (--requests) when asked, written as they are made
        Format::Json => {
            use serde_json::{Value, json};
            use std::io::Write;
            let prof = &analysis.profile;
            // a caller's line is read only for a run recorded here: a file
            // from elsewhere names its folder and its callers itself
            let cwd = run
                .header
                .cwd
                .as_deref()
                .map(Path::new)
                .filter(|_| sonde_analysis::index::recorded_in(&s.paths().runs(), &file));
            let out = crate::output::JsonWriter::new(std::io::BufWriter::with_capacity(
                1 << 16,
                crate::output::Stdout,
            ));
            let mut w = sonde_analysis::share::JsonOut::new(out, crate::output::pretty());
            // each part lean ([`lean`]) and rounded ([`crate::output::rounded`])
            let field = |w: &mut sonde_analysis::share::JsonOut<_>, key: &str, mut v: Value| {
                lean(&mut v);
                crate::output::rounded(&mut v, key);
                w.field(key, &v)
            };
            w.begin_object()?;
            w.field(
                "run",
                &run_json(&run.header, &file, analysis.summary.requests == 0, a.all),
            )?;
            field(&mut w, "summary", json!(analysis.summary))?;
            // what an agent acts on is all there is by default (36.0); the
            // figures behind the app's panes with --all
            if a.all {
                w.field("operationsTotal", &eps.len())?;
                field(
                    &mut w,
                    "waiting",
                    json!({
                        "waitingMs": prof.waiting_ms,
                        "inFlightMs": prof.in_flight_ms,
                        "wallMs": prof.wall_ms,
                        "peakInFlight": prof.peak_in_flight,
                        "p50Ms": prof.p50_ms,
                        "p95Ms": prof.p95_ms,
                        "p99Ms": prof.p99_ms,
                        "byKind": prof.groups,
                    }),
                )?;
                field(&mut w, "signals", signals_json(&analysis.signals))?;
                field(&mut w, "cost", json!(prof.cost))?;
                field(&mut w, "month", json!(analysis.month))?;
                field(&mut w, "time", json!(analysis.time))?;
            }
            // what limits it (its kind and share; whole with --all), its
            // slowest requests, its prefixes' headroom, who sent what
            // (34.9.0: each absent when there is none to say)
            let mut limit = json!(analysis.limit);
            if !a.all
                && let Some(m) = limit.as_object_mut()
            {
                // and, queued for the client's pool, whether more at once
                // got more done and what keeps more in flight (38.0); why it is
                // `failed` or `unknown` (41.0)
                m.retain(|k, _| {
                    matches!(k.as_str(), "kind" | "share" | "why" | "atOnce" | "fixes")
                });
            }
            field(&mut w, "limit", limit)?;
            // its operations by what they are and how each grows, its own
            // time, the run at a store's distance (44.0), its whole time by
            // state and its ways (45.0), what decided how long it took and
            // what its retries cost (46.0), what became of the bytes it moved
            // and what of its requests could go at once (46.1); the points, the timeline, the
            // strips and each call's attempts with --all
            let mut why = json!(analysis.why);
            if !a.all {
                if let Some(m) = why.as_object_mut() {
                    m.remove("timeline");
                    for (part, drawn) in [
                        ("critical", &["strip", "fromMs", "sliceMs"][..]),
                        ("retries", &["chains", "more"]),
                        ("data", &["ways"]),
                    ] {
                        if let Some(x) = m.get_mut(part).and_then(Value::as_object_mut) {
                            x.retain(|k, _| !drawn.contains(&k.as_str()));
                        }
                    }
                    if let Some(p) = &analysis.why.paths {
                        m.insert("paths".into(), json!(p.clone().heaviest(MOST_NODES)));
                    }
                }
                if let Some(w) = why.get_mut("whole").and_then(Value::as_object_mut) {
                    w.remove("strip");
                    w.remove("states");
                    for p in w
                        .get_mut("processes")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                    {
                        if let Some(p) = p.as_object_mut() {
                            p.remove("strip");
                        }
                    }
                }
                for k in why["operations"].as_array_mut().into_iter().flatten() {
                    if let Some(m) = k.as_object_mut() {
                        m.remove("series");
                    }
                }
            }
            field(&mut w, "why", why)?;
            // where the program sent requests that are not in the run (52.0)
            if !analysis.elsewhere.is_empty() {
                field(&mut w, "elsewhere", json!(analysis.elsewhere))?;
            }
            if a.all {
                if let Some(t) = &analysis.tail {
                    field(&mut w, "tail", json!(t))?;
                }
                if !analysis.headroom.is_empty() {
                    field(&mut w, "headroom", json!(analysis.headroom))?;
                }
                if let Some(l) = &analysis.ledger {
                    field(&mut w, "ledger", json!(l))?;
                }
                field(&mut w, "whatIf", json!(analysis.what_if))?;
            }
            // each diagnosis and finding with its level, as `check` holds
            // warnings (left out of the rest: [`LEFT_OUT`])
            let leveled =
                |w: &mut sonde_analysis::share::JsonOut<_>, key: &str, all: Vec<(Value, &str)>| {
                    let mut v = Value::Array(
                        all.into_iter()
                            .map(|(mut v, level)| {
                                lean(&mut v);
                                if let Some(m) = v.as_object_mut() {
                                    m.insert("level".into(), level.into());
                                }
                                v
                            })
                            .collect(),
                    );
                    crate::output::rounded(&mut v, key);
                    w.field(key, &v)
                };
            let diagnoses: Vec<(Value, &str)> = analysis
                .diagnoses
                .iter()
                .map(|d| (diagnosis_json(d, &analysis, a.all, cwd), d.level))
                .collect();
            leveled(&mut w, "diagnoses", diagnoses)?;
            if a.all {
                let findings: Vec<(Value, &str)> = analysis
                    .observations
                    .iter()
                    .map(|o| {
                        let warn = o.level == "warn" && o.expected.is_none();
                        (finding_json(o, cwd), if warn { "warn" } else { "info" })
                    })
                    .collect();
                leveled(&mut w, "findings", findings)?;
            }
            w.field("verify", &verify)?;
            // the same as words, to run with no shell (39.0)
            if let Some(v) = &verify {
                w.field("verifyArgv", &sonde_analysis::program::shell_argv(v))?;
            }
            if let Some(why) = verify_why.filter(|_| verify.is_none()) {
                w.field("verifyMissing", &why)?;
            }
            let moved = a.all || a.since.is_some();
            field(&mut w, "since", since_json(since.as_ref(), moved))?;
            if let Some(why) = &missing {
                w.field("sinceMissing", why)?;
            }
            field(&mut w, "trials", json!(trials))?;
            if let Some(r) = &review {
                field(&mut w, "review", super::review::json(r))?;
            }
            if a.all || a.errors {
                w.array(
                    "operations",
                    eps.iter()
                        .filter(|e| !a.errors || *e.outcome() != Outcome::Ok),
                )?;
            }
            if a.requests {
                w.key("requests")?;
                w.begin_array()?;
                sonde_analysis::share::each_record(&file, run.afresh, &mut |r| {
                    if !a.errors || sonde_analysis::summary::is_failure(&r) {
                        w.value(&r)?;
                    }
                    Ok(())
                })?;
                w.end_array()?;
            }
            w.end_object()?;
            let mut out = w.finish()?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
        _ => {
            let color = std::io::stdout().is_terminal();
            if let Some(c) = &run.header.command {
                println!("{}", paint(&format!("$ {c}"), "1", color));
            }
            // a list asked for: the requests (then the summary), or what
            // failed (alone)
            if a.requests {
                let shown: Vec<&Record> = all
                    .iter()
                    .filter(|r| !a.errors || sonde_analysis::summary::is_failure(r))
                    .collect();
                if a.errors && shown.is_empty() {
                    println!("no errors: none of its requests failed");
                }
                print_lines(shown.len(), a.all, "request", &|i| {
                    timeline_line(shown[i], color)
                });
                if a.errors {
                    return Ok(0);
                }
            } else if a.errors || a.all {
                let shown: Vec<&Episode> = eps
                    .iter()
                    .filter(|e| !a.errors || *e.outcome() != Outcome::Ok)
                    .collect();
                let width = shown
                    .iter()
                    .map(|e| e.title().chars().count())
                    .max()
                    .unwrap_or(0)
                    .min(60);
                let hide = &analysis.shared_notes;
                let formats = eps.iter().any(|e| e.format.is_some());
                if a.errors && shown.is_empty() {
                    println!("no errors: none of its operations failed");
                }
                print_lines(shown.len(), a.all, "operation", &|i| {
                    episode_line(shown[i], width, hide, formats, color)
                });
                if a.errors {
                    return Ok(0);
                }
            }
            // what a trial did not survive is said once: under faults, with
            // its fix (not among the diagnoses, nor as new since the run before)
            let diagnosed = !analysis.diagnoses.is_empty();
            let (tried, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut analysis.diagnoses)
                .into_iter()
                .partition(|d| {
                    d.findings
                        .first()
                        .and_then(|&i| analysis.observations.get(i))
                        .is_some_and(|o| o.kind == sonde_analysis::trial::TRIAL)
                });
            analysis.diagnoses = rest;
            if let Some(since) = &mut since {
                since.findings.retain(|f| {
                    f.state == sonde_analysis::fixloop::State::Fixed
                        || !trials.iter().any(|t| t.identity() == f.identity)
                });
            }
            print_summary_of(
                &analysis,
                &run.header,
                &file,
                color,
                true,
                a.all,
                since.as_ref().map(|s| (s, a.since.is_some())),
                Says::Plan,
                None,
            );
            if !trials.is_empty() {
                println!("\nUnder faults:");
                let width = trials.iter().map(|t| t.asked().len()).max().unwrap_or(0);
                for t in &trials {
                    println!("{}", super::run::trial_line(t, color, width));
                }
                for d in &tried {
                    for line in super::fixloop::diagnosis_full_lines(&analysis, d, color) {
                        println!("{line}");
                    }
                }
            }
            if let Some(r) = &review {
                println!();
                for l in super::review::lines(r, color) {
                    println!("{l}");
                }
            }
            // what closes the loop, as `-f json`'s `verify` says it
            // (the tour's own run has no code of the reader's to change:
            // `verify` says it again, the text no step)
            if diagnosed
                && let Some(v) = &verify
                && !run
                    .header
                    .command
                    .as_deref()
                    .is_some_and(|c| c.starts_with("sonde run"))
            {
                println!(
                    "{}",
                    paint(
                        &format!(
                            "next: after a change, `{v}` records it again: sonde says what changed and what it saved"
                        ),
                        "2",
                        color
                    )
                );
            } else if diagnosed
                && verify.is_none()
                && let Some(why) = verify_why
            {
                println!(
                    "{}",
                    paint(&format!("no command to record it again: {why}"), "2", color)
                );
            }
        }
    }
    Ok(0)
}

/// A run just made (`import`): its summary and findings on stderr, as
/// `run` says its own; stdout is for what was asked (`show` reads it). Read
/// as `show` reads it: for what it amounts to, not whole.
pub fn summary_on_stderr(s: &Arc<Sonde>, file: &Path) -> anyhow::Result<i32> {
    let run = super::runs::read(file, sonde_analysis::run::Keep::Analysis)?;
    let mut analysis = Analysis::of(&run, &request_prices_for(s, &run.header.endpoint));
    sonde_analysis::program::mark_expected(
        &mut analysis.observations,
        &super::check::expect_of(&run.header),
    );
    // what is kept on purpose is acted on last: an agent applying
    // `diagnoses[0]` does not undo it
    sonde_analysis::program::expected_last(&mut analysis.diagnoses, &analysis.observations);
    let since = super::fixloop::since_last(s, file, &run.header, &run.records, &analysis);
    print_summary_of(
        &analysis,
        &run.header,
        file,
        std::io::stderr().is_terminal(),
        false,
        false,
        since.as_ref().map(|s| (s, false)),
        Says::Plan,
        None,
    );
    Ok(0)
}

/// What `show -f json` leaves out of every part, as display or as the
/// same said twice: the phrases (their `text` beside them says it), a
/// finding's requests, a level (but a diagnosis's and a finding's, as
/// `check` holds warnings), its saving as phrases (`savingText` says
/// it), the per-kind table `summary` repeats (`waiting.byKind` is the one),
/// a kind's latencies added up.
const LEFT_OUT: [&str; 7] = [
    "picture", "phrases", "impact", "level", "saving", "kinds", "sumMs",
];

/// What the app's charts read of a run, as figures (its lines over time are
/// the app's and the shared page's): failures by kind and the requests sent
/// again, the most in flight and when, the wait for a first byte against the
/// rest, body sizes and how fast they moved, every status and when, and each
/// prefix's busiest second against S3's limit.
fn signals_json(s: &sonde_analysis::signals::Signals) -> serde_json::Value {
    let e = &s.errors;
    let mut v = serde_json::json!({
        "timed": s.timed,
        "errors": {
            "client": e.counts.client,
            "server": e.counts.server,
            "throttled": e.counts.throttled,
            "transport": e.counts.transport,
            "injected": e.counts.injected,
            "retries": e.retries_total,
            "gaveUp": e.gave_up,
        },
        "inFlight": { "peak": s.in_flight.peak, "peakAtMs": s.in_flight.peak_at_ms },
        // (each kind's as `byKind`: `kinds` is a key `show` leaves out)
        "firstByte": s.first_byte.as_ref().map(|f| serde_json::json!({
            "share": f.share, "count": f.count, "byKind": f.kinds,
        })),
        "sizes": s.sizes,
        "statuses": s.statuses,
        "prefixes": s.prefixes,
    });
    // (absent, never 0, for a run that said nothing of its connections)
    if let (Some(n), Some(m)) = (s.connections, v.as_object_mut()) {
        m.insert("connections".into(), n.into());
    }
    // what is there, as it is there (34.7.0): absent otherwise
    if let Some(ms) = e.failed_ms {
        v["errors"]["failedMs"] = ms.into();
    }
    if !e.transport_causes.is_empty() {
        v["errors"]["transportCauses"] = serde_json::json!(e.transport_causes);
    }
    if let Some(n) = s.bytes.read_again {
        v["bytes"] = serde_json::json!({ "readAgain": n });
    }
    if let Some(l) = &s.listing {
        v["listing"] = serde_json::json!(l);
    }
    if let Some(m) = s.in_flight.mean {
        v["inFlight"]["mean"] = m.into();
    }
    v
}

/// The run's header as `show -f json` writes it (`run`), with what the
/// folder's index knows of it: the program's exit code (`exitCode`, when
/// sonde ran it and saw it end), and `empty` when nothing reached sonde
/// (the run recorded no request). 36.0. Not `all`: what the program is
/// and how it ended, not how it was recorded (`verify` says that again).
pub(super) fn run_json(
    header: &sonde_analysis::run::RunHeader,
    file: &Path,
    empty: bool,
    all: bool,
) -> serde_json::Value {
    let mut v = serde_json::to_value(header).unwrap_or_default();
    if let Some(m) = v.as_object_mut() {
        if !all {
            for k in RECORDED_HOW {
                m.remove(k);
            }
        }
        if let Some(code) = sonde_analysis::index::get(file).exit {
            m.insert("exitCode".into(), code.into());
        }
        if empty {
            m.insert("empty".into(), true.into());
        }
    }
    v
}

/// How a run was recorded, which `show -f json`'s `run` says only with
/// `--all` (36.0).
const RECORDED_HOW: [&str; 12] = [
    "format",
    "version",
    "sonde",
    "url",
    "region",
    "pathStyle",
    "caFile",
    "tls",
    "policy",
    "programStart",
    "heldFindings",
    "poolBefore",
];

/// `v` without [`LEFT_OUT`], at any depth.
pub(super) fn lean(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            for k in LEFT_OUT {
                m.remove(k);
            }
            m.values_mut().for_each(lean);
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(lean),
        _ => {}
    }
}

/// A diagnosis as `show -f json` writes it: what an agent acts on, with no
/// join to make. Its head finding's `kind` and `text`, why the project
/// keeps any of its findings (`expected`, by identity), what acting on it
/// saves, and each of its findings, the headline first, with where its
/// requests were sent from (`at`, each with its line of code) and the `fix`
/// for the SDK that sent them (`members`). `all` adds its other findings
/// said (`also`), the readings behind its saving, and its findings by place
/// (`findings`, `serial`).
fn diagnosis_json(
    d: &sonde_analysis::fixes::Diagnosis,
    a: &Analysis,
    all: bool,
    cwd: Option<&Path>,
) -> serde_json::Value {
    let mut v = serde_json::to_value(d).unwrap_or_default();
    let Some(m) = v.as_object_mut() else {
        return v;
    };
    m.remove("rest");
    if !all {
        m.remove("findings");
        m.remove("serial");
    }
    let Some(head) = d.findings.first().and_then(|&i| a.observations.get(i)) else {
        return v;
    };
    m.insert("kind".into(), head.kind.clone().into());
    let also = super::fixloop::also_of(a, d);
    if all && !also.is_empty() {
        m.insert("also".into(), also.into());
    }
    let expected: serde_json::Map<String, serde_json::Value> = d
        .findings
        .iter()
        .filter_map(|&i| a.observations.get(i))
        .filter_map(|o| Some((o.identity.clone(), o.expected.clone()?.into())))
        .collect();
    if !expected.is_empty() {
        m.insert("expected".into(), expected.into());
    }
    // what an agent acts on, by default: what each member says, where and
    // its fix; the readings behind its saving with --all (36.0)
    if !all {
        for k in ["also", "savingText", "basis", "simulated", "atOnce"] {
            m.remove(k);
        }
    }
    let text = all.then(|| head.text.clone());
    // every finding of it with its own lines and fix, the headline first:
    // acting on the headline alone leaves the others (35.0); the headline's
    // are not said twice (36.0: also as the diagnosis's `at` and `fix`)
    let members: Vec<serde_json::Value> = d
        .findings
        .iter()
        // (requests one after another the others' fix leaves fewer than
        // two of: no change of their own to make)
        .filter(|&&i| !(d.moot && Some(i) == d.serial))
        .filter_map(|&i| a.observations.get(i))
        .map(|o| {
            let mut x = serde_json::json!({
                "identity": o.identity,
                "kind": o.kind,
                "text": o.text,
            });
            // (a fault: seen in this run, or what has to happen for it)
            if let Some(seen) = o.seen {
                x["seen"] = seen.into();
            }
            if let Some(needs) = &o.needs {
                x["needs"] = needs.en().into();
            }
            // (null when the run names no place: --no-callers, a log)
            let at = callers_json(o, cwd);
            x["at"] = if at.is_empty() {
                serde_json::Value::Null
            } else {
                at.into()
            };
            if let Some(fix) = fix_of(o, a) {
                x["fix"] = serde_json::json!(fix);
            }
            // (who can make it: the code, a setting, or no one but the library)
            if let Some(mend) = &o.mend {
                x["mend"] = serde_json::json!(mend);
            }
            x
        })
        .collect();
    m.insert("members".into(), members.into());
    // the headline's text is `members[0].text` (36.0: said twice by default)
    if let Some(text) = text {
        m.insert("text".into(), text.into());
    }
    v
}

/// A finding's fix for the SDK that sent its requests (the run's, when its
/// own do not say).
fn fix_of<'a>(
    o: &'a sonde_analysis::episode::Observation,
    a: &Analysis,
) -> Option<&'a sonde_analysis::fixes::Fix> {
    sonde_analysis::fixes::for_sdk(&o.fixes, o.sdk.as_deref().or(a.sdk.as_deref()))
}

/// A finding as `show --all -f json` writes it: whole, every operation and
/// each SDK's fix, and its callers with their lines of code.
fn finding_json(o: &sonde_analysis::episode::Observation, cwd: Option<&Path>) -> serde_json::Value {
    let mut v = serde_json::to_value(o).unwrap_or_default();
    if let Some(m) = v.as_object_mut() {
        m.insert("operationsTotal".into(), o.episodes.len().into());
        if let Some(needs) = &o.needs {
            m.insert("needs".into(), needs.en().into());
        }
        let callers = callers_json(o, cwd);
        if !callers.is_empty() {
            m.insert("callers".into(), callers.into());
        }
    }
    v
}

/// A finding's callers, each with its line of code read from the folder the
/// program ran in (`cwd`, none for a run not recorded here), when the file
/// is program source inside it: the run names both, and may be someone
/// else's ([`sonde_analysis::code::line`]).
fn callers_json(
    o: &sonde_analysis::episode::Observation,
    cwd: Option<&Path>,
) -> Vec<serde_json::Value> {
    o.callers
        .iter()
        .map(|caller| {
            let mut c = serde_json::to_value(caller).unwrap_or_default();
            if let (Some(file), Some(line), Some(m)) =
                (caller.file.as_deref(), caller.line, c.as_object_mut())
            {
                // a place in code is its file, line and function (36.0: and
                // `place` again); a log's caller, an IAM principal, is `place`
                m.remove("place");
                if let Some(code) = sonde_analysis::code::line(cwd, file, line) {
                    m.insert("code".into(), code.into());
                }
            }
            c
        })
        .collect()
}

/// The change since the run before as `show -f json` writes it: none for a
/// program's first run (nothing compared: its findings, all new, are the
/// plan; a trial's against the program's trial before are compared).
/// Each finding is said once, in `findings`, with the requests it saved
/// (`savedRequests`) beside what was predicted; the run's time once, in the
/// change (`wallMs`, `noiseMs`, `withinNoise`); the change keeps the figures, and each kind of request and
/// prefix that moved when they are asked for (`moved`: `--since`, `--all`),
/// as the text says them. `check` writes its run against its baseline so
/// too (36.0: one comparison).
pub(super) fn since_json(
    since: Option<&sonde_analysis::fixloop::SinceLast>,
    moved: bool,
) -> serde_json::Value {
    let Some(s) = since.filter(|s| compared(s)) else {
        return serde_json::Value::Null;
    };
    let mut v = serde_json::to_value(s).unwrap_or_default();
    // in a word, as `run --verdict` exits with it (`--since` names a run of
    // its own choosing: the same reading)
    v["verdict"] = sonde_analysis::fixloop::verdict(Some(s)).label().into();
    if let Some(c) = v.get_mut("change").and_then(|c| c.as_object_mut()) {
        for k in ["findings", "resolved", "appeared", "latency"] {
            c.remove(k);
        }
        if !moved {
            c.remove("groups");
            c.remove("prefixes");
            // what moved, the most of it
            if let Some(s) = c.get_mut("steps").and_then(|s| s.as_array_mut()) {
                s.retain(|s| s["moved"] != "same");
                s.truncate(MOST_STEPS);
            }
        }
        for s in c
            .get_mut("steps")
            .and_then(|s| s.as_array_mut())
            .into_iter()
            .flatten()
        {
            if let Some(s) = s.as_object_mut() {
                s.remove("phrases");
            }
        }
    }
    for f in v
        .get_mut("findings")
        .and_then(|f| f.as_array_mut())
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_object_mut())
    {
        // (the phrase is in `savedText`; `predicted` beside what was measured)
        f.remove("saved");
        if !f.contains_key("savedRequests") {
            f.remove("predicted");
        }
        // (a finding compared by `check` carries its level and phrases: the
        // app's; `text` says it here)
        f.remove("level");
        f.remove("phrases");
        if let Some(w) = f.get_mut("was").and_then(|w| w.as_object_mut()) {
            w.remove("phrases");
        }
    }
    v
}

/// The steps `since` has of two runs, unless all are asked for.
const MOST_STEPS: usize = 8;
/// The nodes of its paths `show -f json` says without `--all`.
const MOST_NODES: usize = 12;

/// Whether a run was compared with another (or said why not: it failed,
/// nothing reached sonde): `since` is null otherwise.
fn compared(s: &sonde_analysis::fixloop::SinceLast) -> bool {
    s.previous.is_some()
        || s.failed.is_some()
        || s.empty
        || s.all_failed
        || s.incomplete
        || s.unsaved.is_some()
        || s.findings
            .iter()
            .any(|f| f.state != sonde_analysis::fixloop::State::New)
}

/// Why `since` is null, said (`sinceMissing`, and in the text): no run
/// before of the program where sonde looked (its history, and beside the
/// run), or a run that is no program's. None when it is not null. 36.0.
pub(super) fn since_missing(
    s: &Sonde,
    file: &Path,
    header: &sonde_analysis::run::RunHeader,
    since: Option<&sonde_analysis::fixloop::SinceLast>,
) -> Option<String> {
    if since.is_some_and(compared) {
        return None;
    }
    if sonde_analysis::program::key_of(header).is_none() || !header.is_recording() {
        return Some(
            "not a run of a program sonde ran (an import, a replay, a trial, a proxy left listening): compared with none"
                .into(),
        );
    }
    if since.is_none() {
        return Some("a trial's run of another command: compared with none".into());
    }
    let canon = |p: &Path| {
        p.canonicalize()
            .or_else(|_| std::path::absolute(p))
            .unwrap_or_else(|_| p.to_path_buf())
    };
    let history = canon(&super::fixloop::history_of(s, file));
    let beside = sonde_analysis::fixloop::folder_of(&canon(file));
    Some(if history == beside {
        format!("no run before of this program in {}", history.display())
    } else {
        format!(
            "no run before of this program in {} or beside this run in {}",
            history.display(),
            beside.display()
        )
    })
}

/// The command that records the program again, to see a fix work: as it
/// was run (`sonde run --url URL -- python3 etl.py`, `-e NAME`, `--demo`,
/// in the folder it ran in, under the policy and with the TLS it was
/// recorded with), and a run written with `-o` written beside it
/// again under the next name (`footer1.sonde`, then `footer2.sonde`). None
/// for a run that is no program's (an import, a replay).
/// A trial's run (in the `trials` folder beside its clean run): the clean
/// run, and the fault as `--trial=` names it (`slowdown:3` for one pressed
/// harder, as its file's name says). Recorded again, it is the clean run's
/// command under that fault, never a run written into `trials`.
fn trial_source(file: &Path, header: &sonde_analysis::run::RunHeader) -> Option<(PathBuf, String)> {
    let scenario = header.scenario.as_deref()?;
    let of = header.trial_of.as_deref()?;
    // what a file says is a name in the folder above its `trials`, never a
    // path (a received run's `../x` or `/x` names nothing here)
    let trials = file.parent()?;
    if trials.file_name()? != "trials"
        || Path::new(of).file_name().and_then(|n| n.to_str()) != Some(of)
        || of.contains(['/', '\\'])
    {
        return None;
    }
    let clean = trials.parent()?.join(of);
    let stem = file.file_name()?.to_string_lossy();
    let stem = stem.strip_suffix(".sonde").unwrap_or(&stem);
    let clean_stem = of.strip_suffix(".sonde").unwrap_or(of);
    let times = stem
        .strip_prefix(clean_stem)
        .and_then(|r| r.strip_prefix('.'))
        .and_then(|r| r.strip_prefix(scenario))
        .and_then(|r| r.strip_prefix('-'))
        .and_then(|r| r.strip_suffix('x'))
        .and_then(|n| n.parse::<u32>().ok());
    let fault = match times {
        Some(n) => format!("{scenario}:{n}"),
        None => scenario.to_string(),
    };
    clean.is_file().then_some((clean, fault))
}

/// The scenarios of the run's last trial it did not survive, as `--trial=`
/// names them (`slowdown:3` for one asked to press harder): what `verify`
/// tries again, so a fix of what broke is seen to hold.
fn faults_to_retry(trials: &[sonde_analysis::trial::Trial]) -> Vec<String> {
    trials
        .iter()
        .filter(|t| {
            use sonde_analysis::trial::Standing;
            matches!(t.standing, Standing::Broke | Standing::Degraded)
        })
        .map(|t| match t.times {
            Some(n) => format!("{}:{n}", t.scenario),
            None => t.scenario.clone(),
        })
        .collect()
}

/// What records `file` again, with what its trials did not survive:
/// `show`'s and `check`'s `verify`.
pub(super) fn verify_of(
    s: &Sonde,
    file: &Path,
    header: &sonde_analysis::run::RunHeader,
    trials: &[sonde_analysis::trial::Trial],
    dirs: bool,
) -> Option<String> {
    verify_command(s, file, header, &faults_to_retry(trials), dirs)
}

/// Whether a run's command is a program's (not an import's or a replay's).
fn of_a_program(command: &str) -> bool {
    sonde_analysis::program::program_key(Some(command)).is_some()
        && !command.starts_with(sonde_analysis::program::LOGS_OF)
}

/// Why a run has no `verify` (`verifyMissing`): a program's run whose
/// command came from elsewhere with a value hidden, and is not known here as
/// typed; or a run no command records again (an import, a replay, a run of
/// no command), with what does instead (38.0: an import's said nothing).
pub(super) fn verify_missing(
    s: &Sonde,
    header: &sonde_analysis::run::RunHeader,
) -> Option<&'static str> {
    let Some(command) = header.command.as_deref() else {
        return Some(NO_COMMAND_WHY);
    };
    if command.starts_with(sonde_analysis::program::LOGS_OF) {
        return Some(LOGS_WHY);
    }
    if command.starts_with("imported from ") {
        return Some(IMPORT_WHY);
    }
    if command.starts_with("replay of ") {
        return Some(REPLAY_WHY);
    }
    if !of_a_program(command) {
        return Some(NO_COMMAND_WHY);
    }
    sonde_analysis::typed::to_run(&s.paths().runs(), header).err()
}

/// `verifyMissing` of an import of a file of logs.
const IMPORT_WHY: &str = "an import is no program's run: record the program with `sonde run -- <command>`, or import the next period's logs (`sonde import FILE`) and compare them with `--since`";
/// `verifyMissing` of an import of the logs where they are delivered.
const LOGS_WHY: &str = "an import of the logs where they are delivered: after a change has shipped, the same `sonde import s3://…` reads what arrived since";
/// `verifyMissing` of a replay.
const REPLAY_WHY: &str = "a replay: `sonde replay` of the run it replayed sends it again";
/// `verifyMissing` of a run of no command (`run --listen`).
const NO_COMMAND_WHY: &str = "the run has no command (`sonde run --listen`): record the program with `sonde run -- <command>`";

/// How a command sonde prints runs sonde: `sonde` when a `sonde` is on
/// PATH, else this binary by its path (37.0: `sonde` whatever, and a binary
/// run by its path printed a `verify` that failed with 127).
pub(super) fn sonde_word() -> String {
    let exe = if cfg!(windows) { "sonde.exe" } else { "sonde" };
    let on_path = std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(exe).is_file()));
    match std::env::current_exe() {
        Ok(me) if !on_path => {
            sonde_analysis::program::shell_join(&[me.to_string_lossy().into_owned()])
        }
        _ => "sonde".into(),
    }
}

pub(super) fn verify_command(
    s: &Sonde,
    path: &Path,
    header: &sonde_analysis::run::RunHeader,
    faults: &[String],
    dirs: bool,
) -> Option<String> {
    let kept = header.command.as_deref()?;
    // the tour's runs: the tour again
    if let Some(rest) = kept.strip_prefix("sonde run") {
        return Some(format!("{} run{rest}", sonde_word()));
    }
    if !of_a_program(kept) {
        return None;
    }
    // as typed, when recorded here: the file hides its secrets, and a
    // command from elsewhere that hides one is not said with `…` in its
    // place ([`verify_missing`])
    let command = sonde_analysis::typed::to_run(&s.paths().runs(), header)
        .ok()
        .flatten()?;
    let mut args = vec![format!("{} run", sonde_word())];
    args.extend(super::record::store_args(header));
    let project = folder_project(header);
    // (a name sonde.toml's [program] gives it already is not said again)
    if let Some(n) = header.name.as_deref()
        && project
            .as_ref()
            .and_then(|p| p.file.program.name.as_deref())
            .is_none_or(|own| own.trim() != n.trim())
    {
        args.push(format!(
            "--name {}",
            sonde_analysis::program::shell_join(&[n.into()])
        ));
    }
    args.extend(policy_arg(header, project.as_ref(), !faults.is_empty()));
    if header.tls {
        args.push("--tls".into());
    }
    // a name free now, and `--force`: the same command run again (an
    // agent retries) writes over the run it wrote before, not refused 64
    // as a file that is there (38.0); its run before is `--since`'s, apart
    if let Some(out) = next_beside(s, path) {
        args.push(format!(
            "-o {} --force",
            sonde_analysis::program::shell_join(&[out.to_string_lossy().into_owned()])
        ));
    }
    // what its trial did not survive, tried again with the run
    if !faults.is_empty() {
        args.push(super::run::trial_arg(faults));
    }
    // the verdict against this run, its exit code the answer (36.0); a
    // trial's runs say theirs as verdicts of their own. Against this run by
    // name (37.0: the program's newest run anywhere, another folder's too);
    // not in a pull request's comment, whose runner's file is no reader's
    if faults.is_empty() {
        args.push("--verdict".into());
    }
    // (one that failed or is not whole is none to compare with: the
    // program's run before it that ended whole, else the one sonde finds)
    let against = if header.incomplete || sonde_analysis::fixloop::failed(path).is_some() {
        sonde_analysis::program::key_of(header).and_then(|k| {
            sonde_analysis::fixloop::previous_run(
                &super::fixloop::history_of(s, path),
                &k,
                header,
                path,
            )
        })
    } else {
        Some(path.to_path_buf())
    };
    if faults.is_empty()
        && dirs
        && let Some(against) = against
    {
        let this = std::path::absolute(&against).unwrap_or(against);
        args.push(format!(
            "--since {}",
            sonde_analysis::program::shell_join(&[this.to_string_lossy().into_owned()])
        ));
    }
    // where this run's history is, and its endpoint, when not where sonde
    // looks by itself: run elsewhere, the run before is found (36.0)
    // (not in a pull request's comment: the runner's folders are no reader's)
    if dirs {
        args.extend(dirs_args(s, header));
    }
    args.push(format!("-- {command}"));
    Some(args.join(" "))
}

/// `--data-dir D` when the data directory (the runs, each program's
/// history) is not the platform's, and `--config-dir C` when the
/// configuration a run's endpoint (`-e NAME`) is in is not: what a command
/// run in another shell, without this one's variables or flags, needs to
/// find the run before and the store.
fn dirs_args(s: &Sonde, header: &sonde_analysis::run::RunHeader) -> Vec<String> {
    let platform = sonde_core::Paths::platform();
    let same = |a: &Path, b: &Path| {
        let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        canon(a) == canon(b)
    };
    let quoted = |p: &Path| {
        let p = p
            .canonicalize()
            .or_else(|_| std::path::absolute(p))
            .unwrap_or_else(|_| p.to_path_buf());
        sonde_analysis::program::shell_join(&[p.to_string_lossy().into_owned()])
    };
    let mut out = Vec::new();
    let paths = s.paths();
    if !same(&paths.data_dir, &platform.data_dir) {
        out.push(format!("--data-dir {}", quoted(&paths.data_dir)));
    }
    let configured = !matches!(header.endpoint.as_str(), "" | "demo" | super::ADHOC);
    if configured && !same(&paths.config_dir, &platform.config_dir) {
        out.push(format!("--config-dir {}", quoted(&paths.config_dir)));
    }
    out
}

/// The sonde.toml of the folder a run ran in, read: what `sonde run` there
/// takes without a flag.
fn folder_project(
    header: &sonde_analysis::run::RunHeader,
) -> Option<sonde_analysis::project::Project> {
    header
        .cwd
        .as_deref()
        .and_then(|d| sonde_analysis::code::local_dir(Path::new(d)))
        .and_then(|d| sonde_analysis::project::find(&d))
        .and_then(|f| sonde_analysis::project::read(&f).ok())
}

/// `--policy P` for a run recorded under a policy `sonde run` would not
/// choose by itself in the folder it ran in (`[record] policy` of its
/// sonde.toml, else no-delete when it tries faults, else allow): recorded
/// again without it, the program would be let do more, or less. None for a
/// run that does not say (before 33.0), or names no policy sonde has.
fn policy_arg(
    header: &sonde_analysis::run::RunHeader,
    project: Option<&sonde_analysis::project::Project>,
    trying: bool,
) -> Option<String> {
    use sonde_proxy::Policy;
    let recorded = Policy::named(header.policy.as_deref()?)?;
    let own = project.and_then(|p| p.policy).unwrap_or(if trying {
        Policy::NoDelete
    } else {
        Policy::Allow
    });
    (recorded != own).then(|| format!("--policy {}", recorded.name()))
}

/// Where a run written with `-o` (outside the runs folder) is written
/// again: beside it, its name's last number one more (`footer1.sonde`,
/// `footer2.sonde`), else `-2` (`etl.sonde`, `etl-2.sonde`), a name not
/// taken. None for a run in the runs folder.
fn next_beside(s: &Sonde, path: &Path) -> Option<PathBuf> {
    let path = std::path::absolute(path).ok()?;
    let dir = sonde_analysis::fixloop::folder_of(&path);
    let runs = s.paths().runs();
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if canon(&dir) == canon(&runs) {
        return None;
    }
    // (the folder as the system names it: the trial's `next:` and the run's
    // `verify` say one path, macOS's /var being /private/var)
    let real = path
        .parent()
        .map(canon)
        .zip(path.file_name())
        .map_or(path.clone(), |(d, n)| d.join(n));
    free_beside(&real)
}

/// The next name beside `path` not taken: its name's last number one more
/// (`footer1.sonde`, `footer2.sonde`), else `-2` (`etl.sonde`,
/// `etl-2.sonde`), of its kind (`report-2.html`).
pub(super) fn free_beside(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    // its kind kept: `etl.sonde`, `report.html` (a name without one, as it is)
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name.as_str(), String::new()),
    };
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (base, mut n) = match stem[stem.len() - digits..].parse::<u64>() {
        Ok(n) if digits > 0 => (stem[..stem.len() - digits].to_string(), n + 1),
        _ => (format!("{stem}-"), 2),
    };
    loop {
        // (beside it as it was named: `mine.txt`'s is `mine-2.txt`)
        let p = path.with_file_name(format!("{base}{n}{ext}"));
        if !p.exists() {
            return Some(p);
        }
        n += 1;
    }
}
