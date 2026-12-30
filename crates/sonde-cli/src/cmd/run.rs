//! `sonde run -- <command>`: a program's requests recorded, and its trials.

use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast::error::TryRecvError;

use clap::Args;
use sonde_analysis::data_trial;
use sonde_analysis::run::RunFile;
use sonde_analysis::trial_plan::Place;
use sonde_core::Sonde;

use crate::Cli;

use super::record::*;

#[derive(Args)]
pub struct RunArgs {
    #[command(flatten)]
    rec: Recording,
    /// Without a command: the tour, a small job's finding with its line of
    /// code and fix, then the job fixed and the saving measured. With one:
    /// `-e demo`, the built-in demo store (buckets `demo` and `demo-large`),
    /// no account needed; it lives in this process and starts afresh each
    /// run.
    #[arg(long, conflicts_with = "endpoint")]
    demo: bool,
    /// No command: serve the endpoint on ADDR (default 127.0.0.1:9000) for a
    /// program started elsewhere, print each request, and stop at Ctrl-C.
    #[arg(long, value_name = "ADDR", num_args = 0..=1,
          default_missing_value = "127.0.0.1:9000",
          conflicts_with_all = ["trial", "name", "no_callers"])]
    listen: Option<SocketAddr>,
    /// With --listen: take requests from other machines too (any Host).
    /// Anyone who has the keys sonde prints can then use the endpoint's
    /// credentials.
    #[arg(long, requires = "listen")]
    allow_remote: bool,
    /// Do not name the place in the program's code that sent each request.
    /// It is named by default for Python's boto3, the AWS SDK for
    /// JavaScript v3 and the AWS SDK for Java 2 (hooks loaded with
    /// PYTHONPATH, NODE_OPTIONS, JAVA_TOOL_OPTIONS), so that each finding
    /// says its line. Also `[record] name-callers = false` in sonde.toml.
    #[arg(long)]
    no_callers: bool,
    /// Do not keep what the program prints in its run. It is kept by
    /// default, by the line with its time, what reads like a secret masked
    /// (the first MiB and the last), for the app's Output, a shared page
    /// and `sonde review`. Also `[record] output = false` in sonde.toml.
    #[arg(long, conflicts_with = "listen")]
    no_output: bool,
    /// With the demo store: hold each request this many milliseconds before
    /// it is answered, so that the run takes the time it would on a store
    /// that far away (`--latency 25`: S3 from its own region).
    #[arg(long, value_name = "MS", value_parser = latency_ms, conflicts_with = "listen")]
    latency: Option<f64>,
    /// As it runs, say where the program is and what it has sent: a line
    /// written over on a terminal, else one every five seconds. Without it,
    /// sonde says so only when nothing has happened for ten seconds.
    #[arg(long, conflicts_with = "listen")]
    live: bool,
    /// Then run the command again under faults, and say whether it survived
    /// each. `--trial` alone: the faults chosen from what it did (a 503 on
    /// each distinct request's first attempt, a skewed clock if it signs, a lost
    /// answer on each write, one request of each kind refused for good if it
    /// writes, a failed completion if it uploads in parts, a
    /// body cut short or a late first byte if it downloads, a lost race if
    /// it commits on a condition, a stale listing if it lists what it
    /// wrote), or sonde.toml's scenarios. `--trial=S,…` tries those by name:
    /// slowdown, error, skew, lost-answer, fail-complete, complete-500,
    /// cut-body, slow-first-byte, lost-race, stale-list, late-object, denied, slow, s3-limits,
    /// (on the demo or this machine's store) other-writer, new-file, or one of sonde.toml's; `slowdown:3` and `error:3` fail each request's
    /// first three attempts rather than its first (1 to 5). The command runs
    /// several times, so give each run a place of its own: `{trial}` in the
    /// command is replaced by `clean`, then by each scenario's name, and the
    /// variable SONDE_TRIAL is set to the same (`-- python etl.py
    /// s3://scratch/etl-{trial}/`). A program that writes with neither is
    /// warned: every run writes where the first run wrote.
    #[arg(long, value_name = "SCENARIO,…", num_args = 0..=1, require_equals = true,
          value_delimiter = ',', default_missing_value = "")]
    trial: Option<Vec<String>>,
    /// Gone in 39.0 (`--trial=S`): said so, not taken as the program.
    #[arg(long, num_args = 0..=1, default_missing_value = "", hide = true)]
    fault: Option<String>,
    /// The program's name: its runs, baseline and trial verdicts go by it
    /// (default: sonde.toml's `[program] name` for the program it `runs`,
    /// else what the command runs: `etl` for `python3 etl.py 5`).
    #[arg(long)]
    name: Option<String>,
    /// With -o: write over the file if it is there (else a run refuses it).
    #[arg(long, requires = "out")]
    force: bool,
    /// Exit with the verdict against the program's run before, not the
    /// command's status: 0 better, 1 worse, 3 the same, 5 unclear (a first
    /// run; the command or workload changed; nothing recorded; a finding
    /// fixed but the time up past the noise: the next line says why), 6 the
    /// program failed.
    #[arg(long, conflicts_with_all = ["trial", "listen"])]
    verdict: bool,
    /// With --verdict: judge this run alone. Where only its time says
    /// better, worse or unclear, sonde runs the command again, twice at
    /// most, and judges by the nearest of the times: not with this.
    #[arg(long, requires = "verdict")]
    once: bool,
    /// The run this one is compared with (its verdict, `since`): a run's
    /// file, or a name in the runs folder. Default: the program's newest run
    /// before it, recorded in the same folder. `show`'s `verify` names the
    /// run it is of.
    #[arg(long, value_name = "RUN", conflicts_with_all = ["trial", "listen"])]
    since: Option<PathBuf>,
    /// The command, after `--` (none with --demo: the tour; none with --listen).
    #[arg(
        required_unless_present_any = ["demo", "listen"],
        conflicts_with = "listen",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    command: Vec<String>,
}

/// `sonde run --listen`: the endpoint, standing, for a program started
/// elsewhere: the variables to set, then each request as it comes, and the
/// run's summary at Ctrl-C.
async fn listen(
    s: &Arc<Sonde>,
    rec: &Recording,
    addr: SocketAddr,
    allow_remote: bool,
) -> anyhow::Result<i32> {
    if !addr.ip().is_loopback() && !allow_remote {
        return Err(super::usage_hint(
            format!(
                "{addr} is reachable from other machines: add --allow-remote if that is what you want (anyone with the keys sonde prints can then use the endpoint's credentials)"
            ),
            "--listen 127.0.0.1:PORT; or --allow-remote",
        ));
    }
    if allow_remote {
        eprintln!("warning: sonde takes requests from other machines on {addr}");
    }
    let mut started = start(s, rec, addr, None, allow_remote).await?;
    let mut stop = Stop::listen();
    let (set, unset) = started.proxy.env();
    eprintln!(
        "sonde is listening on {}. Point the application at it:\n",
        started.proxy.url()
    );
    for k in &unset {
        eprintln!("  unset {k}");
    }
    for (k, v) in &set {
        let plain = !v.is_empty()
            && v.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(b, b'/' | b'.' | b':' | b'_' | b'-' | b'+' | b'=')
            });
        if plain {
            eprintln!("  export {k}={v}");
        } else {
            let quoted = v.replace('\'', "'\\''");
            eprintln!("  export {k}='{quoted}'");
        }
    }
    eprintln!("\nCtrl-C stops.\n");
    let printer = follow(&started.log, false);
    if stop.signal().is_none() {
        stop.asked().await;
    }
    printer.abort();
    // requests still in flight are recorded before the file is read and packed
    shut_down(&mut started.proxy, SHUTDOWN_GRACE).await;
    // what finishes after this is not the run's (it is read, packed and put
    // in its place next): counted, and said at the end
    started.writer.seal();
    started.writer.flush()?;
    if let Some(lost) = started.writer.not_written() {
        eprintln!("sonde: {lost}");
    }
    let run = RunFile::open(&started.path).map_err(|e| anyhow::anyhow!(e))?;
    print_summary(
        &run.records,
        &run.header.endpoint,
        &started.path,
        std::io::stderr().is_terminal(),
        &request_prices_for(s, &run.header.endpoint),
        false,
    );
    // finished: compressed to a tenth or less, still a .sonde file
    let file = started.path.clone();
    said_late(&started.writer);
    let (held, lost) = (started.writer.hold(), started.writer.lost());
    drop(started);
    let _ = sonde_analysis::run::finish_as(&file, None, lost > 0);
    drop(held);
    if rec.out.is_some() {
        note_recorded(s, &file);
    }
    Ok(0)
}

/// Keeps that this sonde recorded the finished run `file`, written
/// elsewhere (`-o`), as the file it is now: `show` reads its callers' lines
/// and the app starts it again as a run recorded here, while that file is
/// the one there ([`sonde_analysis::index::recorded_in`]).
pub(super) fn note_recorded(s: &Sonde, file: &std::path::Path) {
    if let Some(digest) = sonde_analysis::index::digest_of(file) {
        sonde_analysis::index::note_recorded(&s.paths().runs(), file, digest);
    }
}

/// The signal that asked sonde to stop, once one has: 2 (Ctrl-C) or 15
/// (SIGTERM). Listened for from the start of a run to its end, so that none
/// is lost between one run of a trial and the next.
#[derive(Clone)]
pub(super) struct Stop(tokio::sync::watch::Receiver<i32>);

impl Stop {
    fn listen() -> Stop {
        let (tx, rx) = tokio::sync::watch::channel(0);
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            match (
                signal(SignalKind::interrupt()),
                signal(SignalKind::terminate()),
            ) {
                (Ok(mut int), Ok(mut term)) => {
                    tokio::spawn(async move {
                        loop {
                            let n = tokio::select! {
                                _ = int.recv() => 2,
                                _ = term.recv() => 15,
                            };
                            if tx.send(n).is_err() {
                                return;
                            }
                        }
                    });
                }
                // (35.0.1 let the sender go: `run --listen` stopped at once)
                _ => Self::on_ctrl_c(tx),
            }
        }
        #[cfg(not(unix))]
        Self::on_ctrl_c(tx);
        Stop(rx)
    }

    /// Ctrl-C alone, as sonde is told to stop where no signal is listened for.
    fn on_ctrl_c(tx: tokio::sync::watch::Sender<i32>) {
        tokio::spawn(async move {
            while tokio::signal::ctrl_c().await.is_ok() {
                if tx.send(2).is_err() {
                    return;
                }
            }
            // nothing to listen for: the sender kept, so no stop is read
            // into its going
            std::future::pending::<()>().await;
        });
    }

    /// The signal received, if one was.
    pub(super) fn signal(&self) -> Option<i32> {
        let n = *self.0.borrow();
        (n != 0).then_some(n)
    }

    /// Waits for a signal not heard yet, those before now apart.
    pub(super) async fn again(&self) -> i32 {
        let mut next = self.clone();
        next.0.borrow_and_update();
        next.asked().await
    }

    /// Waits for the next signal.
    pub(super) async fn asked(&mut self) -> i32 {
        if self.0.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
        *self.0.borrow()
    }
}

/// What every run of one `sonde run` shares.
pub(super) struct RunCtx {
    /// A trial follows the clean run: `{trial}` and SONDE_TRIAL say which
    /// run each is.
    pub(super) trying: bool,
    /// The program's name, when it has one.
    name: Option<String>,
    /// What the clean run read on its input, when that is not a terminal
    /// and a trial follows: every run is fed the same.
    input: Option<Arc<std::sync::Mutex<KeptInput>>>,
    pub(super) stop: Stop,
    /// How it is recorded: the command line's, and sonde.toml's `[record]`.
    pub(super) rec: Recording,
    /// The runs name the code that sent each request: unless
    /// `--no-callers` or `[record] name-callers = false`.
    callers: bool,
    /// Whether the clean run's output is kept: not with `--no-output` or
    /// `[record] output = false`.
    output: bool,
    /// What the runs made: a trial's runs may remove what the clean run
    /// made, under no-delete as under allow.
    made: Arc<sonde_proxy::Made>,
}

/// The most of a clean run's input kept in memory for the runs after it:
/// past it, it is kept in a file.
const INPUT_IN_MEMORY: usize = 8 << 20;

/// What the clean run read on its input, kept so that every run of a trial
/// is fed the same: in memory while it is small, then in a file of its own
/// (unnamed, gone when sonde ends), so that a job fed gigabytes by a pipe
/// does not hold them all.
struct KeptInput {
    limit: usize,
    head: Vec<u8>,
    file: Option<std::fs::File>,
    /// The file could not be written: the runs after are fed nothing, and
    /// are told so once.
    lost: bool,
}

impl Default for KeptInput {
    fn default() -> Self {
        KeptInput {
            limit: INPUT_IN_MEMORY,
            head: Vec::new(),
            file: None,
            lost: false,
        }
    }
}

/// A kept input, to be read once more.
enum Again {
    Bytes(Vec<u8>),
    File(std::fs::File),
    Lost,
}

impl KeptInput {
    fn push(&mut self, chunk: &[u8]) {
        use std::io::Write;
        if self.lost {
            return;
        }
        if self.file.is_none() && self.head.len() + chunk.len() > self.limit {
            match tempfile::tempfile().and_then(|mut f| f.write_all(&self.head).map(|_| f)) {
                Ok(f) => {
                    self.file = Some(f);
                    self.head = Vec::new();
                }
                Err(e) => return self.lose(e),
            }
        }
        match &mut self.file {
            Some(f) => {
                if let Err(e) = f.write_all(chunk) {
                    self.lose(e);
                }
            }
            None => self.head.extend_from_slice(chunk),
        }
    }

    fn lose(&mut self, why: std::io::Error) {
        eprintln!(
            "sonde: the program's input could not be kept for the trial's runs ({why}): they read none"
        );
        self.lost = true;
        self.file = None;
        self.head = Vec::new();
    }

    /// The input from its start: its bytes, or its file opened anew.
    fn again(&mut self) -> Again {
        use std::io::{Seek, SeekFrom};
        if self.lost {
            return Again::Lost;
        }
        match &mut self.file {
            Some(f) => match f.try_clone().and_then(|mut c| {
                c.seek(SeekFrom::Start(0))?;
                // (a copy of its own: two copies of the program read at once)
                let mut own = tempfile::tempfile()?;
                std::io::copy(&mut c, &mut own)?;
                own.seek(SeekFrom::Start(0))?;
                Ok(own)
            }) {
                Ok(c) => Again::File(c),
                Err(_) => Again::Lost,
            },
            None => Again::Bytes(self.head.clone()),
        }
    }
}

/// One run of the command.
pub(super) struct Ran {
    pub(super) file: PathBuf,
    /// The command's exit code.
    pub(super) code: i32,
    /// How long the command ran.
    pub(super) wall_ms: f64,
    /// The signal sonde was sent while it ran.
    pub(super) signal: Option<i32>,
    /// It ran past its limit and sonde ended it.
    pub(super) stopped: bool,
    /// What its output said of a failure (a trial's run).
    told: std::collections::BTreeSet<u64>,
    /// Against the program's run before (a run of its own, not a trial's).
    verdict: Option<sonde_analysis::fixloop::Verdict>,
    /// Why the verdict is unclear, when its findings and its time disagree.
    unclear: Option<String>,
    /// What it says rests on the time alone: worth running again.
    on_time: bool,
    /// Requests not written (a full disk): the run is not whole.
    lost: u64,
}

/// `--latency`'s milliseconds (`25`, `25ms`).
fn latency_ms(v: &str) -> Result<f64, String> {
    let ms = v.trim().trim_end_matches("ms").trim_end().parse::<f64>();
    match ms {
        Ok(ms) if (0.0..=10_000.0).contains(&ms) && ms > 0.0 => Ok(ms),
        _ => Err("milliseconds, from above 0 to 10000 (`25`)".into()),
    }
}

pub async fn run(s: &Arc<Sonde>, cli: &Cli, a: &RunArgs) -> anyhow::Result<i32> {
    if let Some(f) = &a.fault {
        let s = if f.is_empty() { "S" } else { f };
        return Err(super::usage_hint(
            format!("--fault is gone (39.0): write `--trial={s}`"),
            format!("`sonde run --trial={s} -- <command>`"),
        ));
    }
    // `--trial slowdown -- prog`: `--trial` takes its scenarios after `=`,
    // so `slowdown` would run as the program
    if a.trial
        .as_ref()
        .is_some_and(|t| t.iter().all(|n| n.is_empty()))
        && let Some(first) = a.command.first()
    {
        let own = load_project(None).map(|p| p.scenarios).unwrap_or_default();
        let known = |n: &str| {
            data_trial::Asked::default().named(n, &own).unwrap_or(false)
                || named_scenario(n, &own).is_ok()
        };
        if first.split(',').all(known) {
            return Err(super::usage_hint(
                format!("`{first}` is a scenario, not a program: write `--trial={first}`"),
                format!("`sonde run --trial={first} -- <command>`"),
            ));
        }
    }
    // a word like a flag where the command starts is a flag of run's
    // mistyped, not a program (none is named `--typo`)
    if let Some(first) = a
        .command
        .first()
        .filter(|w| w.starts_with('-') && *w != "-")
    {
        return Err(super::usage_as(
            "bad-flag",
            format!(
                "run: unknown option {first} (the command goes after `--`: sonde run [OPTIONS] -- COMMAND)"
            ),
            Some("`sonde help run` lists its flags; the command goes after `--`"),
        ));
    }
    if let Some(out) = &a.rec.out {
        refuse_existing(out, a.force)?;
    }
    // `--demo` is `-e demo`: the built-in store, started for this command
    let demo = a.demo || super::names_builtin(s, a.rec.endpoint.as_deref());
    if demo && cli.url.is_some() {
        return Err(super::usage_hint(
            "the demo store and --url name two stores: give one",
            "--demo, or --url URL: not both",
        ));
    }
    if a.latency.is_some() && !demo {
        return Err(super::usage_hint(
            "--latency is for the demo store: a store of yours answers in its own time",
            "`sonde run -e demo --latency 25 -- <command>`",
        ));
    }
    let mut rec = a.rec.clone();
    if a.demo {
        rec.endpoint = Some(sonde_core::demo::ID.into());
    }
    // no store named and none configured, from a script or an agent (no
    // terminal either side): refused, never the real AWS account its
    // default chain finds (36.0). On a terminal it goes there, said. A store
    // the environment names as an AWS SDK reads it (`AWS_ENDPOINT_URL`,
    // `AWS_ENDPOINT_URL_S3`) is named.
    let tour = a.demo && a.command.is_empty();
    let env_names_one = ["AWS_ENDPOINT_URL_S3", "AWS_ENDPOINT_URL"]
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()));
    if !demo
        && !tour
        && rec.endpoint.is_none()
        && cli.url.is_none()
        && !env_names_one
        && s.endpoints().is_empty()
        && !std::io::stdin().is_terminal()
        && !std::io::stdout().is_terminal()
    {
        return Err(super::usage_as(
            "no-endpoint",
            format!(
                "no endpoint configured and none given: from a script sonde does not record through the AWS default chain on its own; {}",
                super::NAME_A_STORE
            ),
            Some(super::NAME_A_STORE),
        ));
    }
    if let Some(addr) = a.listen {
        return listen(s, &rec, addr, a.allow_remote).await;
    }
    if (a.verdict || a.since.is_some()) && a.command.is_empty() {
        return Err(super::usage_hint(
            "--verdict and --since are said of a run of your program against its run before: give the command after --",
            "`sonde run --verdict -- <command>`",
        ));
    }
    // the run named to compare with is there before the program runs
    if let Some(f) = &a.since
        && !super::runs::resolve(s, f).is_file()
    {
        return Err(super::runs::no_such_run(s, f));
    }
    // `--demo` alone: the tour
    if a.demo && a.command.is_empty() {
        if a.trial.is_some() || a.name.is_some() {
            return Err(super::usage_hint(
                "the tour is not tried or named: give a command after -- (`sonde run --demo --trial -- python etl.py`)",
                "`sonde run --demo --trial -- <command>`",
            ));
        }
        return super::demo::tour(s, a.rec.out.clone(), a.force).await;
    }
    // sonde.toml and the scenarios asked for by name are checked before
    // anything runs
    let project = load_project(None)?;
    let mut asked: Vec<sonde_proxy::fault::Scenario> = Vec::new();
    // one scenario at two strengths is two runs, each with a run of its own
    let same = |a: &sonde_proxy::fault::Scenario, b: &sonde_proxy::fault::Scenario| {
        a.name == b.name && sonde_proxy::fault::pressed(a) == sonde_proxy::fault::pressed(b)
    };
    let mut data = data_trial::Asked::default();
    for name in a.trial.iter().flatten().filter(|n| !n.is_empty()) {
        if data
            .named(name, &project.scenarios)
            .map_err(|e| super::usage(format!("--trial={e}")))?
        {
            continue;
        }
        let scenario = named_scenario(name, &project.scenarios)?;
        // named twice, run once: the second run would write over the first
        if !asked.iter().any(|s| same(s, &scenario)) {
            asked.push(scenario);
        }
    }
    // the program's name, when it has one of its own
    let command = sonde_analysis::program::shell_join(&a.command);
    let name = a
        .name
        .as_deref()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .or_else(|| project.file.program.name_for(&command));
    let trying = a.trial.is_some();
    let ctx = RunCtx {
        trying,
        name,
        input: ((trying || a.verdict && !a.once) && !std::io::stdin().is_terminal())
            .then(Default::default),
        stop: Stop::listen(),
        rec: Recording {
            tls: rec.tls || project.file.record.tls,
            ..rec
        },
        callers: !a.no_callers && project.file.record.name_callers != Some(false),
        output: !a.no_output && project.file.record.output != Some(false),
        made: Arc::default(),
    };
    // the demo store as it was: every trial starts from it
    let before = (trying && demo)
        .then(|| sonde_core::demo::builtin_server().map(|d| d.snapshot()))
        .transpose()
        .map_err(|e| anyhow::anyhow!(e))?;
    let mut clean = run_once(s, a, None, &ctx).await?;
    let (file, code) = (clean.file.clone(), clean.code);
    if a.verdict && !a.once && clean.on_time && code == 0 && clean.signal.is_none() {
        confirm(s, a, &ctx, &mut clean).await?;
    }
    if !trying {
        // the program's own failure first: no verdict is read of it, and
        // `--verdict` says so with a code of its own (36.0: the program's
        // own 1 read as "worse"); its code is `show -f json`'s `run.exitCode`
        return Ok(match (clean.signal, clean.verdict) {
            (Some(15), _) => 143,
            // the program's own failure first; else a run not whole fails
            // as an operation that failed (no verdict is read of it)
            _ if clean.lost > 0 && code == 0 => 70,
            _ if a.verdict && code != 0 => {
                eprintln!(
                    "verdict: none, the program failed (exit {code}); sonde exits {}",
                    sonde_analysis::fixloop::PROGRAM_FAILED
                );
                sonde_analysis::fixloop::PROGRAM_FAILED
            }
            (None, v) if a.verdict => {
                // (no run of a program's own to compare: not told)
                let v = v.unwrap_or(sonde_analysis::fixloop::Verdict::Unclear);
                eprintln!("verdict: {} (exit {})", v.label(), v.exit_code());
                if let Some(why) = &clean.unclear {
                    eprintln!("  {why}");
                }
                v.exit_code()
            }
            _ => code,
        });
    }
    // a trial is read against a run that worked, to its end
    if let Some(signal) = clean.signal {
        eprintln!("\nNo trial: the clean run was interrupted.");
        return Ok(if code == 0 { 128 + signal } else { code });
    }
    if code != 0 {
        eprintln!(
            "\nNo trial: the clean run exited {code}. A trial is read against a run that worked: nothing was tried."
        );
        return Ok(code);
    }
    if clean.lost > 0 {
        eprintln!("\nNo trial: the clean run is incomplete (requests not written).");
        return Ok(70);
    }
    let clean_run = RunFile::open(&file).map_err(|e| anyhow::anyhow!(e))?;
    if clean_run.records.is_empty() {
        eprintln!("\nNo trial: the program sent no requests to fail.");
        return Ok(code);
    }
    // only a program that writes writes over itself, run after run: before
    // any run under a fault, each must have a place of its own (the demo
    // store is sonde's own, made anew)
    let place = sonde_analysis::trial_plan::place(&command, &clean_run.records);
    match place {
        Place::Shared if demo => {}
        // (warned, not refused: D-580)
        Place::Shared => eprintln!(
            "\nwarning: the program writes, and nothing gives each run a place of its own (no {{trial}} in the command, and the keys it wrote do not all name SONDE_TRIAL): every run of the trial writes to the same place.\n  Put {{trial}} in the command (-- python etl.py s3://scratch/etl-{{trial}}/), or SONDE_TRIAL in every key the program writes."
        ),
        // the program reads SONDE_TRIAL, as far as one run shows: said, and
        // never held to it (36.0 refused each write of a run under a fault
        // that did not name it, so a program writing under `clean/` by
        // chance broke under every fault, sonde's doing)
        Place::Seen if !demo => eprintln!(
            "\nnote: every key the program wrote has its run's name (clean) in it: taken as SONDE_TRIAL's. If that is chance, every run of the trial writes where the clean run wrote; {{trial}} in the command gives each run a place of its own."
        ),
        Place::Seen => {}
        Place::Named | Place::Reads => {}
    }
    let data = data_trial::plan(
        &data,
        asked.is_empty(),
        &project.file.data,
        &a.command,
        &clean_run.records,
        clean.wall_ms,
        place,
        demo,
    )
    .map_err(|_| super::usage_hint(data_trial::NoPlace::WHAT, data_trial::NoPlace::HOW))?;
    for n in &data.notes {
        eprintln!("note: {}.", n.en());
    }
    let scenarios = if !asked.is_empty() || data.alone {
        asked
    } else if !project.scenarios.is_empty() {
        project.scenarios
    } else {
        sonde_analysis::trial::choose(&clean_run.records, &clean_run.header.url)
    };
    let mut trying = sonde_analysis::trial::Trying::begin(&file, &clean_run.header)?;
    let color = std::io::stderr().is_terminal();
    match scenarios.len() {
        0 => {}
        1 => eprintln!("\nTrial: the command runs once more, under the scenario."),
        n => eprintln!("\nTrial: the command runs {n} more times, each under one scenario."),
    }
    let mut interrupted = None;
    // one column for every scenario's name, however long ("slow-first-byte"),
    // with room for a strength (":3")
    let width = scenarios
        .iter()
        .map(|s| s.name.len() + 3)
        .max()
        .unwrap_or(0);
    for scenario in scenarios {
        let under = Under {
            path: trying.path(&scenario),
            of: trying.of().to_string(),
            scenario,
            place: None,
            crash: None,
            aim: None,
            limit: None,
            again: false,
        };
        // (from where the clean run started: what that one wrote is no
        // work this one has done, 47.0)
        if let (Some(b), Ok(d)) = (&before, sonde_core::demo::builtin_server()) {
            d.restore(b);
        }
        let ran = run_once(s, a, Some(&under), &ctx).await?;
        if let Some(signal) = ran.signal {
            // half a run says nothing of the program: no verdict, no file
            let _ = std::fs::remove_file(&ran.file);
            interrupted = Some((signal, under.scenario.name.clone()));
            break;
        }
        let run = RunFile::open(&ran.file).map_err(|e| anyhow::anyhow!(e))?;
        let t = trying.judge(
            &under.scenario,
            &clean_run.records,
            code,
            &ran.file,
            &run.records,
            ran.code,
        );
        // the command's own time: what a delay costs is not all in requests
        (t.wall_ms, t.clean_wall_ms) = (ran.wall_ms, clean.wall_ms);
        eprintln!("{}", trial_line(t, color, width));
    }
    if interrupted.is_none() {
        let ep = super::endpoint_to_record(s, ctx.rec.endpoint.as_deref()).await?;
        let host = Tried {
            s,
            a,
            ctx: &ctx,
            before: before.as_ref(),
            of: trying.of().to_string(),
            color,
            width,
        };
        interrupted = data_trial::run(
            &host,
            &data,
            s.client(&ep)?,
            &clean.file,
            &clean_run,
            clean.wall_ms,
            &mut trying,
        )
        .await?
        .map(|under| (ctx.stop.signal().unwrap_or(2), under.to_string()));
    }
    let (trials, unkept) = trying.finish()?;
    if let Some(e) = unkept {
        eprintln!("warning: the program's verdicts could not be kept: {e}");
    }
    if let Some((signal, scenario)) = interrupted {
        eprintln!(
            "\nInterrupted under {scenario}: no verdict for it, and none for the scenarios after it."
        );
        return Ok(128 + signal);
    }
    use sonde_analysis::trial::Standing;
    let broke = trials
        .iter()
        .filter(|t| t.standing == Standing::Broke)
        .count();
    let standings: Vec<Standing> = trials.iter().map(|t| t.standing).collect();
    eprintln!("\n{}", trials_summary(&standings));
    // what did not survive, as findings of the clean run: why, at which
    // line, and what to change for the SDK (what survived since the trial
    // before, its verdict says)
    for o in sonde_analysis::trial::findings(&trials) {
        for line in super::fixloop::finding_lines(&o, None, &[], None, color) {
            eprintln!("{line}");
        }
    }
    let stem = file
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    eprintln!(
        "{}",
        paint(
            &format!(
                "each trial is a run: {} show {}",
                super::show::sonde_word(),
                sonde_analysis::trial::folder_for(&file)
                    .join(format!("{stem}.<scenario>.sonde"))
                    .display()
            ),
            "2",
            color
        )
    );
    // the next step: what did not survive, tried again once changed; as
    // `show`'s `verify` says it (sonde by its path, the store, `-o` beside
    // it, `--data-dir`: 40.0 built a bare `sonde run` of its own)
    if let Some(command) = super::show::verify_of(s, &file, &clean_run.header, &trials, true)
        .filter(|_| {
            trials
                .iter()
                .any(|t| matches!(t.standing, Standing::Broke | Standing::Degraded))
        })
    {
        eprintln!(
            "{}",
            paint(
                &format!("next: after a change, `{command}` tries what did not survive again"),
                "2",
                color
            )
        );
    }
    Ok(if broke > 0 { 1 } else { 0 })
}

/// The longest a program may have taken to be run again for its verdict:
/// a job of an hour is its author's to run again.
const AGAIN_WITHIN_MS: f64 = 5.0 * 60.0 * 1000.0;

/// How often a program is run again at most.
const AGAIN: usize = 2;

/// Runs the program again while the verdict of the run `was` rests on its
/// time alone, twice at most, and judges by the nearest of the times
/// ([`sonde_analysis::fixloop::time_gap`]): a machine busy for a moment
/// makes one run slow, seldom the next two. Those runs are not kept, the
/// time is, beside the run it confirms.
async fn confirm(s: &Arc<Sonde>, a: &RunArgs, ctx: &RunCtx, was: &mut Ran) -> anyhow::Result<()> {
    use sonde_analysis::fixloop::Verdict;
    if was.wall_ms > AGAIN_WITHIN_MS {
        eprintln!(
            "the verdict rests on one run's time; not run again to confirm it: it took {}",
            sonde_fmt::duration(was.wall_ms)
        );
        return Ok(());
    }
    let mut run = RunFile::open_lean(&was.file).map_err(|e| anyhow::anyhow!(e))?;
    run.header.incomplete = false;
    let prices = request_prices_for(s, &run.header.endpoint);
    let analysis = sonde_analysis::view::Analysis::of(&run, &prices);
    let named = a.since.as_ref().map(|f| super::runs::resolve(s, f));
    let since = || {
        super::fixloop::since_named(
            s,
            &was.file,
            &run.header,
            &run.records,
            &analysis,
            named.as_deref(),
        )
    };
    let mut now = since();
    for n in 0..AGAIN {
        eprintln!(
            "{}: running it {} to confirm{}",
            match sonde_analysis::fixloop::verdict(now.as_ref()) {
                Verdict::Worse => "only its time says worse",
                Verdict::Better => "only its time says better",
                _ => "only its time moved, not clearly",
            },
            if n == 0 { "again" } else { "a last time" },
            if n == 0 { " (--once does not)" } else { "" },
        );
        let ms = match again(s, a, ctx, was, run.records.len()).await? {
            Second::Took(ms) => ms,
            Second::Other(why) => {
                eprintln!("not confirmed: run again, {why}");
                break;
            }
            Second::Stopped(signal) => {
                was.signal = Some(signal);
                return Ok(());
            }
        };
        let change = now.as_ref().and_then(|s| s.change.as_ref());
        let ms = change.map_or(ms, |c| sonde_analysis::fixloop::nearer(c, ms));
        sonde_analysis::index::set(&was.file, sonde_analysis::index::Change::Again(ms));
        now = since();
        if let Some(c) = now.as_ref().and_then(|s| s.change.as_ref()) {
            eprintln!("{}", super::fixloop::time_moved(c));
        }
        if !now
            .as_ref()
            .is_some_and(sonde_analysis::fixloop::on_time_alone)
        {
            break;
        }
    }
    was.verdict = Some(sonde_analysis::fixloop::verdict(now.as_ref()));
    was.unclear = now.as_ref().and_then(sonde_analysis::fixloop::unclear_why);
    Ok(())
}

/// How a run made again ended: its time, as runs are compared; or why it
/// says nothing of the first's; or the signal that stopped sonde.
enum Second {
    Took(f64),
    Other(String),
    Stopped(i32),
}

/// The program of the run `was`, of `requests` requests, once more: its run
/// is read and let go.
async fn again(
    s: &Arc<Sonde>,
    a: &RunArgs,
    ctx: &RunCtx,
    was: &Ran,
    requests: usize,
) -> anyhow::Result<Second> {
    let dir = sonde_analysis::trial::folder_for(&was.file);
    std::fs::create_dir_all(&dir)?;
    let stem = was.file.file_stem().unwrap_or_default().to_string_lossy();
    let under = Under {
        scenario: sonde_proxy::fault::Scenario {
            name: "again".into(),
            about: String::new(),
            rules: Vec::new(),
        },
        of: was
            .file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path: sonde_analysis::run::fresh_path(&dir, &format!("{stem}.again")),
        place: Some(sonde_analysis::trial_plan::CLEAN.into()),
        crash: None,
        aim: None,
        // (ten times as long as it took: hung, not slow)
        limit: Some(std::time::Duration::from_secs_f64(
            (was.wall_ms / 100.0).max(60.0),
        )),
        again: true,
    };
    let ran = run_once(s, a, Some(&under), ctx).await;
    let read = RunFile::open_lean(&under.path);
    let _ = std::fs::remove_file(&under.path);
    let _ = std::fs::remove_dir(&dir);
    let (ran, run) = (ran?, read.map_err(|e| anyhow::anyhow!(e))?);
    if let Some(signal) = ran.signal {
        return Ok(Second::Stopped(signal));
    }
    if ran.stopped {
        return Ok(Second::Other("it did not end in ten times its time".into()));
    }
    if ran.code != 0 {
        return Ok(Second::Other(format!("it exited {}", ran.code)));
    }
    // (a program that did its work the first time does none the second: its
    // time is not that run's)
    let sent = run.records.len();
    if sonde_analysis::fixloop::another_run(requests, sent) {
        return Ok(Second::Other(format!(
            "it sent {sent} requests, not {requests}"
        )));
    }
    Ok(
        match sonde_analysis::run::compared_ms(&run.header, &run.records) {
            Some(ms) => Second::Took(ms),
            None => Second::Other("its time is not known".into()),
        },
    )
}

/// How `sonde run` runs a program for the trials of the data.
struct Tried<'a> {
    s: &'a Arc<Sonde>,
    a: &'a RunArgs,
    ctx: &'a RunCtx,
    before: Option<&'a sonde_core::demo::Snapshot>,
    of: String,
    color: bool,
    width: usize,
}

impl data_trial::Host for Tried<'_> {
    type Error = anyhow::Error;

    fn error(&self, text: String) -> anyhow::Error {
        anyhow::anyhow!(text)
    }

    async fn run(&self, once: data_trial::Once) -> anyhow::Result<data_trial::Ended> {
        let under = Under {
            path: once.path,
            of: self.of.clone(),
            scenario: once.scenario,
            place: Some(once.place),
            crash: once.crash,
            aim: once.aim,
            limit: Some(once.limit),
            again: false,
        };
        let ran = run_once(self.s, self.a, Some(&under), self.ctx).await?;
        Ok(data_trial::Ended {
            file: ran.file,
            code: ran.code,
            over: ran.stopped,
            cut: ran.signal.is_some(),
            told: ran.told,
        })
    }

    fn restore(&self) {
        if let (Some(b), Ok(d)) = (self.before, sonde_core::demo::builtin_server()) {
            d.restore(b);
        }
    }

    fn stopped(&self) -> bool {
        self.ctx.stop.signal().is_some()
    }

    async fn stop(&self) {
        self.ctx.stop.clone().asked().await;
    }

    async fn stop_again(&self) {
        self.ctx.stop.again().await;
    }

    fn plans(&self, text: &str) {
        eprintln!("\n{text}");
    }

    fn say(&self, note: sonde_analysis::phrase::Phrase) {
        eprintln!("  {}.", note.en());
    }

    fn judged(&self, t: &sonde_analysis::trial::Trial) {
        eprintln!("{}", trial_line(t, self.color, self.width));
    }
}

/// Reads a trial's output to its end (another program may hold it open past
/// its own: then for a moment after it ended), for what it says of a failure.
fn hear_out(
    out: Option<impl tokio::io::AsyncRead + Unpin + Send + 'static>,
    ended: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<std::collections::BTreeSet<u64>> {
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut told = sonde_analysis::data::Telling::default();
        let Some(mut out) = out else {
            return told.ends();
        };
        let mut ended = ended;
        let over = async {
            let _ = ended.wait_for(|e| *e).await;
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        };
        tokio::pin!(over);
        let mut buf = vec![0u8; 16 << 10];
        loop {
            tokio::select! {
                biased;
                n = out.read(&mut buf) => match n {
                    Ok(n) if n > 0 => told.hears(&buf[..n]),
                    _ => break,
                },
                () = &mut over => break,
            }
        }
        told.ends()
    })
}

/// What a trial's runs came to, in a sentence: "did not break" only when
/// every scenario was judged; the ones that were not are said.
fn trials_summary(standings: &[sonde_analysis::trial::Standing]) -> String {
    use sonde_analysis::trial::Standing;
    let count = |s: Standing| standings.iter().filter(|t| **t == s).count();
    let (broke, refused, untested, unclear) = (
        count(Standing::Broke),
        count(Standing::Refused),
        count(Standing::Untested),
        count(Standing::Unclear),
    );
    let judged = standings.len() - refused - untested - unclear;
    let degraded = count(Standing::Degraded);
    let mut unjudged = Vec::new();
    if refused > 0 {
        unjudged.push(format!("{refused} refused by the recording policy"));
    }
    if untested > 0 {
        unjudged.push(format!("{untested} met no request of the program's"));
    }
    if unclear > 0 {
        unjudged.push(format!("{unclear} cannot be told from what it left"));
    }
    let unjudged = unjudged.join(", ");
    match (judged, broke) {
        (0, _) if refused + unclear == 0 => {
            "Nothing was tried: no scenario met a request of the program's.".to_string()
        }
        (0, _) => format!("Nothing was judged: {unjudged}."),
        // (degraded: it went on, and what it went on without is its user's to look at)
        (_, 0) if degraded > 0 => {
            let rest = if unjudged.is_empty() {
                String::new()
            } else {
                format!("; not judged: {unjudged}")
            };
            format!(
                "The program did not break, but was degraded under {degraded} of {judged}: check what it left{rest}."
            )
        }
        (_, 0) if unjudged.is_empty() && count(Standing::Told) > 0 => {
            "The program did not break: refused a request for good, it said what failed, and exited 0."
                .to_string()
        }
        (_, 0) if unjudged.is_empty() && count(Standing::Leftovers) > 0 => format!(
            "The program did not break; it left more objects than its clean run under {}.",
            count(Standing::Leftovers)
        ),
        (_, 0) if unjudged.is_empty() => "The program did not break.".to_string(),
        (_, 0) => {
            format!("The program did not break under the {judged} judged; not judged: {unjudged}.")
        }
        _ if unjudged.is_empty() => format!("The program broke under {broke} of {judged}."),
        _ => format!("The program broke under {broke} of {judged} judged; not judged: {unjudged}."),
    }
}

/// A trial's line: its standing, the scenario, what happened.
/// A trial's row: its standing, what was asked (in a column `width` wide
/// at least, so rows of long names stay aligned), and what happened.
pub fn trial_line(t: &sonde_analysis::trial::Trial, color: bool, width: usize) -> String {
    use sonde_analysis::trial::Standing;
    let code = match t.standing {
        Standing::Survived | Standing::Leftovers | Standing::Told => "32",
        Standing::Degraded => "33",
        Standing::Broke => "31",
        Standing::Untested | Standing::Unclear => "2",
        Standing::Refused => "33",
    };
    format!(
        "  {}  {:<w$} {}",
        paint(&format!("{:<9}", t.standing.label()), code, color),
        t.asked(),
        t.line(),
        w = width.max(14)
    )
}

/// The scenarios named, as `run` takes them: `--trial=slowdown:3,cut-body`.
pub(super) fn trial_arg(scenarios: &[String]) -> String {
    format!(
        "--trial={}",
        sonde_analysis::program::shell_join(&[scenarios.join(",")])
    )
}

fn named_scenario(
    name: &str,
    project: &[sonde_proxy::fault::Scenario],
) -> anyhow::Result<sonde_proxy::fault::Scenario> {
    if let Some(s) = project.iter().find(|s| s.name == name) {
        return Ok(s.clone());
    }
    let asked = sonde_proxy::fault::scenario_asked(name)
        .map_err(|e| super::usage(format!("--trial={e}")))?;
    asked.ok_or_else(|| {
        let known: Vec<String> = sonde_proxy::fault::scenarios()
            .iter()
            .chain(project)
            .cloned()
            .chain(data_trial::NAMES.iter().filter_map(|n| sonde_proxy::fault::data_scenario(n)))
            .map(|s| format!("  {:<14} {}", s.name, s.about))
            .collect();
        super::usage_hint(
            format!(
                "--trial={name}: no such scenario. The scenarios:\n{}",
                known.join("\n")
            ),
            "--trial=NAME, a scenario the message lists (`--trial` alone tries those chosen from what the program did)",
        )
    })
}

/// One run of the command, recorded: the run's file and the program's
/// exit code. Under a scenario, the proxy answers with its faults.
pub(super) async fn run_once(
    s: &Arc<Sonde>,
    a: &RunArgs,
    under: Option<&Under>,
    ctx: &RunCtx,
) -> anyhow::Result<Ran> {
    use tokio::io::AsyncWriteExt;
    let command = sonde_analysis::program::shell_join(&a.command);
    // `-o FILE` is recorded beside it under a name of its own and put in
    // its place at the end: two runs given one file never write into, or
    // print, each other's
    let target = ctx.rec.out.clone().filter(|_| under.is_none());
    let rec = match &target {
        Some(t) => {
            // (its earlier verdicts go now, as a run recorded again)
            sonde_analysis::trial::remove(t);
            // one to this file sonde was stopped in is kept, said, beside it
            for was in sonde_analysis::run::recover(t, false) {
                sonde_analysis::index::note_elsewhere(&s.paths().runs(), &was);
                eprintln!(
                    "sonde: a run to {} that sonde was stopped in is kept as {} (incomplete)",
                    t.display(),
                    was.display()
                );
            }
            // listed already: one this sonde is stopped in is found by `runs`
            sonde_analysis::index::note_elsewhere(&s.paths().runs(), t);
            Recording {
                out: Some(sonde_analysis::run::recording_path(t)),
                ..ctx.rec.clone()
            }
        }
        None => ctx.rec.clone(),
    };
    let mut started = start_under(
        s,
        &rec,
        SocketAddr::from(([127, 0, 0, 1], 0)),
        Some(command),
        false,
        &Of {
            name: ctx.name.clone(),
            under,
            made: Some(ctx.made.clone()),
            trying: ctx.trying,
            latency_ms: a.latency,
        },
    )
    .await?;
    let (mut set, unset) = started.proxy.env();
    // what a container is given: the recording's own variables, by name,
    // and the files they name (a --tls certificate)
    let for_container: (Vec<String>, Vec<String>) = (
        set.iter().map(|(k, _)| k.clone()).collect(),
        set.iter()
            .filter(|(_, v)| std::path::Path::new(v).is_file())
            .map(|(_, v)| v.clone())
            .collect(),
    );
    if ctx.callers {
        set.extend(sonde_proxy::callers::caller_env(&s.paths().python_hook())?);
    }
    // where the program is as it runs: written by its hook, read below (a
    // trial's runs are read for their requests alone)
    let folder = (ctx.callers && under.is_none())
        .then(|| sonde_analysis::vitals::Folder::make(&s.paths().data_dir))
        .flatten();
    set.extend(folder.as_ref().map(|f| f.env()));
    // each run a place of its own, if the command asks for one: `{trial}`
    // in the command (and SONDE_TRIAL) is "clean", then the scenario's name.
    // A run that no trial follows is left as it was written.
    let trial = under.map_or("clean", |u| u.name());
    // keys under the run's own place are its own to remove
    if ctx.trying {
        for place in sonde_analysis::trial::places(&a.command, trial) {
            ctx.made.own_place(&place);
        }
    }
    let placed = |word: &String| {
        if ctx.trying {
            word.replace("{trial}", trial)
        } else {
            word.clone()
        }
    };
    let words: Vec<String> = a.command.iter().map(placed).collect();
    // the JVM engines read s3a's endpoint from their command line, not
    // from AWS_ENDPOINT_URL (a Python program that starts Spark, from
    // PYSPARK_SUBMIT_ARGS)
    let plain = started.proxy.plain_url();
    let region = set
        .iter()
        .find(|(k, _)| k == "AWS_REGION")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    set.push((
        "PYSPARK_SUBMIT_ARGS".into(),
        sonde_proxy::jvm::pyspark_submit_args(
            std::env::var("PYSPARK_SUBMIT_ARGS").ok().as_deref(),
            &plain,
            &region,
        ),
    ));
    let words = match sonde_proxy::jvm::with_settings(&words, &plain, &region) {
        Some((engine, argv)) => {
            if under.is_none() {
                eprintln!("{}", engine_note(engine, &words));
            }
            argv
        }
        None => words,
    };
    // the DuckDB CLI reads its endpoint from SQL: an init file of its own
    // (removed with the run)
    let duckdb_init = DuckdbInit::write(s, &words, &plain);
    let words = match duckdb_init
        .as_ref()
        .and_then(|f| sonde_proxy::clients::duckdb_with_init(&words, &f.0.to_string_lossy()))
    {
        Some(argv) => {
            if under.is_none() {
                eprintln!("sonde: duckdb is given its endpoint with -init (SET s3_*)");
            }
            argv
        }
        None => words,
    };
    // a container reaches sonde on the host's network
    let words =
        match sonde_proxy::container::with_settings(&words, &for_container.0, &for_container.1) {
            Some(argv) => {
                if under.is_none() {
                    eprintln!("{}", container_note(&words));
                }
                argv
            }
            None => words,
        };
    let program = words[0].clone();
    let mut child = tokio::process::Command::new(&program);
    child.args(&words[1..]);
    if ctx.trying {
        child.env("SONDE_TRIAL", trial);
    }
    for k in &unset {
        child.env_remove(k);
    }
    for (k, v) in &set {
        child.env(k, v);
    }
    if under.is_some() {
        // a trial's output is the clean run's again: not shown, and listened
        // to for what it says of a failure (`data::Telling`)
        child.stdout(std::process::Stdio::piped());
        child.stderr(std::process::Stdio::piped());
    }
    let output = (under.is_none() && ctx.output)
        .then(|| super::heard::Heard::begin(&mut child, started.writer.clone()));
    // a run is a process group of its own, so that ending it ends what it
    // started too (a supervisor's children, a shell's pipeline). Not the
    // clean run at a terminal: its program may read the keyboard, and
    // Ctrl-C reaches it there by itself.
    let own_group = cfg!(unix) && (under.is_some() || !std::io::stdin().is_terminal());
    #[cfg(unix)]
    if own_group {
        child.process_group(0);
    }
    match (&ctx.input, under.is_some()) {
        // fed by a pipe: every run reads what the first read
        (Some(_), _) => {
            child.stdin(std::process::Stdio::piped());
        }
        // a terminal answers one run, not four
        (None, true) => {
            child.stdin(std::process::Stdio::null());
        }
        (None, false) => {}
    }
    let began = std::time::Instant::now();
    let began_at = chrono::Utc::now();
    // sonde ended, killed even (SIGKILL has no handler), ends its program
    // too: a process of its own watches for it (39.0: left running), as
    // for the app's Run; ready before the program starts (Windows: `sonde
    // guard PID`, sonde's own, once it has). A sonde killed between the
    // spawn and `watch` still leaves its program unwatched (a narrower
    // window than 39's)
    let mut guard = sonde_core::process::ProgramGuard::ready();
    let spawned = child.spawn();
    // (it holds the program's ends of its pipes: they end with the program)
    drop(child);
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            // nothing ran: no run of it
            shut_down(&mut started.proxy, SHUTDOWN_GRACE).await;
            let path = started.path.clone();
            drop(started);
            let _ = std::fs::remove_file(&path);
            return Err(anyhow::Error::new(super::Failed {
                text: format!("cannot start {program}: {e}"),
                code: "cannot-start",
                hint: Some(
                    "check the command after `--`: the program is on PATH, or give its path".into(),
                ),
            }));
        }
    };
    guard.watch(child.id(), own_group, std::env::current_exe().ok());
    let (over_said, ended_too) = tokio::sync::watch::channel(false);
    let heard = under.is_some().then(|| {
        (
            hear_out(child.stdout.take(), ended_too.clone()),
            hear_out(child.stderr.take(), ended_too),
        )
    });
    let watch = under
        .is_none()
        .then(|| sonde_analysis::vitals::Watch::begin(child.id(), folder, started.writer.clone()));
    let feeder = match (&ctx.input, child.stdin.take()) {
        (Some(kept), Some(mut to)) if under.is_none() => {
            // sonde's input, to the program and kept: read on a thread of
            // its own, which a program that reads none of it leaves waiting
            // (a few chunks ahead at most: a program that reads slowly
            // slows whoever writes to sonde, as a pipe would)
            let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(8);
            std::thread::spawn(move || {
                use std::io::Read;
                let mut buf = vec![0u8; 64 << 10];
                let mut stdin = std::io::stdin().lock();
                while let Ok(n) = stdin.read(&mut buf) {
                    if n == 0 || tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            });
            let kept = kept.clone();
            Some(tokio::spawn(async move {
                while let Some(chunk) = rx.recv().await {
                    kept.lock().expect("input").push(&chunk);
                    if to.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
                // its end is the program's end of input
                drop(to);
            }))
        }
        (Some(kept), Some(mut to)) => {
            let again = kept.lock().expect("input").again();
            Some(tokio::spawn(async move {
                match again {
                    Again::Bytes(bytes) => {
                        let _ = to.write_all(&bytes).await;
                    }
                    // from the file it was kept in, a piece at a time
                    Again::File(file) => {
                        let mut from = tokio::fs::File::from_std(file);
                        let _ = tokio::io::copy(&mut from, &mut to).await;
                    }
                    Again::Lost => {}
                }
                drop(to);
            }))
        }
        _ => None,
    };
    let mut stop = ctx.stop.clone();
    let mut signal = stop.signal();
    // where it is as it goes, once a second
    let mut progress = super::progress::Progress::default();
    let mut sent = started.log.subscribe();
    let (mut requests, mut over) = (0u64, false);
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
    let terminal = std::io::stderr().is_terminal();
    let crash = under.and_then(|u| u.crash.clone());
    let limit = under.and_then(|u| u.limit);
    let (mut ended, mut stopped) = (false, false);
    let end = |child: &mut tokio::process::Child| {
        // (Windows: its tree, there being no group)
        if !((own_group || cfg!(windows)) && signal_group(child, true)) {
            let _ = child.start_kill();
        }
    };
    let status = loop {
        tokio::select! {
            st = child.wait() => break st?,
            _ = tick.tick(), if watch.is_some() => {
                while let Ok(id) | Err(TryRecvError::Lagged(id)) = sent.try_recv() {
                    requests = requests.max(id);
                }
                if let Some(h) = &output {
                    h.resized();
                }
                let now = watch.as_ref().and_then(|w| w.now());
                let last = a.live.then(|| started.log.get(requests)).flatten();
                let said = progress.tick(&super::progress::At {
                    s: began.elapsed().as_secs_f64(),
                    requests,
                    last: last.map(|r| {
                        let of = [r.bucket.as_deref(), r.key.as_deref()];
                        let of: Vec<&str> = of.into_iter().flatten().collect();
                        format!("{} {}", r.kind, of.join("/"))
                    }),
                    now: now.as_ref(),
                    live: a.live,
                    terminal,
                });
                match said {
                    Some(super::progress::Say::Over(l)) => {
                        eprint!("{}{l}", sonde_fmt::erase_line());
                        over = true;
                    }
                    Some(super::progress::Say::Line(l)) => {
                        let erase = if over { sonde_fmt::erase_line() } else { String::new() };
                        eprintln!("{erase}{l}");
                        over = false;
                    }
                    None => {}
                }
            }
            // the write it is to be ended at, made and never answered
            () = async {
                match &crash {
                    Some(c) => c.reached(data_trial::CRASH_PATIENCE).await,
                    None => std::future::pending().await,
                }
            }, if !ended => {
                ended = true;
                end(&mut child);
            }
            () = async {
                match limit {
                    Some(l) => tokio::time::sleep_until((began + l).into()).await,
                    None => std::future::pending().await,
                }
            }, if !ended => {
                (ended, stopped) = (true, true);
                end(&mut child);
            }
            n = stop.asked() => {
                signal = Some(n);
                // Ctrl-C is the clean run's program's to answer: it is
                // waited for, and what it sent is kept (in a group of its
                // own the signal is passed on to it). A trial's run is
                // ended, and so is any run sonde is told to terminate: the
                // whole of it, not its first process alone.
                if under.is_some() || n == 15 {
                    end(&mut child);
                } else if own_group {
                    signal_group(&child, false);
                }
            }
        }
    };
    let wall_ms = began.elapsed().as_secs_f64() * 1000.0;
    if let Some(h) = output {
        let _ = tokio::task::spawn_blocking(move || h.end()).await;
    }
    if over {
        eprint!("{}", sonde_fmt::erase_line());
    }
    guard.release();
    if let Some(w) = watch {
        w.end();
    }
    if let Some(f) = feeder {
        f.abort();
    }
    let mut told = std::collections::BTreeSet::new();
    let _ = over_said.send(true);
    if let Some((a, b)) = heard {
        told.extend(a.await.unwrap_or_default());
        told.extend(b.await.unwrap_or_default());
    }
    // a run sonde ended on SIGTERM ended as sonde does (143), whatever
    // signal took its processes down
    let code = match signal {
        Some(15) => 143,
        _ => exit_code(status),
    };
    // requests still in flight are recorded before the file is read and packed
    shut_down(&mut started.proxy, SHUTDOWN_GRACE).await;
    // what finishes after this is not the run's (it is read, packed and put
    // in its place next): counted, and said at the end
    started.writer.seal();
    started.writer.flush()?;
    if let Some(lost) = started.writer.not_written() {
        eprintln!("sonde: {lost}");
    }
    // requests lost (a full disk): the run is not whole, said and kept so
    let lost = started.writer.lost();
    let mut verdict = None;
    let mut unclear = None;
    let mut on_time = false;
    if under.is_none() {
        // read before it is put in its place: this run's, whatever another does
        let mut run = RunFile::open_lean(&started.path).map_err(|e| anyhow::anyhow!(e))?;
        // as the file will say once finished
        run.header.program_start = Some(began_at);
        run.header.program_ms = Some(sonde_analysis::run::program_ms(wall_ms));
        run.header.incomplete = lost > 0;
        if let Some(t) = &target {
            // a program that failed writes over no run with `--force`: the
            // `verify` an agent ran from another folder, or before its fix
            // was whole, kept beside it (40.0: the run before it lost)
            let failed = signal.is_none() && code != 0;
            let taken;
            (started.path, taken) = place(&started.path, t, a.force && !failed)?;
            if taken && !(failed && a.force) {
                eprintln!(
                    "sonde: {} was written by another run meanwhile: this run is {}",
                    t.display(),
                    started.path.display()
                );
            } else if taken {
                eprintln!(
                    "sonde: the program failed (exit {code}){}: {} is kept as it was, and this run is {}",
                    if run.records.is_empty() {
                        // run from another folder than the run it is
                        // compared with: its program's paths are that one's
                        let there = a
                            .since
                            .as_ref()
                            .and_then(|f| {
                                sonde_analysis::run::read_header(&super::runs::resolve(s, f))
                            })
                            .and_then(|h| h.cwd)
                            .filter(|c| Some(c.as_str()) != run.header.cwd.as_deref());
                        format!(
                            " before any request, run in {}{}",
                            run.header.cwd.as_deref().unwrap_or("this folder"),
                            there
                                .map(|c| format!(
                                    " (the run it is compared with ran in {c}: run it there)"
                                ))
                                .unwrap_or_default()
                        )
                    } else {
                        String::new()
                    },
                    t.display(),
                    started.path.display()
                );
            }
            // a new run at that path: nothing the index kept of a file
            // there before (its title, its trials) is this one's
            sonde_analysis::index::forget(&started.path);
            // listed with the data directory's runs
            sonde_analysis::index::note_elsewhere(&s.paths().runs(), &started.path);
        }
        // kept as the app keeps it: a run that failed is compared with none
        sonde_analysis::index::set(&started.path, sonde_analysis::index::Change::Exit(code));
        let color = std::io::stderr().is_terminal();
        let prices = request_prices_for(s, &run.header.endpoint);
        let mut analysis = sonde_analysis::view::Analysis::of(&run, &prices);
        sonde_analysis::program::mark_expected(
            &mut analysis.observations,
            &super::check::expect_of(&run.header),
        );
        // what is kept on purpose is acted on last: an agent applying
        // `diagnoses[0]` does not undo it
        sonde_analysis::program::expected_last(&mut analysis.diagnoses, &analysis.observations);
        // written with `-o`: the command that records it again beside it
        let again = target
            .as_ref()
            .and_then(|_| super::show::verify_command(s, &started.path, &run.header, &[], true));
        // against the program's run before: what the change did. A trial's
        // clean run of another command is compared with none
        let apart = ctx.trying && sonde_analysis::fixloop::tried_apart(&started.path, &run.header);
        let since = (!apart)
            .then(|| {
                super::fixloop::since_named(
                    s,
                    &started.path,
                    &run.header,
                    &run.records,
                    &analysis,
                    a.since
                        .as_ref()
                        .map(|f| super::runs::resolve(s, f))
                        .as_deref(),
                )
            })
            .flatten();
        verdict = Some(sonde_analysis::fixloop::verdict(since.as_ref()));
        on_time = since
            .as_ref()
            .is_some_and(sonde_analysis::fixloop::on_time_alone);
        // or why there is nothing to tell it against (36.0)
        unclear = since
            .as_ref()
            .and_then(sonde_analysis::fixloop::unclear_why)
            .or_else(|| super::show::since_missing(s, &started.path, &run.header, since.as_ref()));
        // a trial's clean run: its head line, then the verdicts (its plan
        // is `show`'s); a run again: what changed
        print_summary_of(
            &analysis,
            &run.header,
            &started.path,
            color,
            false,
            false,
            since.as_ref().map(|s| (s, false)),
            if ctx.trying {
                Says::Head
            } else {
                Says::Changes
            },
            again.as_deref(),
        );
        if apart && !ctx.trying {
            eprintln!(
                "{}",
                paint(
                    "not compared with the program's runs: a trial of another command",
                    "2",
                    color
                )
            );
        }
        // DuckDB in the program's own process reads no AWS_ENDPOINT_URL: its
        // requests went elsewhere (real AWS refused sonde's keys), unseen
        // here (39.0: nothing said)
        if signal.is_none()
            && duckdb_init.is_none()
            && (code != 0 || run.records.is_empty())
            && !analysis.elsewhere.iter().any(|g| g.client == "DuckDB")
            && uses_duckdb(&a.command)
        {
            eprintln!(
                "{}",
                paint(
                    &format!(
                        "the program uses DuckDB, which does not read AWS_ENDPOINT_URL: its requests go to S3 itself unless it is pointed at sonde ({})",
                        sonde_analysis::phrase::p("pointed.duckdb", &[]).en()
                    ),
                    "33",
                    color
                )
            );
        }
        // stopped from outside: said as such, not as a program that failed
        // (nor as one that sent nothing)
        match stopped_text(signal) {
            Some(why) => eprintln!("{}", paint(&why, "33", color)),
            None if run.records.is_empty() => {
                let gone = &analysis.elsewhere;
                eprintln!(
                    "{}",
                    if gone.is_empty() {
                        no_requests(&a.command, run.header.endpoint == "demo")
                    } else {
                        went_elsewhere(gone)
                    }
                )
            }
            None => {}
        }
    }
    // finished: compressed to a tenth or less, still a .sonde file (held
    // until then: no other sonde takes it for one it was stopped in)
    let file = started.path.clone();
    said_late(&started.writer);
    let held = started.writer.hold();
    drop(started);
    let ended = sonde_analysis::run::Ended {
        start: began_at,
        ms: wall_ms,
        exit: Some(code),
    };
    let _ = sonde_analysis::run::finish_as(&file, Some(ended), lost > 0);
    drop(held);
    if target.is_some() {
        note_recorded(s, &file);
    }
    Ok(Ran {
        file,
        code,
        lost,
        wall_ms,
        signal,
        stopped,
        told,
        verdict,
        unclear,
        on_time,
    })
}

/// An error of the file at `path`, said with its path.
fn named(path: &std::path::Path, e: std::io::Error) -> std::io::Error {
    std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

/// Puts a finished recording at `target`: over a file there only with
/// `force`. A file there is otherwise kept (one another run put there
/// meanwhile), and this one goes beside it under a fresh name: true then,
/// for the caller to say.
fn place(
    recorded: &std::path::Path,
    target: &std::path::Path,
    force: bool,
) -> anyhow::Result<(PathBuf, bool)> {
    if force {
        std::fs::rename(recorded, target).map_err(|e| named(target, e))?;
        return Ok((target.to_path_buf(), false));
    }
    // a link made new is refused when the name is taken, as a rename is not
    match std::fs::hard_link(recorded, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(recorded);
            Ok((target.to_path_buf(), false))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let stem = target
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "run".into());
            let fresh = sonde_analysis::run::fresh_path(&runs_dir(target), &stem);
            std::fs::rename(recorded, &fresh).map_err(|e| named(&fresh, e))?;
            Ok((fresh, true))
        }
        // a file system without links: the name is looked at, then taken
        Err(_) if target.symlink_metadata().is_err() => {
            std::fs::rename(recorded, target).map_err(|e| named(target, e))?;
            Ok((target.to_path_buf(), false))
        }
        Err(e) => Err(named(target, e).into()),
    }
}

/// What sonde wrote on an engine's command line, and whether the program's
/// own arguments overrule it.
fn engine_note(engine: sonde_proxy::jvm::Engine, command: &[String]) -> String {
    let how = match engine {
        sonde_proxy::jvm::Engine::Spark => "--conf spark.hadoop.fs.s3a.*",
        sonde_proxy::jvm::Engine::Flink => "-Ds3.*",
    };
    match sonde_proxy::jvm::own_endpoint(command) {
        Some(own) => format!(
            "warning: sonde gave {} its endpoint ({how}), but the command names its own ({own}): those requests go there, not through sonde",
            command[0]
        ),
        None => format!("sonde: {} is given its endpoint with {how}", command[0]),
    }
}

/// The init file a DuckDB CLI is given ([`sonde_proxy::clients`]): in
/// sonde's data folder (one a run), removed when the run ends.
struct DuckdbInit(PathBuf);

impl DuckdbInit {
    /// Written for a command that runs the DuckDB CLI with no init file of
    /// its own; none otherwise, or when it cannot be written.
    fn write(s: &Sonde, command: &[String], endpoint: &str) -> Option<Self> {
        sonde_proxy::clients::duckdb_with_init(command, "")?;
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        let rc =
            home.and_then(|h| std::fs::read_to_string(PathBuf::from(h).join(".duckdbrc")).ok());
        let sql = sonde_proxy::clients::duckdb_init(endpoint, rc.as_deref());
        let dir = s.paths().data_dir.join("duckdb");
        std::fs::create_dir_all(&dir).ok()?;
        // (the port: one file a recording)
        let port = endpoint.rsplit(':').next().unwrap_or("0");
        let path = dir.join(format!("init-{port}.sql"));
        Self::write_private(path, &sql).ok()
    }

    /// The file made new and the owner's alone (0600) from its first byte:
    /// it holds what `~/.duckdbrc` holds, a `CREATE SECRET` among it. One
    /// left by a run that died is removed, never written through.
    fn write_private(path: PathBuf, sql: &str) -> std::io::Result<Self> {
        use std::io::Write;
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = reqlog::private::create_new(&path)?;
        let init = Self(path);
        file.write_all(sql.as_bytes())?;
        Ok(init)
    }
}

impl Drop for DuckdbInit {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What sonde added to a container's command line, and whether the
/// command's own network keeps the container from reaching sonde.
fn container_note(command: &[String]) -> String {
    match sonde_proxy::container::own_network(command) {
        Some(net) if net != "host" => format!(
            "warning: the container is on network {net}: sonde listens on the host's 127.0.0.1, which it may not reach (`--network host` does)"
        ),
        _ => format!(
            "sonde: {} is given the host's network and the recording's variables by name (--network host -e …)",
            command[0]
        ),
    }
}

/// Signals the process group `child` leads: an interrupt, or (`kill`) its
/// end. Whether it was sent.
#[cfg(unix)]
fn signal_group(child: &tokio::process::Child, kill: bool) -> bool {
    use rustix::process::{Pid, Signal, kill_process_group};
    let signal = if kill { Signal::KILL } else { Signal::INT };
    child
        .id()
        .and_then(|id| Pid::from_raw(id as i32))
        .is_some_and(|pid| kill_process_group(pid, signal).is_ok())
}

/// Windows: its end is the process and every process it started (there is
/// no group to signal; `start_kill` ends the first process alone). An
/// interrupt is not sent: Ctrl-C reaches every process of the console.
#[cfg(windows)]
fn signal_group(child: &tokio::process::Child, kill: bool) -> bool {
    kill && child.id().is_some_and(sonde_core::process::end_tree)
}

#[cfg(not(any(unix, windows)))]
fn signal_group(_child: &tokio::process::Child, _kill: bool) -> bool {
    false
}

/// `sonde guard PID [--group]`: waits for a word from the sonde that
/// started it on stdin; at its end with none (sonde ended first), ends the
/// program PID (its process group, `--group`; Windows: its tree). Windows'
/// [`sonde_core::process::ProgramGuard`]; elsewhere a shell waits.
pub fn guard(pid: u32, group: bool) -> i32 {
    use std::io::Read;
    let mut b = [0u8; 1];
    let read = loop {
        match std::io::stdin().read(&mut b) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            r => break r.unwrap_or(0),
        }
    };
    if read == 0 {
        end_program(pid, group);
    }
    0
}

#[cfg(unix)]
fn end_program(pid: u32, group: bool) {
    use rustix::process::{Pid, Signal, kill_process, kill_process_group};
    if let Some(pid) = Pid::from_raw(pid as i32) {
        if group {
            let _ = kill_process_group(pid, Signal::KILL);
        } else {
            let _ = kill_process(pid, Signal::KILL);
        }
    }
}

#[cfg(windows)]
fn end_program(pid: u32, _group: bool) {
    sonde_core::process::end_tree(pid);
}

#[cfg(not(any(unix, windows)))]
fn end_program(_pid: u32, _group: bool) {}

/// What a run stopped by a signal sonde was sent says: `sonde was sent
/// SIGTERM: the program was stopped (exit 143)`.
fn stopped_text(signal: Option<i32>) -> Option<String> {
    match signal? {
        15 => Some("sonde was sent SIGTERM: the program was stopped (exit 143)".into()),
        2 => Some("interrupted (Ctrl-C): the program was stopped (exit 130)".into()),
        _ => None,
    }
}

/// The program's exit code as a shell gives it: its own, or 128 and the
/// signal that ended it.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

/// What to try when a program sent sonde nothing: most clients read
/// AWS_ENDPOINT_URL, some need the endpoint said their own way; the lines
/// of the clients the command names, and where the others' are. The app
/// says the same lines ([`sonde_analysis::pointed`]). On the demo's store,
/// that it sent nothing alone.
/// Whether the command runs DuckDB in a program of its own: a word of it,
/// or a script it names (a few MiB at most) that imports it.
fn uses_duckdb(command: &[String]) -> bool {
    command.iter().any(|w| {
        let p = std::path::Path::new(w);
        let named = w.to_ascii_lowercase().contains("duckdb");
        let script = !named
            && std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() < 4 << 20)
            && std::fs::read(p).is_ok_and(|b| {
                String::from_utf8_lossy(&b)
                    .to_ascii_lowercase()
                    .contains("duckdb")
            });
        named || script
    })
}

/// Nothing reached sonde, and where the program's requests went.
fn went_elsewhere(gone: &[sonde_analysis::pointed::Gone]) -> String {
    let mut said = format!(
        "\n{}",
        sonde_analysis::pointed::no_requests_elsewhere(gone).en()
    );
    for g in gone {
        said.push_str(&format!("\n  {}", g.text));
    }
    said
}

fn no_requests(command: &[String], demo: bool) -> String {
    if demo {
        return format!("\n{}", sonde_analysis::pointed::no_requests_demo().en());
    }
    format!("\n{}", sonde_analysis::pointed::no_requests(command).en())
}

#[cfg(test)]
mod tests {
    /// 35.0.1's `run --listen` ended at once when no signal could be
    /// listened for: the sender gone read as a stop. Now it waits on.
    #[tokio::test]
    async fn no_signal_listened_for_is_no_stop() {
        let (tx, rx) = tokio::sync::watch::channel(0);
        drop(tx);
        let mut stop = super::Stop(rx);
        let waited =
            tokio::time::timeout(std::time::Duration::from_millis(100), stop.asked()).await;
        assert!(waited.is_err(), "a sender gone is no signal");
        assert_eq!(stop.signal(), None);
    }

    use super::*;

    /// 33.0's review: the init file (a copy of `~/.duckdbrc`, where a
    /// `CREATE SECRET` is kept) was written with the umask's permissions.
    #[cfg(unix)]
    #[test]
    fn duckdbs_init_file_is_the_owners_alone_and_goes_with_the_run() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("init-1.sql");
        // one a run that died left, readable by all: not written through
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let init =
            DuckdbInit::write_private(path.clone(), "CREATE SECRET (KEY_ID 'k');\n").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "CREATE SECRET (KEY_ID 'k');\n"
        );
        drop(init);
        assert!(!path.exists());
    }

    #[test]
    fn nothing_reached_names_the_programs_own_way_first() {
        let first = |c: &str| {
            let words: Vec<String> = c.split_whitespace().map(String::from).collect();
            no_requests(&words, false)
                .lines()
                .nth(2)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        assert!(first("s5cmd ls s3://b").starts_with("s5cmd"));
        assert!(first("docker run amazon/aws-cli s3 ls").starts_with("a container"));
        assert!(first("python3 job_with_duckdb.py").starts_with("boto3"));
        assert!(first("/usr/bin/rclone ls remote:b").starts_with("rclone"));
        // a program that names no client: where every client's way is, no table
        let any = no_requests(&["./job".into()], false);
        assert_eq!(any.lines().filter(|l| l.starts_with("  ")).count(), 0);
        assert!(any.contains("docs/recording.md") && any.contains("SONDE"));
        // the demo's: that it sent nothing, alone
        assert_eq!(
            no_requests(&["./job".into()], true).trim(),
            sonde_analysis::pointed::no_requests_demo().en()
        );
    }

    #[test]
    fn an_input_past_its_limit_is_kept_in_a_file_and_read_again_whole() {
        use std::io::Read;
        let mut kept = KeptInput {
            limit: 10,
            ..Default::default()
        };
        kept.push(b"12345");
        kept.push(b"678");
        assert!(kept.file.is_none(), "small: in memory");
        assert!(matches!(kept.again(), Again::Bytes(b) if b == b"12345678"));
        kept.push(b"9abcdef");
        kept.push(b"gh");
        assert!(
            kept.file.is_some() && kept.head.is_empty(),
            "past it: a file"
        );
        // every run reads all of it, from its start
        for _ in 0..2 {
            let Again::File(mut f) = kept.again() else {
                panic!("kept in its file");
            };
            let mut all = String::new();
            f.read_to_string(&mut all).unwrap();
            assert_eq!(all, "123456789abcdefgh");
        }
        assert_eq!(KeptInput::default().limit, 8 << 20);
    }

    #[test]
    fn did_not_break_is_said_only_when_every_scenario_was_judged() {
        use sonde_analysis::trial::Standing::*;
        assert_eq!(
            trials_summary(&[Survived, Degraded]),
            "The program did not break, but was degraded under 1 of 2: check what it left."
        );
        assert_eq!(
            trials_summary(&[Survived, Survived]),
            "The program did not break."
        );
        assert_eq!(
            trials_summary(&[Survived, Refused, Refused, Untested]),
            "The program did not break under the 1 judged; not judged: 2 refused by the recording policy, 1 met no request of the program's."
        );
        assert_eq!(
            trials_summary(&[Broke, Survived]),
            "The program broke under 1 of 2."
        );
        assert_eq!(
            trials_summary(&[Broke, Refused]),
            "The program broke under 1 of 1 judged; not judged: 1 refused by the recording policy."
        );
        assert_eq!(
            trials_summary(&[Refused, Untested]),
            "Nothing was judged: 1 refused by the recording policy, 1 met no request of the program's."
        );
        assert_eq!(
            trials_summary(&[Untested]),
            "Nothing was tried: no scenario met a request of the program's."
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_program_ended_by_a_signal_exits_as_a_shell_says_it() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;
        // a wait status: the signal in its low bits, the exit code above
        assert_eq!(exit_code(ExitStatus::from_raw(9)), 137);
        assert_eq!(exit_code(ExitStatus::from_raw(15)), 143);
        assert_eq!(exit_code(ExitStatus::from_raw(3 << 8)), 3);
        assert_eq!(exit_code(ExitStatus::from_raw(0)), 0);
    }
}
