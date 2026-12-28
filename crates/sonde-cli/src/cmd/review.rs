//! `sonde review`: a run as a case for an agent the user names, and what the
//! agent claims held to the recording ([`sonde_analysis::review`]). Sonde
//! sends the case nowhere itself: it goes to standard output, or to the
//! standard input of the command given.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use sonde_analysis::review::{self, Review, Standing};
use sonde_analysis::run::Keep;
use sonde_analysis::trial::{self, Trial};
use sonde_analysis::view::Analysis;
use sonde_core::Sonde;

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
    let mut run = super::runs::read(&file, Keep::AnalysisAndLogs)?;
    let key = sonde_analysis::program::key_of(&run.header);
    let trials = trial::load_with_history(&file, key.as_deref());
    // (a run from elsewhere names its folder itself: none of this machine's
    // files are read for it)
    let here = sonde_analysis::index::recorded_in(&s.paths().runs(), &file);
    let dir = (run.header.cwd.clone().map(PathBuf::from)).filter(|_| here && !a.redact);
    let answer = match (&a.with, &a.answer) {
        (None, Some(f)) => read_answer(f)?,
        (with, _) => {
            let prices = request_prices_for(s, &run.header.endpoint);
            let verdicts: &[Trial] = if a.redact { &[] } else { &trials };
            if a.redact {
                sonde_analysis::report::redact(&mut run);
            }
            let mut case = {
                let mut analysis = Analysis::of(&run, &prices);
                sonde_analysis::program::mark_expected(
                    &mut analysis.observations,
                    &super::check::expect_of(&run.header),
                );
                review::case(&run, &analysis, verdicts, dir.as_deref())
            };
            let Some(with) = with else {
                case.truncate(case.trim_end().len());
                println!("{case}");
                eprintln!(
                    "sonde: this went nowhere: give it to an agent with `--with COMMAND`, or hold an answer to the run with `--answer FILE`"
                );
                return Ok(0);
            };
            ask(with, case).await?
        }
    };
    let claims = review::claims(&answer).map_err(|why| {
        super::bad_data(format!(
            "the answer is not the JSON the case asks for: {why}"
        ))
    })?;
    let by = a
        .with
        .as_deref()
        .and_then(sonde_analysis::program::program_name);
    let mut judged = review::judge(&run, dir.as_deref(), &trials, claims.clone(), by.clone());
    if a.prove {
        let more = prove(s, &file, &run.header, &judged).await?;
        if !more.is_empty() {
            let all: Vec<Trial> = trials.iter().chain(&more).cloned().collect();
            judged = review::judge(&run, dir.as_deref(), &all, claims, by);
        }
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
            if let Some(name) = judged.claims.iter().find_map(|c| c.trial.as_deref())
                && !a.prove
            {
                println!(
                    "{}",
                    paint(
                        &format!(
                            "next: `--prove` runs the program again under `{name}`, which would settle it"
                        ),
                        "2",
                        color
                    )
                );
            }
        }
    }
    Ok(0)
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

/// The case given to `with` on its standard input, and what it answered.
async fn ask(with: &str, case: String) -> anyhow::Result<String> {
    let words = sonde_analysis::program::shell_argv(with);
    let Some((program, args)) = words.split_first().filter(|(p, _)| !p.is_empty()) else {
        return Err(super::usage("--with needs a command"));
    };
    let program = program.clone();
    let mut child = std::process::Command::new(&program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| {
            anyhow::Error::new(super::Failed {
                text: format!("cannot start {program}: {e}"),
                code: "cannot-start",
                hint: Some("--with takes a command as you would type it".into()),
            })
        })?;
    eprintln!(
        "asking {program}: {} of case",
        sonde_fmt::bytes(case.len() as u64)
    );
    let out = tokio::task::spawn_blocking(move || {
        // written beside the reading: one that answers before it has read
        // all of it is not waited for with its pipe full
        let stdin = child.stdin.take();
        let writing = std::thread::spawn(move || {
            if let Some(mut i) = stdin {
                let _ = i.write_all(case.as_bytes());
            }
        });
        let out = child.wait_with_output();
        let _ = writing.join();
        out
    })
    .await??;
    if !out.status.success() {
        return Err(anyhow::Error::new(super::Failed {
            text: format!(
                "{program} ended with {}, and answered nothing sonde takes",
                out.status
            ),
            code: "failed",
            hint: Some("run the command by itself first".into()),
        }));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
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
        }
        for (f, to) in (c.facts.iter()).zip(of["facts"].as_array_mut().into_iter().flatten()) {
            to["text"] = f.text.en().into();
        }
        let because: Vec<String> = c.because.iter().map(|b| b.en()).collect();
        if !because.is_empty() {
            of["because"] = because.join("; ").into();
        }
    }
    v
}

/// A review as text: how many of each, then each claim with what it rests on.
pub(super) fn lines(r: &Review, color: bool) -> Vec<String> {
    let by =
        r.by.as_deref()
            .map(|b| format!(" by {b}"))
            .unwrap_or_default();
    if r.claims.is_empty() {
        return vec![paint(
            &format!("Review{by}: nothing said to be wrong"),
            "1",
            color,
        )];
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
                out.push(format!("             {}", c.why.replace('\n', " ")));
            }
            if !c.change.is_empty() {
                out.push(format!(
                    "             change: {}",
                    c.change.replace('\n', " ")
                ));
            }
            if !c.places.is_empty() {
                out.push(detail(format!("at {}", c.places.join(", "))));
            }
        }
        for f in &c.facts {
            let mark = match (f.holds, f.untold) {
                (true, _) => "✓",
                (_, true) => "?",
                _ => "✗",
            };
            out.push(detail(format!("{mark} {}", f.text.en())));
        }
        if !c.because.is_empty() {
            let all: Vec<String> = c.because.iter().map(|b| b.en()).collect();
            out.push(detail(all.join("; ")));
        }
    }
    out
}
