//! An agent's review of a run, asked for in the app: what `sonde review`
//! does. The case is made and shown first; the one asked with is the one that
//! was shown.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value as JsonValue, json};
use sonde_analysis::review::{self, Again, after};
use sonde_analysis::run::{Keep, RunFile};
use sonde_analysis::view::Analysis;
use sonde_core::process::Unanswered;

use crate::state::{err_msg, sonde, to_json};

/// How long an agent may take to answer.
const LIMIT: Duration = Duration::from_secs(900);

/// The commands of the agents sonde knows to read a prompt on their standard
/// input and print the answer.
const AGENTS: [(&str, &str); 3] = [
    ("claude", "-p"),
    ("codex", "exec -"),
    // (with no terminal it answers what it is given, and ends)
    ("gemini", ""),
];

/// A case made and shown, not yet asked with.
struct Made {
    id: u32,
    path: PathBuf,
    run: RunFile,
    dir: Option<PathBuf>,
    case: review::Case,
    earlier: Option<Earlier>,
}

/// The program's run before it that was reviewed.
struct Earlier {
    path: PathBuf,
    review: review::Review,
}

static MADE: Mutex<Option<Arc<Made>>> = Mutex::new(None);
static ID: AtomicU32 = AtomicU32::new(0);
static ASKING: AtomicBool = AtomicBool::new(false);
static STOPPED: AtomicBool = AtomicBool::new(false);

/// The agents found here, as commands: by name where the `PATH` has it,
/// else (an app started from a dock has a short one) by where installers
/// put it.
fn agents() -> Vec<JsonValue> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let home = home.map(PathBuf::from).unwrap_or_default();
    let on_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let elsewhere = [
        home.join(".local/bin"),
        home.join(".claude/local"),
        home.join(".npm-global/bin"),
        home.join(".bun/bin"),
        home.join(".volta/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    let named = |d: &Path, name: &str| {
        let ends: &[&str] = if cfg!(windows) {
            &[".exe", ".cmd"]
        } else {
            &[""]
        };
        ends.iter()
            .map(|e| d.join(format!("{name}{e}")))
            .find(|p| p.is_file())
    };
    AGENTS
        .iter()
        .filter_map(|(name, args)| {
            let at = on_path.iter().find_map(|d| named(d, name));
            let first = match at {
                // (a script by its whole name, which Windows starts)
                Some(p) if p.extension().is_some_and(|e| e == "cmd") => p,
                Some(_) => PathBuf::from(name),
                None => elsewhere.iter().find_map(|d| named(d, name))?,
            };
            let first = first.to_string_lossy().into_owned();
            let command = sonde_analysis::program::shell_join(&[first]);
            Some(json!({ "name": name, "command": format!("{command} {args}").trim_end() }))
        })
        .collect()
}

/// The newest run of the same program before this one that was reviewed,
/// with a claim that stood.
fn earlier_of(path: &Path, run: &RunFile) -> Option<Earlier> {
    let key = sonde_analysis::program::key_of(&run.header)?;
    let dir = sonde().paths().runs();
    let mut found: Option<(chrono::DateTime<chrono::Utc>, Earlier)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let at = entry.path();
        if at.extension().is_none_or(|e| e != "sonde") || at.file_name() == path.file_name() {
            continue;
        }
        let Some(review) = review::load(&at).filter(|r| r.proven + r.evidence > 0) else {
            continue;
        };
        let Some(h) = super::runs::header_of(&at) else {
            continue;
        };
        if h.created < run.header.created
            && found.as_ref().is_none_or(|(t, _)| *t < h.created)
            && sonde_analysis::program::key_of(&h).as_ref() == Some(&key)
        {
            found = Some((h.created, Earlier { path: at, review }));
        }
    }
    found.map(|(_, e)| e)
}

/// Makes the case of the run at `path`, and keeps it to be asked with.
/// `folder`: where its code is, when the user said so; `lang`: the app's.
pub(crate) fn plan(
    path: &str,
    redact: bool,
    folder: Option<&str>,
    lang: &str,
) -> Result<JsonValue, String> {
    let file = PathBuf::from(path);
    let run = RunFile::read(&file, Keep::AnalysisAndLogs).map_err(err_msg)?;
    let here = sonde_analysis::index::recorded_in(&sonde().paths().runs(), &file);
    let folder = folder.filter(|_| !redact);
    let dir = (folder.or(run.header.cwd.as_deref().filter(|_| here && !redact)))
        .and_then(|d| sonde_analysis::code::local_dir(Path::new(d)));
    let trials = match redact {
        true => Vec::new(),
        false => sonde_analysis::trial::load(&file),
    };
    let prices = crate::state::request_prices_for(&run.header.endpoint);
    let tokens;
    let of = match redact {
        true => {
            let mut r = RunFile::read(&file, Keep::AnalysisAndLogs).map_err(err_msg)?;
            sonde_analysis::report::redact(&mut r);
            tokens = r;
            &tokens
        }
        false => &run,
    };
    let mut analysis = Analysis::of(of, &prices);
    if let Some(p) = (dir.as_deref().filter(|_| here))
        .and_then(|_| sonde_analysis::project::of_run(&run.header, None))
    {
        let expect = &p.file.check.expect;
        sonde_analysis::program::mark_expected(&mut analysis.observations, expect);
    }
    let asked = review::Asked {
        dir: dir.as_deref(),
        named: folder.is_some(),
        words: (lang == "zh").then_some("Chinese"),
    };
    let mut case = review::case(of, &analysis, &trials, asked);
    case.about.redacted = redact;
    let earlier = earlier_of(&file, &run);
    // (what was said of the earlier run is in its own words, no tokens)
    if !redact && let Some(asks) = earlier.as_ref().and_then(|e| after::ask(&e.review)) {
        case.text.push_str(&asks);
        case.about.bytes = case.text.len();
    }
    let id = ID.fetch_add(1, SeqCst) + 1;
    let said = json!({
        "id": id,
        "folder": dir.as_deref().filter(|_| folder.is_some()).map(Path::to_string_lossy),
        "about": to_json(&case.about),
        "case": case.text,
        "agents": agents(),
        "earlier": earlier.as_ref().map(|e| json!({
            "path": e.path.to_string_lossy(),
            "claims": e.review.proven + e.review.evidence,
        })),
    });
    let path = file;
    *MADE.lock() = Some(Arc::new(Made {
        id,
        path,
        run,
        dir,
        case,
        earlier,
    }));
    Ok(said)
}

/// Lets go of the case shown.
pub(crate) fn forget() {
    MADE.lock().take();
}

/// Ends the agent being asked. Whether one was.
pub(crate) fn stop() -> bool {
    STOPPED.store(true, SeqCst);
    ASKING.load(SeqCst)
}

/// Asks `command` with the case `id` names, holds its answer to the
/// recording and keeps it with the run. `say`: what is being asked again.
/// `{ review }`, or `{ failed, detail }`: `start`, `ended`, `late`,
/// `stopped`, `unread`.
pub(crate) fn ask(id: u32, command: &str, say: impl Fn(JsonValue)) -> Result<JsonValue, String> {
    let made = (MADE.lock().clone())
        .filter(|m| m.id == id)
        .ok_or_else(|| err_msg("this case is no longer kept: open the review again"))?;
    let argv = sonde_analysis::program::shell_argv(command);
    if argv.first().is_none_or(String::is_empty) {
        return Err(err_msg("give the command that answers"));
    }
    if ASKING.swap(true, SeqCst) {
        return Err(crate::state::busy());
    }
    struct Asking;
    impl Drop for Asking {
        fn drop(&mut self) {
            ASKING.store(false, SeqCst);
        }
    }
    let _asking = Asking;
    STOPPED.store(false, SeqCst);
    let by = sonde_analysis::program::program_name(command);
    let trials = sonde_analysis::trial::load(&made.path);
    let dir = made.dir.as_deref();
    let judge = |claims| review::judge(&made.run, dir, &trials, claims, by.clone());
    let put = |text: &str| sonde_core::process::ask(&argv, text.to_string(), LIMIT, &STOPPED, true);
    let answered = review::put(&made.case.text, judge, put, |again| {
        say(match again {
            Again::Unread(_) => json!({ "again": "unread" }),
            Again::Facts(n) => json!({ "again": "facts", "n": n }),
        })
    });
    let failed = |why: &str, detail: String| Ok(json!({ "failed": why, "detail": detail }));
    let (mut judged, answer) = match answered {
        Ok(Ok(all)) => all,
        Ok(Err(why)) => return failed("unread", why),
        Err(Unanswered::Start(e)) => return failed("start", e.to_string()),
        Err(Unanswered::Late) => return failed("late", (LIMIT.as_secs() / 60).to_string()),
        Err(Unanswered::Stopped) => return failed("stopped", String::new()),
        Err(Unanswered::Failed(status, tail)) => {
            let tail = sonde_analysis::logs::strip_ansi(&tail).to_string();
            return failed("ended", format!("{status}\n{tail}").trim_end().to_string());
        }
    };
    // (stopped between its answer and the second asking: nothing is kept)
    if STOPPED.load(SeqCst) {
        return failed("stopped", String::new());
    }
    if let Some(e) = &made.earlier {
        let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned());
        let was = RunFile::read(&e.path, Keep::Analysis).ok();
        judged.since = Some(after::follow(
            &name.unwrap_or_default(),
            &e.review,
            was.as_ref(),
            &made.run,
            dir,
            &trials,
            &answer.before,
        ));
    }
    review::save(&made.path, &judged);
    Ok(json!({ "review": to_json(judged) }))
}
