//! `sonde runs`: the recorded runs, newest first, and pruning old ones.

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Args, Subcommand};
use sonde_core::Sonde;

use crate::output::{self, Format};

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct RunsArgs {
    #[command(subcommand)]
    action: Option<Action>,
    #[command(flatten)]
    list: ListArgs,
}

#[derive(Args)]
struct ListArgs {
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

#[derive(Subcommand)]
enum Action {
    /// A program over its runs: what one commit, one read of a table takes, and since which run it is worse.
    Trend {
        /// The run it is up to (without one: the newest of this folder's program).
        run: Option<PathBuf>,
        /// The format written: text or json.
        #[arg(
            long,
            short = 'f',
            value_enum,
            default_value_t,
            hide_possible_values = true
        )]
        format: Format,
    },
    /// Delete all but the newest N of each program (baselines are kept): a dry run, unless --yes.
    Prune {
        /// How many of each program's newest runs to keep (one incomplete, failed or empty counts for none).
        #[arg(long, value_name = "N")]
        keep: usize,
        /// Delete the runs the dry run lists.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(serde::Serialize)]
struct Row {
    name: String,
    path: String,
    created: String,
    program: Option<String>,
    /// The command it ran, as it ran it: what tells two runs of a program apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    /// The program's name, when it was given one.
    #[serde(skip)]
    named: Option<String>,
    endpoint: String,
    /// The clients that sent its requests (`boto3`, `Lance`): the one that
    /// sent most, and a second that sent a tenth or more.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    clients: Vec<String>,
    bytes: u64,
    /// What it holds: its requests, how long they spanned, how many failed.
    requests: u64,
    seconds: f64,
    /// Its program's time, start to exit, when sonde ran it (34.7.0 on):
    /// what `took` says, else `seconds`.
    #[serde(rename = "programMs", skip_serializing_if = "Option::is_none")]
    program_ms: Option<f64>,
    errors: u64,
    /// How its trials stood, the worst of them: `broke`, `degraded`,
    /// `survived`, `untested`. None when it was never tried.
    #[serde(skip_serializing_if = "Option::is_none")]
    trials: Option<&'static str>,
    /// How its program exited (128 + a signal; 143 when sonde was sent
    /// SIGTERM). None when not known: a proxy's, a replay's, an import's.
    #[serde(skip_serializing_if = "Option::is_none")]
    exit: Option<i32>,
    /// It did not end whole: sonde was stopped as it recorded it, or
    /// requests were not written (39.0). Never a run another is compared with.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    incomplete: bool,
    /// Its first line in the middle that is no record: `show` refuses the
    /// file, so it is not listed as a run that reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    unreadable: Option<String>,
    /// Written outside the runs folder (`-o`): listed, never pruned.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    elsewhere: bool,
}

/// The runs in the data directory, and those written elsewhere with `-o`
/// ([`sonde_analysis::index::elsewhere`]), newest first: each from the
/// counts kept in its folder's index (made the first time it is listed and
/// when it is recorded), never from the run read whole.
fn rows(s: &Sonde) -> Vec<Row> {
    settle(s);
    let dir = s.paths().runs();
    let own = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.path(), false));
    let elsewhere = sonde_analysis::index::elsewhere(&dir)
        .into_iter()
        .map(|p| (p, true));
    let mut out: Vec<Row> = own
        .chain(elsewhere)
        .filter_map(|(p, elsewhere)| {
            if p.extension().and_then(|x| x.to_str()) != Some("sonde") {
                return None;
            }
            // one sonde was stopped in is finished as such first
            sonde_analysis::run::settle(&p);
            let c = sonde_analysis::summary::counted(&p)?;
            Some(Row {
                // one written elsewhere by its path: its name alone is not where it is
                name: if elsewhere {
                    p.to_string_lossy().into_owned()
                } else {
                    p.file_name()?.to_string_lossy().into_owned()
                },
                path: p.to_string_lossy().into_owned(),
                created: c.created.to_rfc3339(),
                program: c.program,
                command: c.command,
                named: c.name.filter(|n| !n.trim().is_empty()),
                endpoint: c.endpoint,
                clients: c.clients,
                bytes: p.metadata().map(|m| m.len()).unwrap_or(0),
                requests: c.requests,
                seconds: c.seconds,
                program_ms: c.program_ms,
                errors: c.errors,
                trials: sonde_analysis::trial::worst(&sonde_analysis::trial::load(&p))
                    .map(|s| s.label()),
                exit: sonde_analysis::index::get(&p).exit,
                // (one still being recorded is not, yet)
                incomplete: c.incomplete && !sonde_analysis::run::live(&p),
                unreadable: c.unreadable,
                elsewhere,
            })
        })
        .collect();
    out.sort_by(|a, b| b.created.cmp(&a.created).then(b.name.cmp(&a.name)));
    out
}

/// How wide the terminal is: `COLUMNS` when it is set, else the terminal's
/// own answer. None when the output is not a terminal (a file, a pipe):
/// nothing is cut for one.
fn terminal_width() -> Option<usize> {
    if let Some(n) = std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
    {
        return Some(n);
    }
    #[cfg(unix)]
    {
        use std::io::IsTerminal;
        let out = std::io::stdout();
        if out.is_terminal() {
            return rustix::termios::tcgetwinsize(&out)
                .ok()
                .map(|w| w.ws_col as usize)
                .filter(|n| *n > 0);
        }
    }
    None
}

/// `text` in `room` characters: its start and its end, the middle left out
/// (a command's end is its arguments, which tell two runs apart).
fn middle(text: &str, room: usize) -> String {
    let n = text.chars().count();
    if n <= room || room < 5 {
        return text.to_string();
    }
    let head = (room - 1) / 2;
    let tail = room - 1 - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(n - tail).collect();
    format!("{start}…{end}")
}

/// A run named on the command line: a path, or a name in the runs directory.
pub fn resolve(s: &Sonde, f: &PathBuf) -> PathBuf {
    if f.exists() {
        return f.clone();
    }
    // by name: a run of the runs folder, with `.sonde` or without;
    // then a trial's run, which is kept in `trials/` there
    let dir = s.paths().runs();
    let named = format!("{}.sonde", f.display());
    for cand in [
        dir.join(f),
        dir.join(&named),
        dir.join("trials").join(f),
        dir.join("trials").join(&named),
    ] {
        if cand.is_file() {
            return cand;
        }
    }
    f.clone()
}

/// A run named on the command line, opened: every command that takes a
/// run takes it by path or by name, and one that is not there is said
/// with where it was looked for.
pub fn open(s: &Sonde, f: &PathBuf) -> anyhow::Result<(PathBuf, sonde_analysis::run::RunFile)> {
    let file = resolve(s, f);
    if !file.exists() {
        return Err(no_such_run(s, f));
    }
    let run = read(&file, sonde_analysis::run::Keep::All)?;
    Ok((file, run))
}

/// A run named that is not there (64): said with where it was looked for.
pub(super) fn no_such_run(s: &Sonde, f: &std::path::Path) -> anyhow::Error {
    super::usage_as(
        "no-such-run",
        format!(
            "no run {}: not a file, and not a name in {} (`sonde runs` lists them)",
            f.display(),
            s.paths().runs().display()
        ),
        Some("`sonde runs` lists the runs by name; or give the path of a .sonde file"),
    )
}

/// A run's file read: one that is not a run is bad data (65), one
/// that could not be read an operation that failed (70), and one cut short
/// is read up to its cut and said on stderr.
pub fn read(
    file: &std::path::Path,
    keep: sonde_analysis::run::Keep,
) -> anyhow::Result<sonde_analysis::run::RunFile> {
    use sonde_analysis::run::{ReadError, RunFile};
    match RunFile::read_said(file, keep) {
        Ok(r) => {
            if let Some(cut) = r.cut {
                eprintln!("sonde: {}: {cut}", file.display());
            }
            Ok(r.run)
        }
        Err(ReadError::Bad(e)) => Err(super::bad_data(format!("{}: {e}", file.display()))),
        Err(ReadError::Io(e)) => Err(anyhow::anyhow!(e)),
    }
}

/// [`open`] for what a run amounts to (its operations, findings,
/// figures): its records without what no analysis reads.
pub fn open_lean(
    s: &Sonde,
    f: &PathBuf,
) -> anyhow::Result<(PathBuf, sonde_analysis::run::RunFile)> {
    let file = resolve(s, f);
    if !file.exists() {
        return Err(no_such_run(s, f));
    }
    let run = read(&file, sonde_analysis::run::Keep::Analysis)?;
    Ok((file, run))
}

#[derive(serde::Serialize)]
struct TrendRun {
    #[serde(flatten)]
    point: sonde_analysis::program::RunPoint,
    /// The commit its code was at.
    #[serde(skip_serializing_if = "Option::is_none")]
    git: Option<sonde_analysis::run::GitStamp>,
}

/// `sonde runs trend`: a program's runs up to one (30 at most, as `check`
/// and the app reckon them), each with what one of its operations took, and
/// since which run a figure is worse.
fn trend(s: &Sonde, run: Option<&PathBuf>, format: Format) -> anyhow::Result<i32> {
    use sonde_analysis::program;
    let file = match run {
        Some(f) => {
            let file = resolve(s, f);
            if !file.exists() {
                return Err(no_such_run(s, f));
            }
            file
        }
        None => super::record::which_run(s, super::record::project_name().as_deref())?.0,
    };
    let header = sonde_analysis::run::read_header(&file)
        .ok_or_else(|| super::bad_data(format!("{} is not a run", file.display())))?;
    let Some(key) = program::key_of(&header) else {
        return Err(super::usage_as(
            "no-program",
            format!(
                "{} is a run of no program (an import, a replay or a proxy's): it has no runs before it",
                file.display()
            ),
            Some("name a run of a program (`sonde runs` lists them)"),
        ));
    };
    let prices = super::record::request_prices_for(s, &header.endpoint);
    let runs: Vec<TrendRun> = program::runs_upto(&s.paths().runs(), &key, &file, header.created)
        .iter()
        .filter_map(|p| {
            let point = sonde_analysis::summary::figures(p, &prices)?.1.point;
            // (a run that sent nothing says nothing of how it does its work)
            (point.requests > 0).then(|| TrendRun {
                point,
                git: sonde_analysis::run::read_header(p).and_then(|h| h.git),
            })
        })
        .collect();
    let points: Vec<_> = runs.iter().map(|r| r.point.clone()).collect();
    let trends = sonde_analysis::trend::trends(&points);
    if matches!(format, Format::Json) {
        let mut trends = serde_json::to_value(&trends)?;
        // (its sentence is `text`: the phrases are the app's)
        for t in trends.as_array_mut().into_iter().flatten() {
            t.as_object_mut().map(|t| t.remove("phrases"));
        }
        output::print_json(&serde_json::json!({
            "program": key,
            "runs": runs,
            "trends": trends,
        }));
        return Ok(0);
    }
    eprintln!("{key}: {}", sonde_fmt::counted(runs.len() as u64, "run"));
    if trends.is_empty() {
        eprintln!("one run so far: a trend takes two or more");
        return Ok(0);
    }
    for t in &trends {
        let mark = match (t.worse.is_some(), t.figure) {
            (true, "count") => "+",
            (true, _) => "!",
            _ => "·",
        };
        println!("{mark} {}", t.text);
        // (named by the run and its commit: where to look)
        if let Some(w) = t.worse.as_ref().filter(|w| !w.steadily) {
            let r = &runs[w.run];
            let commit = r.git.as_ref().map_or(String::new(), |g| {
                format!(
                    " at {}{}",
                    &g.commit[..g.commit.len().min(7)],
                    if g.dirty { " with changes" } else { "" }
                )
            });
            println!(
                "    from {}{commit}",
                output::path_said(std::path::Path::new(&r.point.path))
            );
        }
    }
    let mut heads = vec!["recorded".to_string(), "requests".into(), "waiting".into()];
    let said = |t: &sonde_analysis::trend::Trend| match t.figure {
        "own" => "own time".to_string(),
        "total" => "start to exit".to_string(),
        "again" => "read before".to_string(),
        "count" => sonde_analysis::phrase::en(&t.phrases[..1])
            .trim_end_matches(" in a run")
            .to_string(),
        _ => sonde_analysis::phrase::en(&t.phrases[1..t.phrases.len() - 1])
            .trim_start_matches("1 ")
            .to_string(),
    };
    heads.extend(trends.iter().map(said));
    let rows: Vec<Vec<String>> = runs
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let at = chrono::DateTime::parse_from_rfc3339(&r.point.created)
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let mut row = vec![
                at,
                output::grouped(r.point.requests as u64),
                output::duration(r.point.waiting_ms),
            ];
            row.extend(trends.iter().map(|t| match (t.values[i], t.figure) {
                (None, _) => String::new(),
                (Some(v), "own" | "total") => output::duration(v),
                (Some(v), "again") => format!("{v:.0}%"),
                (Some(v), _) => output::grouped(v as u64),
            }));
            row
        })
        .collect();
    println!();
    let heads: Vec<&str> = heads.iter().map(String::as_str).collect();
    output::print(&heads, &rows);
    Ok(0)
}

pub async fn run(s: &Arc<Sonde>, a: &RunsArgs) -> anyhow::Result<i32> {
    let format = a.list.format;
    // the commands kept as typed of runs no longer there go (a secret is
    // not kept past its run: deleted here, by the app or by hand)
    let _ = sonde_analysis::typed::compact(&s.paths().runs());
    let all = rows(s);
    match &a.action {
        None => {
            if matches!(format, Format::Json) {
                output::print_json(&all);
                return Ok(0);
            }
            if all.is_empty() {
                eprintln!(
                    "no runs yet: `sonde run --demo` for a tour, `sonde run -e demo -- <command>` for your program (`-e NAME` or `--url URL` on your store)"
                );
                return Ok(0);
            }
            let local = |c: &str| {
                chrono::DateTime::parse_from_rfc3339(c)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default()
            };
            let mut rows: Vec<Vec<String>> = all
                .iter()
                .map(|r| {
                    vec![
                        // one written elsewhere from here, or home (40.0:
                        // its whole path, 200 columns); JSON keeps it whole
                        if r.elsewhere {
                            output::path_said(std::path::Path::new(&r.path))
                        } else {
                            r.name.clone()
                        },
                        local(&r.created),
                        // the key its runs go by, as `-f json`'s `program`; a
                        // command with none (an import) as it ran
                        r.program
                            .clone()
                            .or(r.named.clone())
                            .or(r.command.clone())
                            .unwrap_or_default(),
                        r.clients.join(" · "),
                        r.endpoint.clone(),
                        if r.unreadable.is_some() {
                            format!("{} !", output::grouped(r.requests))
                        } else {
                            output::grouped(r.requests)
                        },
                        output::duration(r.program_ms.unwrap_or(r.seconds * 1000.0)),
                        output::grouped(r.errors),
                        if r.incomplete {
                            "incomplete".into()
                        } else {
                            r.exit.map(|x| x.to_string()).unwrap_or_default()
                        },
                        r.trials.unwrap_or("").to_string(),
                        output::bytes(r.bytes),
                    ]
                })
                .collect();
            let mut heads = vec![
                "run", "recorded", "program", "client", "endpoint", "requests", "took", "errors",
                "exit", "trials", "size",
            ];
            // a table has no column with nothing in it (no run's exit is
            // known: imports, replays); a file's columns stay what they are
            const EXIT: usize = 8;
            if matches!(format, Format::Text)
                && all.iter().all(|r| r.exit.is_none() && !r.incomplete)
            {
                heads.remove(EXIT);
                for r in &mut rows {
                    r.remove(EXIT);
                }
            }
            // a command may be a line long: in a terminal it is cut in its
            // middle so that every row fits (a file or a pipe gets it whole)
            if matches!(format, Format::Text)
                && let Some(width) = terminal_width()
            {
                const PROGRAM: usize = 2;
                let others: usize = (0..heads.len())
                    .filter(|i| *i != PROGRAM)
                    .map(|i| {
                        rows.iter()
                            .map(|r| r[i].chars().count())
                            .chain([heads[i].chars().count()])
                            .max()
                            .unwrap_or(0)
                            + 2
                    })
                    .sum();
                let room = width.saturating_sub(others).max(16);
                for r in &mut rows {
                    r[PROGRAM] = middle(&r[PROGRAM], room);
                }
            }
            output::print(&heads, &rows);
            for r in all.iter().filter(|r| r.unreadable.is_some()) {
                eprintln!(
                    "sonde: {} is not a run: {} (`sonde show` refuses it; its other lines are counted)",
                    r.name,
                    r.unreadable.as_deref().unwrap_or_default()
                );
            }
            Ok(0)
        }
        Some(Action::Trend { run, format }) => trend(s, run.as_ref(), *format),
        Some(Action::Prune { keep, yes }) => {
            let dir = s.paths().runs();
            let baselines: std::collections::HashSet<String> =
                sonde_analysis::program::baselines(&dir)
                    .into_values()
                    .collect();
            // a run written elsewhere is the writer's to keep; one gone is let go
            sonde_analysis::index::forget_gone_elsewhere(&dir);
            let mut all: Vec<&Row> = all.iter().filter(|r| !r.elsewhere).collect();
            // newest by when its file was written (an import's records are
            // the log's time: 38.0 deleted the runs just imported)
            let written = |r: &Row| std::fs::metadata(&r.path).and_then(|m| m.modified()).ok();
            all.sort_by_key(|r| std::cmp::Reverse(written(r)));
            // the newest N of each program that ended whole are kept, and one
            // not whole, failed or empty among them: none is ever compared
            // (39.0: a killed run was kept in a whole one's place, and one
            // program's runs pushed out another's)
            let mut whole: std::collections::HashMap<Option<String>, usize> = Default::default();
            let gone: Vec<&Row> = all
                .iter()
                .filter(|r| {
                    let n = whole
                        .entry(r.program.clone().or_else(|| r.command.clone()))
                        .or_default();
                    let past = *n >= *keep;
                    // (one still being recorded is not whole yet either: where
                    // locks are not kept, Windows, that is any written today)
                    *n += usize::from(
                        !r.incomplete
                            && r.exit.unwrap_or(0) == 0
                            && r.requests > 0
                            && !being_recorded(&r.path),
                    );
                    past
                })
                .filter(|r| !baselines.contains(&r.name) && !being_recorded(&r.path))
                .copied()
                .collect();
            if gone.is_empty() {
                // said, not silence: nothing was past the newest N
                println!(
                    "nothing to remove: {} here, {} of each program kept{}",
                    output::count(all.len(), "run"),
                    keep,
                    if all.len() > *keep {
                        " and the rest baselines or still being recorded"
                    } else {
                        ""
                    }
                );
                return Ok(0);
            }
            let yes = *yes;
            for r in &gone {
                let run = std::path::Path::new(&r.path);
                // its trials' files go with it: said, as --yes deletes them
                let trials = sonde_analysis::trial::files_of(run);
                if yes {
                    std::fs::remove_file(run)?;
                    sonde_analysis::trial::remove(run);
                    // and the page the app made of it
                    let _ = std::fs::remove_file(s.paths().shared_page(&r.path));
                    // and what was counted of it, kept beside it
                    sonde_analysis::summary::forget(run);
                    sonde_analysis::index::set(run, sonde_analysis::index::Change::Gone);
                }
                println!(
                    "{}{}",
                    if yes { "deleted " } else { "would delete " },
                    r.name
                );
                for t in &trials {
                    println!("  with {}", t.strip_prefix(&dir).unwrap_or(t).display());
                }
            }
            // the commands kept as typed of the runs deleted go with them
            if yes {
                let _ = sonde_analysis::typed::compact(&dir);
            }
            if !yes {
                eprintln!(
                    "dry run: to delete {}, run again with --yes",
                    if gone.len() == 1 { "it" } else { "them" }
                );
                // a dry run with something to do: 4, as every dry run
                return Ok(4);
            }
            Ok(0)
        }
    }
}

/// A run still being recorded: not compressed yet (a finished run is,
/// [`sonde_analysis::run::compress`]) and a sonde writes it.
fn being_recorded(path: &str) -> bool {
    let p = std::path::Path::new(path);
    !sonde_analysis::run::is_compressed(p) && sonde_analysis::run::live(p)
}

/// The runs written with `-o` that sonde was stopped in before it put them
/// in their place (`.FILE.<pid>.<n>.recording`): put there, said not whole
/// ([`sonde_analysis::run::recover`]), and listed.
pub(super) fn settle(s: &Sonde) {
    let dir = s.paths().runs();
    let listed = sonde_analysis::index::of(&dir).folder.elsewhere.clone();
    for t in listed {
        recover(s, std::path::Path::new(&t));
    }
}

/// [`settle`] of the file `target` alone: what `show FILE` reads.
pub(super) fn recover(s: &Sonde, target: &std::path::Path) {
    for was in sonde_analysis::run::recover(target, true) {
        sonde_analysis::index::note_elsewhere(&s.paths().runs(), &was);
        eprintln!(
            "sonde: {} was being recorded when sonde was stopped: kept as {} (incomplete)",
            target.display(),
            was.display()
        );
    }
}

#[derive(Args)]
pub struct ImportArgs {
    /// An S3 server access log, a CloudTrail file (`{"Records": …}` or one
    /// event a line), a HAR, or an OpenTelemetry trace (OTLP JSON:
    /// `{"resourceSpans": …}` or one a line); or a folder of them (gzip or plain, folders
    /// within too), read in the order of their names into one run. Or
    /// `s3://bucket/prefix` where a store writes its access logs or
    /// CloudTrail files: what arrived since the last import of it (the
    /// first, the last day's), read through the endpoint (GET and LIST only).
    #[arg(value_name = "FILE|FOLDER|S3_URL")]
    file: PathBuf,
    /// The run's file (default: a new one in the data directory's runs/).
    #[arg(long, short = 'o')]
    out: Option<PathBuf>,
    /// With -o: write over the file if it is there (else it is refused).
    #[arg(long, requires = "out")]
    force: bool,
    /// With s3://: the endpoint the logs are read through.
    #[arg(long, short = 'e')]
    endpoint: Option<String>,
}

/// Production traffic as a run: the same operations, findings and
/// figures as a recording, with no proxy in front of the program.
pub async fn import(s: &Arc<Sonde>, a: &ImportArgs) -> anyhow::Result<i32> {
    let given = a.file.to_string_lossy();
    if given.starts_with("s3://") {
        if a.out.is_some() {
            return Err(super::usage_hint(
                "-o is for a file or folder: logs read from s3:// are kept in the runs folder",
                "leave out -o: `sonde runs` lists the import",
            ));
        }
        return super::logs::import_logs(s, a.endpoint.as_deref(), &given).await;
    }
    if a.endpoint.is_some() {
        return Err(super::usage_hint(
            "--endpoint is for logs read from s3://bucket/prefix",
            "leave out --endpoint for a local file; `sonde import s3://BUCKET/PREFIX -e E` reads a bucket's",
        ));
    }
    if let Some(out) = &a.out {
        super::record::refuse_existing(out, a.force)?;
    }
    // a folder is every file in it: S3 delivers logs as thousands of small ones
    let is_dir = a.file.is_dir();
    let name = if is_dir {
        // `.` and `logs/` have a name too
        a.file
            .canonicalize()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
    } else {
        a.file.file_stem().map(|n| n.to_string_lossy().into_owned())
    }
    .unwrap_or_else(|| "imported".into());
    let name = name.strip_suffix(".json").unwrap_or(&name).to_string();
    if !is_dir {
        std::fs::File::open(&a.file)
            .map_err(|e| super::usage(format!("{}: {e}", a.file.display())))?;
    }
    // read as a stream and written as it is read, beside the run to be: a
    // file of several GiB is never held (the requests wait in a file of
    // their own there, for the order and the names only the end says)
    let beside = match &a.out {
        Some(out) => out.parent().map(PathBuf::from).unwrap_or_default(),
        None => {
            let dir = s.paths().runs();
            std::fs::create_dir_all(&dir)?;
            dir
        }
    };
    let mut spool = sonde_analysis::import::Spool::create(&beside)?;
    let mut folder = None;
    let read = if is_dir {
        spool.add_dir(&a.file).map(|d| folder = Some(d))
    } else {
        // as S3 delivers CloudTrail, and as logs are often kept: gzip
        spool.add_file(&a.file)
    };
    let sealed = match read.and_then(|()| spool.seal(&name)) {
        Ok(x) => x,
        // a file cut short or with nothing in it is bad data (65); the wrong
        // file, a usage error
        Err(e) => {
            eprintln!("sonde: {}: {e}", a.file.display());
            return Ok(if sonde_analysis::import::is_bad_data(&e) {
                65
            } else {
                64
            });
        }
    };
    let path = match &a.out {
        Some(p) => p.clone(),
        None => sonde_analysis::run::fresh_path(&beside, &name),
    };
    let imported = sealed.save(&path)?;
    let source = imported.source;
    if a.out.is_some() {
        sonde_analysis::index::note_elsewhere(&s.paths().runs(), &path);
    }
    match &folder {
        Some((files, _)) => eprintln!(
            "{} from {files} file{} of {} → {}",
            output::count(imported.requests, "request"),
            if *files == 1 { "" } else { "s" },
            source.name(),
            path.display()
        ),
        None => eprintln!(
            "{} from {} → {}",
            output::count(imported.requests, "request"),
            source.a(),
            path.display()
        ),
    }
    if let Some((_, left_out)) = &folder
        && !left_out.is_empty()
    {
        eprintln!(
            "  {} file{} left out:",
            left_out.len(),
            if left_out.len() == 1 { "" } else { "s" }
        );
        for (file, why) in left_out.iter().take(5) {
            eprintln!("    {file}: {why}");
        }
        if left_out.len() > 5 {
            eprintln!("    … and {} more", left_out.len() - 5);
        }
    }
    let lines = |n: usize| format!("{n} line{}", if n == 1 { "" } else { "s" });
    if imported.malformed > 0 && source == sonde_analysis::import::Source::Otlp {
        // a trace's: a line that is no JSON, or a span of S3's with no start
        eprintln!(
            "  {} could not be read and left out (a line that is no JSON, an S3 span with no start time)",
            match imported.malformed {
                1 => "1 line or span".to_string(),
                n => format!("{} lines or spans", output::grouped(n as u64)),
            }
        );
    } else if imported.malformed > 0 {
        eprintln!(
            "  {} could not be read and left out",
            lines(imported.malformed)
        );
    }
    if imported.not_requests > 0 {
        eprintln!(
            "  {} left out: the store's own work (lifecycle, batch), not requests",
            lines(imported.not_requests)
        );
    }
    if imported.other_hosts > 0 {
        eprintln!(
            "  {} left out: requests to other hosts, not to S3",
            if imported.other_hosts == 1 {
                "1 entry".to_string()
            } else {
                format!("{} entries", output::grouped(imported.other_hosts as u64))
            }
        );
    }
    if imported.other_services > 0 && source == sonde_analysis::import::Source::Otlp {
        eprintln!(
            "  {} left out: not the SDK's calls to S3 (the program's own, an HTTP client's, other services')",
            output::count(imported.other_services, "span")
        );
    } else if imported.other_services > 0 {
        eprintln!(
            "  {} left out: other services', not S3's",
            output::count(imported.other_services, "event")
        );
    }
    let code = super::record::summary_on_stderr(s, &path)?;
    // a store's logs: where it delivers them, each pass is a run `check`
    // holds to the last (a file is a run of its own)
    let shown = sonde_analysis::program::shell_join(&[path.to_string_lossy().into_owned()]);
    eprintln!(
        "{}",
        match source {
            sonde_analysis::import::Source::Har | sonde_analysis::import::Source::Otlp => format!(
                "next: `sonde show {shown} --by prefix` says where its requests went and what they cost"
            ),
            _ => format!(
                "next: `sonde show {shown} --by prefix` says where its requests went; `sonde import s3://BUCKET/PREFIX` where the store delivers its logs makes each pass a run `check` holds to the last"
            ),
        }
    );
    Ok(code)
}
