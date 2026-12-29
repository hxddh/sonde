//! `sonde review`: a run as a case for an agent the user names, and what the
//! agent claims held to the recording ([`sonde_analysis::review`]). Sonde
//! sends the case nowhere itself: it goes to standard output, or to the
//! standard input of the command given.

use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use sonde_analysis::review::after::{self, By, Now, Since};
use sonde_analysis::review::{self, Claim, Review, Standing};
use sonde_analysis::run::{Keep, RunFile};
use sonde_analysis::trial::{self, Trial};
use sonde_analysis::view::Analysis;
use sonde_core::Sonde;
use sonde_core::process::Unanswered;

use super::record::{paint, project_name, request_prices_for, which_run};
use crate::output::{self, Format};

#[derive(Args)]
pub struct ReviewArgs {
    /// The run (default: as `show` takes it).
    file: Option<PathBuf>,
    /// The command that judges it: the case on its standard input, JSON on
    /// its standard output (`--with "claude -p"`). Without it the case is
    /// printed, and goes nowhere.
    #[arg(long, value_name = "COMMAND", conflicts_with = "answer")]
    with: Option<String>,
    /// An answer had another way, held to the run: a file, or `-`.
    #[arg(long, value_name = "FILE")]
    answer: Option<PathBuf>,
    /// Bucket and key names as tokens, and no code nor output in the case.
    #[arg(long)]
    redact: bool,
    /// Run the program again under each trial a claim names, to prove it.
    #[arg(long)]
    prove: bool,
    /// An earlier run that was reviewed: which of its claims this run, of
    /// the program as it is now, still has. The recording and its trials
    /// tell some of them; an agent (`--with`) is asked about all.
    #[arg(long, value_name = "RUN")]
    since: Option<PathBuf>,
    /// The folder the program's code is in, where the run does not say: one
    /// recorded on another machine, or moved.
    #[arg(long, value_name = "FOLDER", conflicts_with = "redact")]
    code: Option<PathBuf>,
    /// How long the command given with `--with` may take to answer, in
    /// seconds; then it is ended.
    #[arg(long, value_name = "SECONDS", default_value_t = 600,
          value_parser = clap::value_parser!(u64).range(1..=86_400))]
    timeout: u64,
    /// The format written: text or json.
    #[arg(
        long,
        short = 'f',
        value_enum,
        default_value_t,
        hide_possible_values = true
    )]
    format: Format,
}

pub async fn run(s: &Arc<Sonde>, a: &ReviewArgs) -> anyhow::Result<i32> {
    let asks = a.with.is_some() || a.answer.is_some();
    if a.prove && !asks {
        return Err(super::usage_hint(
            "--prove proves an answer's claims",
            "give the command that answers: `--with \"claude -p\"`, or `--answer FILE`",
        ));
    }
    let file = match &a.file {
        Some(f) => super::runs::resolve(s, f),
        None => {
            let (file, why) = which_run(s, project_name().as_deref())?;
            eprintln!("reviewing {why}");
            file
        }
    };
    if !file.exists() {
        return Err(super::runs::no_such_run(s, &file));
    }
    let run = super::runs::read(&file, Keep::AnalysisAndLogs)?;
    let key = sonde_analysis::program::key_of(&run.header);
    let trials = trial::load_with_history(&file, key.as_deref());
    // (a run from elsewhere names its folder itself: none of this machine's
    // files are read for it)
    let here = sonde_analysis::index::recorded_in(&s.paths().runs(), &file);
    let dir = match &a.code {
        Some(d) if !d.is_dir() => {
            return Err(super::usage(format!(
                "--code {}: no such folder",
                d.display()
            )));
        }
        // (a run may name no folder relative to where sonde stands; the user may)
        Some(d) => Some(std::path::absolute(d)?),
        None => (run.header.cwd.clone().map(PathBuf::from)).filter(|_| here && !a.redact),
    };
    let dir = dir.as_deref();
    let earlier = match &a.since {
        Some(f) => Some(earlier(s, f, &file)?),
        None => None,
    };
    let by = a
        .with
        .as_deref()
        .and_then(sonde_analysis::program::program_name);
    let judge = |run: &RunFile, trials: &[Trial], claims: Vec<Claim>| {
        review::judge(run, dir, trials, claims, by.clone())
    };
    let (mut judged, answer) = if let Some(f) = &a.answer {
        let answer = review::claims(&read_answer(f)?).map_err(no_answer)?;
        (judge(&run, &trials, answer.claims.clone()), answer)
    } else if a.with.is_none() && earlier.is_some() {
        // the recording and the trials alone; a review made before is kept
        let kept = review::load(&file);
        let judged = kept.unwrap_or_else(|| judge(&run, &trials, Vec::new()));
        (judged, review::Answer::default())
    } else {
        let mut case = {
            let prices = request_prices_for(s, &run.header.endpoint);
            let verdicts: &[Trial] = if a.redact { &[] } else { &trials };
            let made;
            let of = match a.redact {
                true => {
                    let mut tokens = super::runs::read(&file, Keep::AnalysisAndLogs)?;
                    sonde_analysis::report::redact(&mut tokens);
                    made = tokens;
                    &made
                }
                false => &run,
            };
            let mut analysis = Analysis::of(of, &prices);
            sonde_analysis::program::mark_expected(
                &mut analysis.observations,
                &super::check::expect_of(&of.header),
            );
            let asked = review::Asked {
                dir,
                named: a.code.is_some(),
                words: None,
            };
            review::case(of, &analysis, verdicts, asked)
        };
        case.about.redacted = a.redact;
        if let Some(asks) = earlier.as_ref().and_then(|e| after::ask(&e.review)) {
            case.text.push_str(&asks);
            case.about.bytes = case.text.len();
        }
        let Some(with) = &a.with else {
            println!("{}", case.text.trim_end());
            eprintln!("{}", case.about.line());
            eprintln!(
                "sonde: this went nowhere: give it to an agent with `--with COMMAND`, or hold an answer to the run with `--answer FILE`"
            );
            return Ok(0);
        };
        let argv = sonde_analysis::program::shell_argv(with);
        let Some(program) = argv.first().filter(|p| !p.is_empty()).cloned() else {
            return Err(super::usage("--with needs a command"));
        };
        eprintln!("asking {program}: {}", case.about.line());
        if !case.about.missing.is_empty() && !a.redact {
            eprintln!(
                "sonde: the code that sent these requests is not in it: {}. It judges better with it: `--code FOLDER` says where it is",
                case.about.missing.join(", ")
            );
        } else if case.about.code.is_empty() && !a.redact {
            eprintln!(
                "sonde: no code of the program is in it (its requests name none). It judges better with it: `--code FOLDER` says where it is"
            );
        }
        let limit = std::time::Duration::from_secs(a.timeout);
        let go = std::sync::atomic::AtomicBool::new(false);
        let ask = |text: &str| sonde_core::process::ask(&argv, text.to_string(), limit, &go, false);
        let put = || {
            review::put(
                &case.text,
                |claims| judge(&run, &trials, claims),
                ask,
                |step| eprintln!("{step}"),
            )
        };
        tokio::task::block_in_place(put)
            .map_err(|why| unanswered(&program, a.timeout, why))?
            .map_err(no_answer)?
    };
    for why in &answer.unread {
        eprintln!("sonde: a claim was left out, which is not as the case asks: {why}");
    }
    let mut all = trials;
    if a.prove {
        let more = prove(s, &file, &run.header, &judged).await?;
        if !more.is_empty() {
            all.extend(more);
            let again = judged.again;
            judged = judge(&run, &all, answer.claims.clone());
            judged.again = again;
        }
    }
    if let Some(e) = &earlier {
        judged.since = Some(after::follow(
            &e.name,
            &e.review,
            Some(&e.run),
            &run,
            dir,
            &all,
            &answer.before,
        ));
    }
    review::save(&file, &judged);
    match a.format {
        Format::Json => output::print_json(&serde_json::json!({
            "run": file.to_string_lossy(),
            "review": json(&judged),
        })),
        _ => {
            let color = std::io::stdout().is_terminal();
            for l in lines(&judged, color) {
                println!("{l}");
            }
            let next = if let Some(name) = judged.claims.iter().find_map(|c| c.trial.as_deref())
                && !a.prove
            {
                Some(format!(
                    "next: `--prove` runs the program again under `{name}`, which would settle it"
                ))
            } else if a.with.is_none()
                && a.answer.is_none()
                && judged.since.as_ref().is_some_and(|s| s.unknown > 0)
            {
                Some("next: `--with COMMAND` has an agent look at what is not known".into())
            } else if earlier.is_none() && judged.proven + judged.evidence > 0 {
                Some(format!(
                    "next: change the program, record it again, and `sonde review NEW --since {}` says which of these are gone",
                    sonde_analysis::program::shell_join(&[file.to_string_lossy().into_owned()])
                ))
            } else {
                None
            };
            if let Some(next) = next {
                println!("{}", paint(&next, "2", color));
            }
        }
    }
    Ok(0)
}

/// The run `--since` names, and what was claimed of it.
struct Earlier {
    name: String,
    review: Review,
    run: RunFile,
}

fn earlier(s: &Arc<Sonde>, f: &PathBuf, now: &Path) -> anyhow::Result<Earlier> {
    let file = super::runs::resolve(s, f);
    if !file.exists() {
        return Err(super::runs::no_such_run(s, &file));
    }
    if file.canonicalize().ok() == now.canonicalize().ok() {
        return Err(super::usage("--since names the run that is reviewed"));
    }
    let Some(review) = review::load(&file) else {
        return Err(super::usage_hint(
            format!("--since {}: it was never reviewed", file.display()),
            "review it first: `sonde review RUN --with \"claude -p\"`",
        ));
    };
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    Ok(Earlier {
        name: name.unwrap_or_default(),
        review,
        run: super::runs::read(&file, Keep::Analysis)?,
    })
}

fn no_answer(why: String) -> anyhow::Error {
    super::bad_data(format!(
        "the answer is not the JSON the case asks for: {why}"
    ))
}

fn unanswered(program: &str, limit: u64, why: Unanswered) -> anyhow::Error {
    let (text, code, hint) = match why {
        Unanswered::Start(e) => (
            format!("cannot start {program}: {e}"),
            "cannot-start",
            "--with takes a command as you would type it",
        ),
        Unanswered::Late => (
            format!("{program} gave no answer in {limit} s, and was ended"),
            "failed",
            "give it longer (`--timeout SECONDS`), or run the command by itself first",
        ),
        Unanswered::Failed(status, _) => (
            format!("{program} ended with {status}, and answered nothing sonde takes"),
            "failed",
            "run the command by itself first",
        ),
        Unanswered::Stopped => (format!("{program} was stopped"), "failed", ""),
    };
    anyhow::Error::new(super::Failed {
        text,
        code,
        hint: Some(hint.to_string()).filter(|h| !h.is_empty()),
    })
}

/// An answer from a file, or standard input.
fn read_answer(f: &Path) -> anyhow::Result<String> {
    if f.as_os_str() == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        return Ok(text);
    }
    std::fs::read_to_string(f).map_err(|e| super::usage(format!("--answer {}: {e}", f.display())))
}

/// The program run again under each trial the claims name and that it was
/// not put through yet: their verdicts.
async fn prove(
    s: &Sonde,
    file: &Path,
    header: &sonde_analysis::run::RunHeader,
    judged: &Review,
) -> anyhow::Result<Vec<Trial>> {
    let mut named: Vec<String> = Vec::new();
    for t in judged.claims.iter().filter_map(|c| c.trial.clone()) {
        if !named.contains(&t) {
            named.push(t);
        }
    }
    if named.is_empty() {
        eprintln!("sonde: no claim names a trial still to run");
        return Ok(Vec::new());
    }
    let Some(command) = super::show::verify_command(s, file, header, &named, true) else {
        eprintln!("sonde: no command to run it again by: nothing proved");
        return Ok(Vec::new());
    };
    let words = sonde_analysis::program::shell_argv(&command);
    let out = (words.iter().position(|w| w == "-o")).and_then(|i| words.get(i + 1));
    let Some(out) = out.map(PathBuf::from) else {
        eprintln!("sonde: nothing proved: `{command}` names no file for its run");
        return Ok(Vec::new());
    };
    eprintln!("proving: {command}");
    let mut c = tokio::process::Command::new(std::env::current_exe()?);
    c.args(&words[1..]).stdout(std::process::Stdio::null());
    if let Some(d) = header.cwd.as_deref().filter(|d| Path::new(d).is_dir()) {
        c.current_dir(d);
    }
    c.status().await?;
    Ok(trial::load(&out))
}

/// A review as `-f json` writes it: what the recording says, in words.
pub(super) fn json(r: &Review) -> serde_json::Value {
    let mut v = serde_json::json!(r);
    for (c, of) in r
        .claims
        .iter()
        .zip(v["claims"].as_array_mut().into_iter().flatten())
    {
        // (the picture is the app's)
        if let Some(of) = of.as_object_mut() {
            of.remove("picture");
            of.remove("named");
        }
        worded(&c.facts, &c.because, of);
    }
    if let Some(s) = &r.since {
        let to = v["since"]["claims"].as_array_mut().into_iter().flatten();
        for (c, of) in s.claims.iter().zip(to) {
            if let Some(of) = of.as_object_mut() {
                of.remove("before");
                of.remove("after");
            }
            worded(&c.facts, &c.because, of);
        }
    }
    v
}

/// Its phrases as English, and the facts without what they were made from.
fn worded(facts: &[review::Checked], because: &[trial::Said], of: &mut serde_json::Value) {
    for (f, to) in facts
        .iter()
        .zip(of["facts"].as_array_mut().into_iter().flatten())
    {
        to["text"] = f.text.en().into();
        if let Some(to) = to.as_object_mut() {
            to.remove("given");
        }
    }
    if !because.is_empty() {
        let all: Vec<String> = because.iter().map(|b| b.en()).collect();
        of["because"] = all.join("; ").into();
    }
}

/// What became of an earlier run's claims, as text.
fn since_lines(s: &Since, color: bool) -> Vec<String> {
    let mut out = vec![paint(
        &format!(
            "Of what was said of {}: {} gone, {} still there, {} not known",
            s.run, s.gone, s.still, s.unknown
        ),
        "1",
        color,
    )];
    if let Some(m) = &s.measured {
        out.push(paint(&format!("  {}", m.line()), "2", color));
    }
    let detail = |t: String| format!("             {}", paint(&t, "2", color));
    for c in &s.claims {
        let tone = match c.now {
            Now::Gone => "32",
            Now::Still => "31",
            Now::Unknown => "2",
        };
        let word = paint(&format!("{:<9}", c.now.label()), tone, color);
        out.push(format!("  {word}  {}", c.title));
        if !c.because.is_empty() {
            let all: Vec<String> = c.because.iter().map(|b| b.en()).collect();
            out.push(detail(all.join("; ")));
        }
        if c.by == Some(By::Agent) {
            out.push(detail(format!(
                "the agent says so, and its facts hold: {}",
                c.why
            )));
        }
        if c.now == Now::Still && !c.places.is_empty() {
            out.push(detail(format!("at {}", c.places.join(", "))));
        }
        out.extend(c.facts.iter().map(|f| detail(fact_line(f))));
    }
    out
}

fn fact_line(f: &review::Checked) -> String {
    let mark = match (f.holds, f.untold) {
        (true, _) => "✓",
        (_, true) => "?",
        _ => "✗",
    };
    format!("{mark} {}", f.text.en())
}

/// A review as text: how many of each, then each claim with what it rests on.
pub(super) fn lines(r: &Review, color: bool) -> Vec<String> {
    let by =
        r.by.as_deref()
            .map(|b| format!(" by {b}"))
            .unwrap_or_default();
    let since = r.since.as_ref().map(|s| since_lines(s, color));
    if r.claims.is_empty() {
        // (followed by the recording alone: nobody was asked for more)
        let mut out = match (&r.by, &since) {
            (None, Some(_)) => Vec::new(),
            (_, since) => {
                let new = if since.is_some() { " new" } else { "" };
                let text = format!("Review{by}: nothing{new} said to be wrong");
                vec![paint(&text, "1", color)]
            }
        };
        out.extend(since.into_iter().flatten());
        return out;
    }
    let mut out = vec![paint(
        &format!(
            "Review{by}: {} · {} proven, {} with evidence, {} unproven",
            output::count(r.claims.len(), "claim"),
            r.proven,
            r.evidence,
            r.unproven
        ),
        "1",
        color,
    )];
    for c in &r.claims {
        let tone = match c.standing {
            Standing::Proven => "31",
            Standing::Evidence => "33",
            Standing::Unproven => "2",
        };
        let word = paint(&format!("{:<9}", c.standing.label()), tone, color);
        out.push(format!("  {word}  {}", c.title));
        let detail = |t: String| format!("             {}", paint(&t, "2", color));
        if c.standing != Standing::Unproven {
            if !c.why.is_empty() {
                out.push(format!("             {}", c.why));
            }
            if !c.change.is_empty() {
                out.push(format!("             change: {}", c.change));
            }
            if !c.places.is_empty() {
                out.push(detail(format!("at {}", c.places.join(", "))));
            }
        }
        for f in &c.facts {
            out.push(detail(fact_line(f)));
        }
        if !c.because.is_empty() {
            let all: Vec<String> = c.because.iter().map(|b| b.en()).collect();
            out.push(detail(all.join("; ")));
        }
        if c.standing == Standing::Evidence && !c.shown {
            out.push(detail(
                "its facts are so; that harm comes of them is the agent's word".into(),
            ));
        }
    }
    out.extend(since.into_iter().flatten());
    out
}
