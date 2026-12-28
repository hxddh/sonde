//! The trials of the data in the app ([`sonde_analysis::data_trial`]): the
//! program ended just after a write and run again, and two copies at once.
//! Its runs are in no one's place ([`super::RECORDING`] and
//! [`super::RUNNING`] hold one program; here two run at a time), and go on
//! the runtime's threads: what they find comes back by a channel.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use sonde_analysis::data::Telling;
use sonde_analysis::data_trial::{CRASH_PATIENCE, Ended, Host, Once, Plan};
use sonde_analysis::phrase::Phrase;
use sonde_analysis::trial::{Trial, Trying};
use sonde_core::demo::DemoServer;

use super::*;

/// The programs running now, for a stop to end.
static PROGRAMS: Mutex<Vec<crate::run::Running>> = Mutex::new(Vec::new());
/// How many times this trial was asked to stop.
static STOPS: AtomicUsize = AtomicUsize::new(0);
/// How often a wait looks whether it was.
const LOOK: Duration = Duration::from_millis(50);

/// Ends the programs of the trial under way. Whether one ran.
pub(super) fn stop() -> bool {
    STOPS.fetch_add(1, SeqCst);
    let mut g = PROGRAMS.lock();
    for r in g.iter_mut() {
        r.kill();
    }
    !g.is_empty()
}

/// Whether a run was recorded on the built-in store of this app.
pub(super) fn on_demo(run: &RunFile) -> bool {
    run.header.endpoint == sonde_core::demo::ID
        && sonde()
            .client(&run.header.endpoint)
            .ok()
            .zip(sonde_core::demo::builtin_server().ok())
            .is_some_and(|(c, d)| {
                c.config().endpoint.as_str().trim_end_matches('/') == d.url().trim_end_matches('/')
            })
}

/// A demo trial's own store, as the demo was before the clean run, so that
/// what a person does in the demo meanwhile stays.
pub(super) struct OwnStore {
    server: DemoServer,
    from: sonde_core::demo::Snapshot,
    pub client: s3raw::S3Client,
}

impl OwnStore {
    pub fn restore(&self) {
        self.server.restore(&self.from);
    }
}

/// None for a run of any other store.
pub(super) async fn own_store(clean: &RunFile) -> Result<Option<OwnStore>, String> {
    if !on_demo(clean) {
        return Ok(None);
    }
    let from = sonde_core::demo::builtin_server()?.snapshot().before(
        clean.header.program_start.unwrap_or(clean.header.created),
        clean
            .records
            .iter()
            .filter(|r| sonde_analysis::data::changes(r))
            .filter_map(|r| Some((r.bucket.as_deref()?, r.key.as_deref()?))),
    );
    let server = background(sonde_core::demo::start())
        .await
        .map_err(err_msg)?
        .map_err(err_msg)?;
    let client = (sonde().client(&clean.header.endpoint))
        .map_err(crate::state::err)?
        .with_endpoint(&server.url())
        .map_err(err_msg)?;
    Ok(Some(OwnStore {
        server,
        from,
        client,
    }))
}

/// What is tried: the clean run, and how its program runs.
pub(super) struct Tried {
    pub file: PathBuf,
    /// Its file's name.
    pub of: String,
    pub command: String,
    pub cwd: Option<String>,
    pub policy: String,
    pub words: Vec<String>,
}

enum Said {
    Begins(String),
    Verdict(Box<Trial>),
    Note(Phrase),
}

/// Tries the data of `clean` as planned: the trial with its verdicts, and
/// what else there is to say. None once stopped: nothing of it is kept.
pub(super) async fn run(
    tried: Tried,
    plan: &Plan,
    own: Option<OwnStore>,
    clean: &RunFile,
    mut trying: Trying,
    output: &Callback<JsonValue>,
) -> Result<Option<(Trying, Vec<Phrase>)>, String> {
    if plan.scenarios().is_empty() {
        return Ok(Some((trying, Vec::new())));
    }
    STOPS.store(0, SeqCst);
    let endpoint = clean.header.endpoint.clone();
    let client = match &own {
        Some(o) => o.client.clone(),
        None => sonde().client(&endpoint).map_err(crate::state::err)?,
    };
    let wall_ms = clean
        .header
        .program_ms
        .unwrap_or_else(|| Analysis::of(clean, &Default::default()).profile.wall_ms);
    let (say, mut said) = tokio::sync::mpsc::unbounded_channel();
    let app = App {
        callers: names_callers(crate::run::folder(tried.cwd.as_deref()).as_deref())?,
        file: tried.file.clone(),
        endpoint,
        made: sonde_proxy::Made::of(&clean.records).into(),
        client: client.clone(),
        demo: own,
        tried,
        say,
    };
    // (the clean run is read by the engine on another thread)
    let (plan, clean) = (plan.clone(), clean.clone());
    let task = background(async move {
        let stopped = sonde_analysis::data_trial::run(
            &app,
            &plan,
            client,
            &app.file,
            &clean,
            wall_ms,
            &mut trying,
        )
        .await;
        (trying, stopped)
    });
    let mut notes = Vec::new();
    while let Some(s) = said.recv().await {
        match s {
            Said::Begins(name) => output.post(trial_event(&name, None)),
            Said::Verdict(t) => output.post(trial_event(&t.scenario, Some(&t))),
            Said::Note(n) => notes.push(n),
        }
    }
    let (trying, stopped) = task.await.map_err(err_msg)?;
    match stopped {
        Ok(None) if !TRIAL_STOPPED.load(SeqCst) => Ok(Some((trying, notes))),
        Err(e) if !TRIAL_STOPPED.load(SeqCst) => {
            trying.cancel();
            Err(e)
        }
        _ => {
            trying.cancel();
            Ok(None)
        }
    }
}

/// How the app runs a program for the trials of the data.
struct App {
    tried: Tried,
    file: PathBuf,
    endpoint: String,
    client: s3raw::S3Client,
    callers: bool,
    /// What the runs made: no-delete lets them remove it.
    made: Arc<sonde_proxy::Made>,
    /// The trial's own store and what it holds at each start.
    demo: Option<OwnStore>,
    say: tokio::sync::mpsc::UnboundedSender<Said>,
}

impl App {
    /// The program run to its end, or until it is ended: its exit code, and
    /// whether it ran past its limit.
    async fn program(
        &self,
        once: &Once,
        r: &Recording,
        told: &mut Telling,
    ) -> Result<(Option<i32>, bool), String> {
        let (set, unset) = program_env(r, self.callers, &once.place);
        let (mut out, mut exit, running) = crate::run::spawn(
            &command_under(&self.tried.command, Some(&once.place)),
            self.tried.cwd.as_deref(),
            &set,
            &unset,
            100,
            30,
        )
        .map_err(|e| err_msg(format!("cannot start {}: {e}", self.tried.command)))?;
        let serial = running.serial();
        let kill = || {
            if let Some(r) = PROGRAMS.lock().iter_mut().find(|r| r.serial() == serial) {
                r.kill();
            }
        };
        PROGRAMS.lock().push(running);
        // (stopped as it started: before the stop could see it)
        if self.stopped() {
            kill();
        }
        let (mut decoder, mut asks) = (crate::run::Utf8Stream::default(), CursorAsks::default());
        let mut keeper = sonde_analysis::logs::Keeper::new(r.writer.clone(), 1);
        let until = tokio::time::Instant::now() + once.limit;
        let (mut ended, mut over) = (false, false);
        let mut code = None;
        let mut exited = false;
        // after the program exits on Windows: what is left to read, briefly
        let mut drain: Option<tokio::time::Instant> = None;
        let far = until + Duration::from_secs(86_400);
        loop {
            tokio::select! {
                bytes = out.recv() => {
                    let Some(bytes) = bytes else { break };
                    let text = decoder.push(&bytes);
                    // (no terminal shows it: Windows' question answered here,
                    // as in `run_recorded`)
                    let asked = asks.asked(&text);
                    if asked > 0
                        && let Some(r) = PROGRAMS.lock().iter_mut().find(|r| r.serial() == serial)
                    {
                        for _ in 0..asked {
                            r.write(b"\x1b[1;1R");
                        }
                    }
                    told.hears(text.as_bytes());
                    keeper.reads(0, &text);
                }
                () = reached(once), if !ended => {
                    ended = true;
                    kill();
                }
                () = tokio::time::sleep_until(until), if !ended => {
                    (ended, over) = (true, true);
                    kill();
                }
                c = &mut exit, if !exited => {
                    exited = true;
                    code = c.unwrap_or(None);
                    if cfg!(windows) {
                        PROGRAMS.lock().retain(|r| r.serial() != serial);
                        drain = Some(tokio::time::Instant::now() + Duration::from_secs(2));
                    }
                }
                () = tokio::time::sleep_until(drain.unwrap_or(far)), if drain.is_some() => break,
            }
        }
        keeper.end();
        if !exited {
            code = exit.await.unwrap_or(None);
        }
        PROGRAMS.lock().retain(|r| r.serial() != serial);
        Ok((code, over))
    }

    /// The tour's job, which sonde plays itself: ended where a program is.
    async fn job(&self, once: &Once, r: &Recording) -> Result<(Option<i32>, bool), String> {
        let dir = self.tried.cwd.as_deref().unwrap_or(".");
        let job = std::fs::read_to_string(Path::new(dir).join(sonde_core::tour::FILE))
            .map_err(err_msg)?;
        let (key, secret) = r.proxy.client_keys();
        let app = sonde_core::tour::client(&r.proxy.url(), key, secret).map_err(err_msg)?;
        let play = sonde_core::tour::play(
            &app,
            &job,
            sonde_core::tour::FILE,
            sonde_proxy::callers::CALLER_HEADER,
            |line| r.writer.write_log(&format!("{line}\r\n")),
        );
        Ok(tokio::select! {
            () = play => (Some(0), false),
            () = reached(once) => (Some(137), false),
            () = self.stop() => (Some(137), false),
            () = tokio::time::sleep(once.limit) => (Some(137), true),
        })
    }
}

/// Waits for the write the program is to be ended at: for ever without one.
async fn reached(once: &Once) {
    match &once.crash {
        Some(c) => c.reached(CRASH_PATIENCE).await,
        None => std::future::pending().await,
    }
}

impl Host for App {
    type Error = String;

    fn error(&self, text: String) -> String {
        err_msg(text)
    }

    async fn run(&self, once: Once) -> Result<Ended, String> {
        for place in sonde_analysis::trial::places(&self.tried.words, &once.place) {
            self.made.own_place(&place);
        }
        let under = Under {
            scenario: once.scenario.clone(),
            of: self.tried.of.clone(),
            path: once.path.clone(),
            made: self.made.clone(),
            crash: once.crash.clone(),
            aim: once.aim.clone(),
            client: None,
        };
        let (r, _) = record(
            self.client.clone(),
            self.endpoint.clone(),
            self.tried.policy.clone(),
            Some(self.tried.command.clone()),
            crate::run::folder(self.tried.cwd.as_deref()),
            Some(under),
        )
        .await?;
        let began: Began = (chrono::Utc::now(), std::time::Instant::now());
        let mut told = Telling::default();
        let ran = if demo_job(&self.tried.command, &self.endpoint) {
            self.job(&once, &r).await
        } else {
            self.program(&once, &r, &mut told).await
        };
        let exit = ran.as_ref().ok().and_then(|(code, _)| *code);
        let _ = r.finish_program(began, exit).await;
        let (code, over) = ran?;
        Ok(Ended {
            file: once.path,
            code: code.unwrap_or(1),
            over,
            cut: self.stopped(),
            told: told.ends(),
        })
    }

    fn restore(&self) {
        if let Some(d) = &self.demo {
            d.restore();
        }
    }

    fn stopped(&self) -> bool {
        TRIAL_STOPPED.load(SeqCst)
    }

    async fn stop(&self) {
        while !self.stopped() {
            tokio::time::sleep(LOOK).await;
        }
    }

    async fn stop_again(&self) {
        let now = STOPS.load(SeqCst);
        while STOPS.load(SeqCst) == now {
            tokio::time::sleep(LOOK).await;
        }
    }

    fn begins(&self, scenario: &sonde_proxy::fault::Scenario) {
        let _ = self.say.send(Said::Begins(scenario.name.clone()));
    }

    fn say(&self, note: Phrase) {
        let _ = self.say.send(Said::Note(note));
    }

    fn judged(&self, t: &Trial) {
        // its run by its path, as the app opens it
        let run = t.run.as_ref().map(|name| {
            sonde_analysis::trial::folder_for(&self.file)
                .join(name)
                .to_string_lossy()
                .into_owned()
        });
        let _ = self.say.send(Said::Verdict(Box::new(Trial {
            run,
            history: Vec::new(),
            ..t.clone()
        })));
    }
}
