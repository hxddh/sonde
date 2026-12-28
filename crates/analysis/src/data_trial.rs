//! The trials of the data (`sonde run --trial=crash,two-copies`): what the
//! program leaves in the store when it is killed just after a write and run
//! again, and when two of it run at once, held against what it leaves run
//! once ([`crate::data`]). The one course of them for `sonde run --trial` and
//! the app's Try under faults: each says how it runs its program ([`Host`]).
//!
//! Every run starts from the same place: the demo store put back as it was,
//! or, on a store of the user's, a place no run had before (`{trial}` and
//! SONDE_TRIAL are then `crash-3-xkqd`). A program that names no place of its
//! own is not tried there: the crash of one run would be the start of the
//! next. Only objects whose key has such a name are removed after.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::StreamExt;
use reqlog::Record;
use std::collections::BTreeSet;

use sonde_proxy::crash::Crash;
use sonde_proxy::fault::{
    Aim, COPIES, COPIES_HOLD_MS, CRASH, DENIED, Effect, Scenario, data_scenario,
};

use crate::data::{self, Baseline, Data, Point, Rules, State, Target, Wrong};
use crate::phrase::{Phrase, p};
use crate::run::RunFile;
use crate::trial::{Trial, Trying};
use crate::trial_plan::Place;

/// How long the requests on their way at the write a crash is at are waited
/// for before the program is ended.
pub const CRASH_PATIENCE: Duration = Duration::from_secs(5);

/// One run of the program, as [`Host::run`] is asked for it.
pub struct Once {
    /// The run's file.
    pub path: PathBuf,
    pub scenario: Scenario,
    /// `{trial}` and SONDE_TRIAL in it.
    pub place: String,
    /// The write its program is ended at.
    pub crash: Option<Arc<Crash>>,
    /// The request it is refused for good.
    pub aim: Option<Arc<Aim>>,
    /// The longest its program may run.
    pub limit: Duration,
}

/// A run ended.
pub struct Ended {
    pub file: PathBuf,
    pub code: i32,
    /// It ran past its limit and was ended.
    pub over: bool,
    /// The trial was stopped while it ran: half a run.
    pub cut: bool,
    /// What its output said of a failure ([`data::Telling`]).
    pub told: BTreeSet<u64>,
}

/// What tries a program: how it runs it, is stopped, and says what it finds.
#[allow(async_fn_in_trait)]
pub trait Host {
    type Error;
    fn error(&self, text: String) -> Self::Error;
    /// Runs the program once, recorded: two at a time for two copies.
    async fn run(&self, once: Once) -> Result<Ended, Self::Error>;
    /// Puts the store back as it was before the clean run, where it can be
    /// (the demo's).
    fn restore(&self);
    /// Whether the trial was asked to stop.
    fn stopped(&self) -> bool;
    /// Waits until it is.
    async fn stop(&self);
    /// Waits until it is asked once more, while what the runs left is removed.
    async fn stop_again(&self);
    /// What will run, before it does.
    fn plans(&self, _text: &str) {}
    /// What the person who asked should know, no verdict.
    fn say(&self, note: Phrase);
    /// A trial begins.
    fn begins(&self, _scenario: &Scenario) {}
    /// A verdict, as it comes.
    fn judged(&self, trial: &Trial);
}

pub const NAMES: &[&str] = &[DENIED, CRASH, COPIES];

/// About how long the tries of a crash may take together, unless their
/// count is asked for.
const TRIES_MS: f64 = 60_000.0;

/// The trials of the data asked for by name.
#[derive(Debug, Default, Clone)]
pub struct Asked {
    crash: bool,
    /// `crash:20`: how many writes to try.
    tries: Option<usize>,
    copies: bool,
    denied: bool,
    /// `denied:20`: how many kinds of request to refuse.
    refusals: Option<usize>,
}

/// The count after a trial's name (`crash:20`).
fn count_of(name: &str, n: &str, of: &str) -> Result<usize, String> {
    (n.parse().ok())
        .filter(|n| (1..=data::TRIES_MAX).contains(n))
        .ok_or_else(|| format!("{name}: {of} are a count from 1 to {}", data::TRIES_MAX))
}

impl Asked {
    /// Takes `name` when it is one of these (and no scenario of the
    /// project's own).
    pub fn named(&mut self, name: &str, project: &[Scenario]) -> Result<bool, String> {
        if project.iter().any(|s| s.name == name) {
            return Ok(false);
        }
        let (word, n) = match name.split_once(':') {
            Some((w, n)) => (w, Some(n)),
            None => (name, None),
        };
        match (word, n) {
            (COPIES, None) => self.copies = true,
            (CRASH, None) => self.crash = true,
            (CRASH, Some(n)) => {
                self.crash = true;
                self.tries = Some(count_of(name, n, "the writes to try a crash after")?);
            }
            (DENIED, None) => self.denied = true,
            (DENIED, Some(n)) => {
                self.denied = true;
                self.refusals = Some(count_of(name, n, "the kinds of request to refuse")?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn any(&self) -> bool {
        self.crash || self.copies || self.denied
    }
}

/// What of the data is tried.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Only this was asked for: no fault is tried.
    pub alone: bool,
    /// Why some of it is not tried.
    pub notes: Vec<Phrase>,
    /// The writes a crash is tried after.
    crash: Option<Vec<Point>>,
    writes: usize,
    copies: bool,
    /// The requests refused for good, one a try, and how many kinds the run
    /// has.
    denied: Option<Vec<Target>>,
    kinds: usize,
    rules: Rules,
    /// On a store of the user's: each run's objects go once compared.
    own: bool,
}

/// A trial of the data was asked for by name, and the runs have no place each.
#[derive(Debug)]
pub struct NoPlace;

impl NoPlace {
    pub const WHAT: &str = "a crash or two copies are tried only where each run has a place of its own: what one left would be the start of the next";
    pub const HOW: &str = "put {trial} in the command (-- python etl.py s3://scratch/etl-{trial}/), or SONDE_TRIAL in every key the program writes";
}

impl Plan {
    /// The trials it holds, as the scenarios are named.
    pub fn scenarios(&self) -> Vec<Scenario> {
        let on = [
            (self.denied.is_some(), DENIED),
            (self.crash.is_some(), CRASH),
            (self.copies, COPIES),
        ];
        on.into_iter()
            .filter(|(on, _)| *on)
            .filter_map(|(_, name)| data_scenario(name))
            .collect()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn plan(
    asked: &Asked,
    no_fault_asked: bool,
    rules: &Rules,
    command: &[String],
    clean: &[Record],
    wall_ms: f64,
    place: Place,
    demo: bool,
) -> Result<Plan, NoPlace> {
    let alone = asked.any() && no_fault_asked;
    let mut out = Plan {
        alone,
        rules: rules.clone(),
        own: !demo,
        ..Plan::default()
    };
    // (named, or by default when nothing is)
    let default = no_fault_asked && !asked.any();
    let denied = asked.denied || (default && rules.denied != Some(false));
    let (mut crash, copies) = (
        asked.crash || (default && rules.crash != Some(false)),
        asked.copies || (default && rules.two_copies != Some(false)),
    );
    if !crash && !copies && !denied {
        return Ok(out);
    }
    let most = asked
        .tries
        .unwrap_or_else(|| ((TRIES_MS / (2.0 * wall_ms.max(1.0))) as usize).clamp(2, data::TRIES));
    let (points, writes) = data::points(clean, most);
    if writes == 0 {
        if asked.any() {
            out.notes.push(p("trial.note.changedNothing", &[]));
        }
        return Ok(out);
    }
    if place == Place::Shared && !demo {
        if asked.any() {
            return Err(NoPlace);
        }
        out.notes.push(p("trial.note.noPlace", &[]));
        return Ok(out);
    }
    // (a container outlives its `docker run` killed: no crash of it)
    if crash && sonde_proxy::container::with_settings(command, &[], &[]).is_some() {
        out.notes.push(p(
            "trial.note.container",
            &[("program", command[0].clone())],
        ));
        crash = false;
    }
    out.crash = crash.then_some(points);
    out.writes = writes;
    out.copies = copies;
    if denied {
        let most = asked
            .refusals
            .unwrap_or_else(|| ((TRIES_MS / wall_ms.max(1.0)) as usize).clamp(2, data::TRIES));
        let (targets, kinds) = data::targets(clean, most);
        (out.denied, out.kinds) = ((!targets.is_empty()).then_some(targets), kinds);
    }
    Ok(out)
}

/// One try of a crash, before it is judged.
struct Try {
    point: Point,
    after: Option<crate::trial::Where>,
    left: State,
    exit: i32,
    endless: bool,
    file: PathBuf,
    requests: usize,
    /// The run after it did all of it again, on its own ([`data::on_its_own`]).
    alone: bool,
}

/// One request refused for good, before it is judged.
struct Refusal {
    kind: String,
    at: Option<crate::trial::Where>,
    left: State,
    claimed: Option<String>,
    exit: i32,
    endless: bool,
    /// Its output spoke of a failure as no clean run's does.
    told: bool,
    file: PathBuf,
    requests: usize,
}

/// Two copies run at once, before they are judged.
struct Both {
    left: State,
    exit: i32,
    endless: bool,
    file: PathBuf,
    requests: usize,
}

/// The write of the first copy at which the second begins, to send its
/// first request about half-way through it: sooner by the time the program
/// takes to its first request.
fn half_way(writes: usize, clean: &RunFile) -> usize {
    let first = clean.records.iter().map(|r| r.time).min();
    let begins = (first.zip(clean.header.program_start))
        .map_or(0, |(a, b)| (a - b).num_milliseconds().max(0) as u64);
    let sooner = begins.div_ceil(COPIES_HOLD_MS) as usize;
    // (as many writes are held)
    (writes.min(50) / 2).saturating_sub(sooner).max(1)
}

struct Runs<'a, H: Host> {
    host: &'a H,
    of: PathBuf,
    client: s3raw::S3Client,
    /// Four letters no trial before had, in every place's name.
    stamp: String,
    limit: Duration,
    /// What each run wrote, by its place, whether it was judged or not: what
    /// is removed at the end.
    wrote: std::sync::Mutex<Vec<(String, Vec<Record>)>>,
    /// Objects the store would not give to be compared.
    unread: AtomicUsize,
}

/// Four letters by chance.
fn stamp() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut n = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    // (consonants: no word, and none a date or an id is made of)
    const OF: &[u8] = b"ghjklmnpqrstvwxz";
    (0..4)
        .map(|_| {
            let c = OF[(n % OF.len() as u64) as usize];
            n /= OF.len() as u64;
            c as char
        })
        .collect()
}

impl<H: Host> Runs<'_, H> {
    fn name(&self, of: &str) -> String {
        format!("{of}-{}", self.stamp)
    }

    /// Runs the program in the place `place`, its run kept as `<run>.<file>`.
    async fn one(
        &self,
        scenario: &Scenario,
        file: &str,
        place: &str,
        crash: Option<Arc<Crash>>,
        aim: Option<Arc<Aim>>,
    ) -> Result<(Ended, Vec<Record>), H::Error> {
        let stem = crate::trial::run_stem(
            &self.of,
            &Scenario {
                name: file.into(),
                ..scenario.clone()
            },
        );
        let once = Once {
            path: crate::run::fresh_path(&crate::trial::folder_for(&self.of), &stem),
            scenario: scenario.clone(),
            place: place.into(),
            crash,
            aim,
            limit: self.limit,
        };
        let ran = self.host.run(once).await?;
        let run = RunFile::open(&ran.file);
        if let Ok(run) = &run {
            let writes = run
                .records
                .iter()
                .filter(|r| !matches!(r.method.as_str(), "GET" | "HEAD"));
            self.wrote
                .lock()
                .unwrap()
                .push((place.into(), writes.cloned().collect()));
        }
        if ran.cut {
            // half a run says nothing of the program
            let _ = std::fs::remove_file(&ran.file);
            return Ok((ran, Vec::new()));
        }
        Ok((ran, run.map_err(|e| self.host.error(e))?.records))
    }

    /// What `records` left in `place`: the store asked where they do not say
    /// ([`State`]), and the texts of the objects `texts` names read (none
    /// named: of every small one). None once sonde is asked to stop.
    async fn left(
        &self,
        place: &str,
        records: &[Record],
        base: Option<&Baseline>,
    ) -> Option<State> {
        if self.host.stopped() {
            return None;
        }
        let read = std::pin::pin!(self.read(place, records, base));
        let stop = std::pin::pin!(self.host.stop());
        match futures::future::select(read, stop).await {
            futures::future::Either::Left((s, _)) => Some(s),
            futures::future::Either::Right(_) => None,
        }
    }

    async fn read(&self, place: &str, records: &[Record], base: Option<&Baseline>) -> State {
        let mut state = data::state(place, records);
        let asked: Vec<usize> = (0..state.objects.len())
            .filter(|i| state.objects[*i].etag.is_none())
            .collect();
        let heads: Vec<(usize, Option<s3raw::S3Response>)> =
            futures::stream::iter(asked.into_iter().map(|i| {
                let o = &state.objects[i];
                let r = s3raw::S3Request::new("HeadObject", http::Method::HEAD)
                    .bucket(&o.bucket)
                    .key(&o.key);
                async move { (i, self.client.send_raw(r).await.ok()) }
            }))
            .buffer_unordered(16)
            .collect()
            .await;
        let mut gone = Vec::new();
        for (i, r) in heads {
            match r {
                Some(r) if r.is_success() => {
                    let o = &mut state.objects[i];
                    o.etag = r.header("etag").map(str::to_string);
                    o.size = r.header("content-length").and_then(|n| n.parse().ok());
                }
                // a delete that overlapped its write came last
                Some(r) if r.status == 404 => gone.push(i),
                _ => {
                    self.unread.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        gone.sort_unstable();
        for i in gone.into_iter().rev() {
            state.objects.remove(i);
        }
        let mut texts = match base {
            Some(b) => b.to_read(&state),
            None => (0..state.objects.len()).collect(),
        };
        texts.retain(|i| match state.objects[*i].size {
            Some(n) if n > data::TEXT_MAX => {
                // (a small text in the clean runs: this is another)
                state.objects[*i].text = base.map(|_| data::NO_TEXT);
                state.objects[*i].unordered = state.objects[*i].text;
                false
            }
            n => n.is_some(),
        });
        if base.is_some() {
            let over = texts.len().saturating_sub(data::TEXTS);
            self.unread.fetch_add(over, Ordering::Relaxed);
        }
        texts.truncate(data::TEXTS);
        let bodies: Vec<(usize, Option<s3raw::S3Response>)> =
            futures::stream::iter(texts.into_iter().map(|i| {
                let o = &state.objects[i];
                let r = s3raw::S3Request::new("GetObject", http::Method::GET)
                    .bucket(&o.bucket)
                    .key(&o.key);
                async move { (i, self.client.send_raw(r).await.ok()) }
            }))
            .buffer_unordered(16)
            .collect()
            .await;
        for (i, r) in bodies {
            match r.filter(|r| r.is_success()) {
                Some(r) => {
                    let other = base.map(|_| data::NO_TEXT);
                    let o = &mut state.objects[i];
                    o.text = data::text_of(&r.body, &[place]).or(other);
                    o.unordered = data::unordered_of(&r.body, &[place]).or(other);
                }
                None => {
                    self.unread.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        state
    }

    /// Removes what the runs left in their places, but for those of `kept`,
    /// and says what it could not. A signal more ends it.
    async fn clear(&self, kept: &[String]) {
        let mut places: std::collections::BTreeMap<String, Vec<Record>> = Default::default();
        for (place, records) in std::mem::take(&mut *self.wrote.lock().unwrap()) {
            if !kept.contains(&place) {
                places.entry(place).or_default().extend(records);
            }
        }
        let mut stuck = Vec::new();
        let all = async {
            for (place, records) in &places {
                if self.clear_place(place, records).await > 0 {
                    stuck.push(place.as_str());
                }
            }
        };
        let ended = {
            let again = std::pin::pin!(self.host.stop_again());
            let all = std::pin::pin!(all);
            matches!(
                futures::future::select(all, again).await,
                futures::future::Either::Left(_)
            )
        };
        if !ended {
            let names: Vec<&str> = places.keys().map(String::as_str).collect();
            self.host
                .say(p("trial.note.stopped", &[("places", names.join(", "))]));
        } else if !stuck.is_empty() {
            self.host
                .say(p("trial.note.stuck", &[("places", stuck.join(", "))]));
        }
    }

    /// Removes the objects `records` left and the uploads they did not
    /// finish, of keys (or buckets) that hold the name `place`, which no
    /// other run's do. How many the store would not.
    async fn clear_place(&self, place: &str, records: &[Record]) -> usize {
        let ours = |b: &str, k: &str| k.contains(place) || b.contains(place);
        let mut going: Vec<s3raw::S3Request> = data::state(place, records)
            .objects
            .iter()
            .filter(|o| ours(&o.bucket, &o.key))
            .map(|o| {
                s3raw::S3Request::new("DeleteObject", http::Method::DELETE)
                    .bucket(&o.bucket)
                    .key(&o.key)
            })
            .collect();
        // each key's uploads begun, less those ended: an upload's id is in no
        // request until its first part, so the store is asked for them
        let mut open: std::collections::BTreeMap<(&str, &str), i64> = Default::default();
        for r in records.iter().filter(|r| crate::left::made(r)) {
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            let n = match r.kind.as_str() {
                "CreateMultipartUpload" => 1,
                "CompleteMultipartUpload" | "AbortMultipartUpload" => -1,
                _ => continue,
            };
            if ours(b, k) {
                *open.entry((b, k)).or_default() += n;
            }
        }
        let mut refused = 0;
        for ((b, k), _) in open.into_iter().filter(|(_, n)| *n > 0) {
            match self
                .client
                .list_multipart_uploads(b, Some(k), None, None)
                .await
            {
                Ok(l) => going.extend(l.upload.iter().filter(|u| u.key == k).map(|u| {
                    s3raw::S3Request::new("AbortMultipartUpload", http::Method::DELETE)
                        .bucket(b)
                        .key(k)
                        .query("uploadId", u.upload_id.clone())
                })),
                Err(_) => refused += 1,
            }
        }
        let gone = futures::stream::iter(going.into_iter().map(|r| self.client.send_raw(r)))
            .buffer_unordered(16)
            .map(|r| r.is_ok_and(|r| r.is_success() || r.status == 404))
            .collect::<Vec<bool>>()
            .await;
        refused + gone.iter().filter(|ok| !**ok).count()
    }
}

/// Tries the data as planned, each trial's verdict kept and said. `file` is
/// the clean run's, `wall_ms` how long its program took, `client` the store
/// it was recorded on. Under what it was stopped, if it was.
pub async fn run<H: Host>(
    host: &H,
    plan: &Plan,
    client: s3raw::S3Client,
    file: &Path,
    clean: &RunFile,
    wall_ms: f64,
    trying: &mut Trying,
) -> Result<Option<&'static str>, H::Error> {
    if plan.crash.is_none() && !plan.copies && plan.denied.is_none() {
        return Ok(None);
    }
    let runs = Runs {
        host,
        of: file.to_path_buf(),
        client,
        stamp: stamp(),
        limit: Duration::from_secs_f64((wall_ms / 1000.0 * 10.0).max(60.0)),
        wrote: Default::default(),
        unread: AtomicUsize::new(0),
    };
    let done = tried(&runs, plan, clean, wall_ms, trying).await;
    if plan.own {
        let kept: &[String] = match &done {
            Ok(Tried::Judged(kept)) => kept,
            _ => &[],
        };
        runs.clear(kept).await;
        if !kept.is_empty() {
            host.say(p("trial.note.kept", &[("places", kept.join(", "))]));
        }
    }
    let unread = runs.unread.load(Ordering::Relaxed);
    if unread > 0 && matches!(done, Ok(Tried::Judged(_))) {
        host.say(p("trial.note.unread", &[("n", unread.to_string())]));
    }
    Ok(match done? {
        Tried::Stopped(under) => Some(under),
        Tried::Judged(_) => None,
    })
}

enum Tried {
    /// Asked to stop, under what.
    Stopped(&'static str),
    /// The places whose data was wrong.
    Judged(Vec<String>),
}

/// [`run`], what the runs left still there.
async fn tried<H: Host>(
    runs: &Runs<'_, H>,
    plan: &Plan,
    clean_run: &RunFile,
    wall_ms: f64,
    trying: &mut Trying,
) -> Result<Tried, H::Error> {
    let stopped = |under| Ok(Tried::Stopped(under));
    let points = plan.crash.as_deref().unwrap_or(&[]);
    let targets = plan.denied.as_deref().unwrap_or(&[]);
    runs.host.plans(&format!(
        "Its data, each time from the same start: {}. {} more runs.",
        [
            (!targets.is_empty()).then(|| match targets.len() {
                1 => "a request refused for good".to_string(),
                n if n == plan.kinds =>
                    format!("one request of each of its {n} kinds refused for good"),
                n => format!(
                    "one request of {n} of its {} kinds refused for good",
                    plan.kinds
                ),
            }),
            (!points.is_empty()).then(|| format!(
                "killed after {} write{}, one a time, and run again",
                match points.len() {
                    n if n == plan.writes => format!("each of its {n}"),
                    n => format!("{n} of its {}", plan.writes),
                },
                if plan.writes == 1 { "" } else { "s" }
            )),
            plan.copies.then(|| "two copies at once, twice".to_string()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("; "),
        // two with nothing done to them say what is the same from run to run
        2 + targets.len() + 2 * points.len() + 4 * usize::from(plan.copies)
    ));
    let crash = data_scenario(CRASH).expect("built in");
    let copies = data_scenario(COPIES).expect("built in");
    let denied = data_scenario(DENIED).expect("built in");
    let first = match (plan.denied.is_some(), plan.crash.is_some()) {
        (true, _) => &denied,
        (_, true) => &crash,
        _ => &copies,
    };
    runs.host.begins(first);
    let under_first = match (plan.denied.is_some(), plan.crash.is_some()) {
        (true, _) => DENIED,
        (_, true) => CRASH,
        _ => COPIES,
    };
    let quiet = Scenario {
        rules: Vec::new(),
        ..crash.clone()
    };
    // every place's name, so that each reads alike in all
    let names: Vec<String> = ["clean-1", "clean-2", "clean-3", COPIES]
        .iter()
        .map(|n| runs.name(n))
        .chain([runs.name(&format!("{COPIES}-late"))])
        .chain((1..=points.len()).map(|i| runs.name(&format!("{CRASH}-{i}"))))
        .chain((1..=targets.len()).map(|i| runs.name(&format!("{DENIED}-{i}"))))
        .chain([crate::trial_plan::CLEAN.to_string()])
        .collect();
    let mut controls: Vec<State> = Vec::new();
    // what its output says of failures when nothing is refused
    let mut usual: BTreeSet<u64> = BTreeSet::new();
    let mut untold: Option<Phrase> = None;
    for i in 1..=2 {
        match control(runs, &quiet, i, plan.own).await? {
            Control::Stopped => return stopped(under_first),
            Control::Not(why) => {
                untold = Some(why);
                break;
            }
            Control::Ran(state, told) => {
                controls.push(state);
                usual.extend(told);
            }
        }
    }
    let mut base = Baseline::of(&controls, names.clone(), plan.rules.clone())
        .reading(&controls, &clean_run.records);
    if untold.is_none() && base.unknown {
        untold = Some(p("trial.note.batch", &[]));
    }
    if let Some(why) = untold {
        runs.host.say(why);
        return Ok(Tried::Judged(Vec::new()));
    }
    let mut refusals: Vec<Refusal> = Vec::new();
    for (i, target) in targets.iter().enumerate() {
        let file = format!("{DENIED}-{}", i + 1);
        let place = runs.name(&file);
        runs.host.restore();
        let aim = Arc::new(Aim::new(data::is_target(target.clone(), place.clone())));
        let (ran, records) = runs
            .one(&denied, &file, &place, None, Some(aim.clone()))
            .await?;
        if ran.cut {
            return stopped(DENIED);
        }
        // it did not send that request this time: nothing was tried
        if !aim.met() {
            let _ = std::fs::remove_file(&ran.file);
            continue;
        }
        let at = data::refused(&records).map(crate::trial::where_of);
        let claimed = data::claimed(&records);
        let Some(state) = runs.left(&place, &records, Some(&base)).await else {
            return stopped(DENIED);
        };
        refusals.push(Refusal {
            kind: target.kind.clone(),
            at,
            left: state,
            claimed,
            exit: ran.code,
            endless: ran.over,
            told: ran.told.difference(&usual).next().is_some() && !data::marked(&records),
            file: ran.file,
            requests: records.len(),
        });
    }
    if plan.denied.is_some() && plan.crash.is_some() {
        runs.host.begins(&crash);
    }
    let mut tries: Vec<Try> = Vec::new();
    for (i, point) in points.iter().enumerate() {
        let n = i + 1;
        let place = runs.name(&format!("{CRASH}-{n}"));
        runs.host.restore();
        let at = Arc::new(Crash::new(data::at_point(point.clone(), place.clone())));
        let (ran, mut records) = runs
            .one(
                &crash,
                &format!("{CRASH}-{n}"),
                &place,
                Some(at.clone()),
                None,
            )
            .await?;
        if ran.cut {
            return stopped(CRASH);
        }
        // it did not make that write this time: nothing was tried
        if !at.fired() {
            let _ = std::fs::remove_file(&ran.file);
            continue;
        }
        let after = data::found(point, &place, &records);
        let (ran, again) = runs
            .one(&quiet, &format!("{CRASH}-{n}-again"), &place, None, None)
            .await?;
        if ran.cut {
            return stopped(CRASH);
        }
        let requests = again.len();
        let named = [place.as_str(), crate::trial_plan::CLEAN];
        let alone = data::on_its_own(&clean_run.records, &records, &again, &named);
        records.extend(again);
        let Some(state) = runs.left(&place, &records, Some(&base)).await else {
            return stopped(CRASH);
        };
        tries.push(Try {
            point: point.clone(),
            after,
            left: state,
            exit: ran.code,
            endless: ran.over,
            file: ran.file,
            requests,
            alone,
        });
    }
    let mut both: Vec<Both> = Vec::new();
    if plan.copies && (plan.crash.is_some() || plan.denied.is_some()) {
        runs.host.begins(&copies);
    }
    // begun together, then one begun half-way through the other (a schedule
    // that overlaps itself): what one interleaving leaves right by luck,
    // the other does not
    for (i, name) in [COPIES.to_string(), format!("{COPIES}-late")]
        .into_iter()
        .enumerate()
        .filter(|_| plan.copies)
    {
        let place = runs.name(&name);
        runs.host.restore();
        let other = format!("{name}-other");
        // (held for another time: two in step read and write the same at
        // each turn)
        let mut unlike = copies.clone();
        for r in &mut unlike.rules {
            r.effect = Effect::Delay {
                ms: COPIES_HOLD_MS * 2 / 3,
            };
        }
        let (tell, begin) = futures::channel::oneshot::channel::<()>();
        // (told by the write, or by the first copy ended before it)
        let tell = Arc::new(std::sync::Mutex::new(Some(tell)));
        let begins = {
            let tell = tell.clone();
            move || {
                if let Some(t) = tell.lock().unwrap().take() {
                    let _ = t.send(());
                }
            }
        };
        let at = half_way(plan.writes, clean_run);
        let made = std::sync::atomic::AtomicUsize::new(0);
        let at_write = begins.clone();
        // (what watches for a crash, watching for that write: none is made)
        let watch = (i == 1).then(|| {
            Arc::new(Crash::new(move |r| {
                if data::changes(r)
                    && made.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == at
                {
                    at_write();
                }
                false
            }))
        });
        let (one, two) = futures::join!(
            async {
                let ran = runs.one(&copies, &name, &place, watch, None).await;
                // (it ended sooner: the other begins after it)
                begins();
                ran
            },
            async {
                if i == 1 {
                    let _ = begin.await;
                }
                runs.one(&unlike, &other, &place, None, None).await
            },
        );
        let ((one, mut records), (two, other)) = (one?, two?);
        if one.cut || two.cut {
            return stopped(COPIES);
        }
        let requests = records.len();
        records.extend(other);
        let Some(state) = runs.left(&place, &records, Some(&base)).await else {
            return stopped(COPIES);
        };
        both.push(Both {
            left: state,
            // one that gives way to the other did right
            exit: if two.code == 0 { 0 } else { one.code },
            // (one that waits for ever is not one that gives way)
            endless: one.over || two.over,
            file: one.file,
            requests,
        });
    }
    // contents that differ are held against a third run with nothing done
    // to it: what two had the same by chance is not the program's to keep
    let differs = |base: &Baseline, s: &State| base.against(s).is_some_and(|w| w.different > 0);
    if tries.iter().any(|t| differs(&base, &t.left))
        || both.iter().any(|b| differs(&base, &b.left))
        || (refusals.iter()).any(|t| t.exit == 0 && differs(&base, &t.left))
    {
        // (its writes held as two copies' are: a time it took, written down,
        // is not the same then)
        let held = if plan.copies { &copies } else { &quiet };
        match control(runs, held, 3, plan.own).await? {
            Control::Stopped => return stopped(under_first),
            Control::Not(_) => {}
            Control::Ran(state, _) => {
                controls.push(state);
                base = Baseline::of(&controls, names, plan.rules.clone())
                    .reading(&controls, &clean_run.records);
            }
        }
    }
    let figures = |tried: usize, writes: usize, wrong: Vec<Wrong>, alone: bool| Data {
        tried,
        writes,
        objects: base.objects(),
        varying: base.varying(),
        // (each run after a crash did a clean run's work, on nothing the one
        // before it left: contents that cannot be compared are a clean run's)
        untold: if alone { 0 } else { base.untold() },
        stopped: None,
        told: 0,
        wrong,
    };
    let requests = clean_run.records.len();
    let mut keep = |mut t: Trial, file: Option<&PathBuf>| {
        (t.wall_ms, t.clean_wall_ms) = (wall_ms, wall_ms);
        let t = trying.keep(t, file.map(PathBuf::as_path));
        runs.host.judged(t);
    };
    let mut wrong_places: Vec<String> = Vec::new();
    if plan.denied.is_some() {
        // one that ends with an error said what went wrong: what it left
        // undone is no one's surprise. One that ends well is held to its
        // clean run's data
        let mut wrong: Vec<(Wrong, &Refusal)> = Vec::new();
        let mut told = 0;
        for t in refusals.iter().filter(|t| t.exit == 0 || t.endless) {
            let Some(mut w) = base.against(&t.left).or(t.endless.then(Wrong::default)) else {
                continue;
            };
            w.endless = t.endless;
            w.after = t.at.clone();
            w.refused = Some(t.kind.clone());
            w.claimed = t.claimed.clone().filter(|_| w.extra > 0);
            // (one that said so, and neither hangs nor claims it is done:
            // whoever reads its output knows)
            w.told = t.told && !t.endless && w.claimed.is_none();
            told += usize::from(w.told);
            wrong.push((w, t));
            wrong_places.push(t.left.name.clone());
        }
        let stopped = (refusals.iter())
            .filter(|t| t.exit != 0 && !t.endless)
            .count();
        let shown = wrong
            .iter()
            .min_by_key(|(w, _)| (w.told, data::rank(w)))
            .map(|(_, t)| *t)
            .or(refusals.first());
        let data = Data {
            stopped: Some(stopped),
            told,
            ..figures(
                refusals.len(),
                plan.kinds,
                wrong.iter().map(|(w, _)| w.clone()).collect(),
                stopped == refusals.len(),
            )
        };
        let t = data::verdict(&denied, data, (shown.map_or(0, |t| t.requests), requests));
        keep(t, shown.map(|t| &t.file));
    }
    if plan.crash.is_some() {
        let mut wrong: Vec<(Wrong, &Try)> = Vec::new();
        for t in &tries {
            let ended = t.exit != 0 || t.endless;
            let Some(mut w) = base.against(&t.left).or(ended.then(Wrong::default)) else {
                continue;
            };
            w.exit = (t.exit != 0 && !t.endless).then_some(t.exit);
            w.endless = t.endless;
            w.after = t.after.clone();
            w.write = Some(t.point.at);
            wrong.push((w, t));
            wrong_places.push(t.left.name.clone());
        }
        // the run shown is the one the verdict turns on, else the first
        let shown = wrong
            .iter()
            .min_by_key(|(w, _)| data::rank(w))
            .map(|(_, t)| *t)
            .or(tries.first());
        let t = data::verdict(
            &crash,
            figures(
                tries.len(),
                plan.writes,
                wrong.iter().map(|(w, _)| w.clone()).collect(),
                tries.iter().all(|t| t.alone),
            ),
            (shown.map_or(0, |t| t.requests), requests),
        );
        keep(t, shown.map(|t| &t.file));
    }
    if plan.copies {
        let mut wrong: Vec<(Wrong, &Both)> = Vec::new();
        for b in &both {
            let ended = b.exit != 0 || b.endless;
            let Some(mut w) = base.against(&b.left).or(ended.then(Wrong::default)) else {
                continue;
            };
            w.exit = (b.exit != 0 && !b.endless).then_some(b.exit);
            w.endless = b.endless;
            wrong.push((w, b));
            wrong_places.push(b.left.name.clone());
        }
        let shown = wrong
            .iter()
            .min_by_key(|(w, _)| data::rank(w))
            .map(|(_, b)| *b)
            .or(both.first());
        let t = data::verdict(
            &copies,
            figures(
                both.len(),
                plan.writes,
                wrong.iter().map(|(w, _)| w.clone()).collect(),
                false,
            ),
            (shown.map_or(0, |b| b.requests), requests),
        );
        keep(t, shown.map(|b| &b.file));
    }
    Ok(Tried::Judged(wrong_places))
}

enum Control {
    Ran(State, BTreeSet<u64>),
    Stopped,
    Not(Phrase),
}

/// A run with nothing done to it, from the same start.
async fn control<H: Host>(
    runs: &Runs<'_, H>,
    quiet: &Scenario,
    i: usize,
    own: bool,
) -> Result<Control, H::Error> {
    let place = runs.name(&format!("clean-{i}"));
    runs.host.restore();
    let (ran, records) = runs
        .one(quiet, &format!("clean-{i}"), &place, None, None)
        .await?;
    if ran.cut {
        return Ok(Control::Stopped);
    }
    // (no trial of its own: only what it left is read)
    let _ = std::fs::remove_file(&ran.file);
    if ran.code != 0 {
        return Ok(Control::Not(p(
            "trial.note.exited",
            &[("code", ran.code.to_string())],
        )));
    }
    let Some(state) = runs.left(&place, &records, None).await else {
        return Ok(Control::Stopped);
    };
    if own
        && let Some(o) = state
            .objects
            .iter()
            .find(|o| !o.key.contains(&place) && !o.bucket.contains(&place))
    {
        return Ok(Control::Not(p(
            "trial.note.stray",
            &[("key", format!("{}/{}", o.bucket, o.key))],
        )));
    }
    Ok(Control::Ran(state, ran.told))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trials_of_the_data_are_asked_for_by_name() {
        let mut a = Asked::default();
        assert!(a.named("two-copies", &[]).unwrap());
        assert!(a.named("crash:20", &[]).unwrap());
        assert_eq!((a.copies, a.crash, a.tries), (true, true, Some(20)));
        assert!(a.named("denied:3", &[]).unwrap());
        assert_eq!((a.denied, a.refusals), (true, Some(3)));
        assert!(!a.named("slowdown", &[]).unwrap());
        assert!(a.named("crash:0", &[]).is_err() && a.named("crash:x", &[]).is_err());
    }

    #[test]
    fn a_stamp_reads_as_no_id_and_no_date() {
        for _ in 0..50 {
            let s = stamp();
            assert_eq!(s.len(), 4);
            let key = format!("b/crash-3-{s}/x.json");
            assert_eq!(
                crate::left::trial_names(&key, &[&format!("crash-3-{s}")]),
                "b/{trial}/x.json"
            );
        }
    }
}
