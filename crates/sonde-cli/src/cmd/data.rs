//! The trials of the data (`sonde run --trial=crash,two-copies`): what the
//! program leaves in the store when it is killed just after a write and run
//! again, and when two of it run at once, held against what it leaves run
//! once ([`sonde_analysis::data`]).
//!
//! Every run starts from the same place: the demo store put back as it was,
//! or, on a store of the user's, a place no run had before (`{trial}` and
//! SONDE_TRIAL are then `crash-3-xkqd`). A program that names no place of its
//! own is not tried there: the crash of one run would be the start of the
//! next. Only objects whose key has such a name are removed after.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::StreamExt;
use reqlog::Record;
use sonde_analysis::data::{self, Baseline, Data, Point, Rules, State, Wrong};
use sonde_analysis::run::RunFile;
use sonde_analysis::trial::Trying;
use sonde_analysis::trial_plan::Place;
use sonde_core::Sonde;
use sonde_core::demo::Snapshot;
use sonde_proxy::crash::Crash;
use sonde_proxy::fault::{COPIES, COPIES_HOLD_MS, CRASH, Effect, Scenario, data_scenario};

use super::record::Under;
use super::run::{Ran, RunArgs, RunCtx, run_once};

pub(super) const NAMES: &[&str] = &[CRASH, COPIES];

/// About how long the tries of a crash may take together, unless their
/// count is asked for.
const TRIES_MS: f64 = 60_000.0;

/// The trials of the data asked for by name.
#[derive(Debug, Default, Clone)]
pub(super) struct Asked {
    crash: bool,
    /// `crash:20`: how many writes to try.
    tries: Option<usize>,
    copies: bool,
}

impl Asked {
    /// Takes `name` when it is one of these (and no scenario of the
    /// project's own).
    pub(super) fn named(&mut self, name: &str, project: &[Scenario]) -> anyhow::Result<bool> {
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
                self.tries = Some(
                    n.parse()
                        .ok()
                        .filter(|n| (1..=data::TRIES_MAX).contains(n))
                        .ok_or_else(|| {
                            super::usage(format!(
                                "--trial={name}: the writes to try a crash after are a count from 1 to {}",
                                data::TRIES_MAX
                            ))
                        })?,
                );
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn any(&self) -> bool {
        self.crash || self.copies
    }
}

/// What of the data is tried.
#[derive(Debug, Default)]
pub(super) struct Plan {
    /// Only this was asked for: no fault is tried.
    pub(super) alone: bool,
    /// The writes a crash is tried after.
    crash: Option<Vec<Point>>,
    writes: usize,
    copies: bool,
    rules: Rules,
    /// On a store of the user's: each run's objects go once compared.
    own: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn plan(
    asked: &Asked,
    no_fault_asked: bool,
    rules: &Rules,
    command: &[String],
    clean: &[Record],
    wall_ms: f64,
    place: Place,
    demo: bool,
) -> anyhow::Result<Plan> {
    let alone = asked.any() && no_fault_asked;
    let mut out = Plan {
        alone,
        rules: rules.clone(),
        own: !demo,
        ..Plan::default()
    };
    // (named, or by default when nothing is)
    let default = no_fault_asked && !asked.any();
    let (mut crash, copies) = (
        asked.crash || (default && rules.crash != Some(false)),
        asked.copies || (default && rules.two_copies != Some(false)),
    );
    if !crash && !copies {
        return Ok(out);
    }
    let most = asked
        .tries
        .unwrap_or_else(|| ((TRIES_MS / (2.0 * wall_ms.max(1.0))) as usize).clamp(2, data::TRIES));
    let (points, writes) = data::points(clean, most);
    if writes == 0 {
        if asked.any() {
            eprintln!("\nThe data is not tried: the program changed no object.");
        }
        return Ok(out);
    }
    if place == Place::Shared && !demo {
        const HOW: &str = "put {trial} in the command (-- python etl.py s3://scratch/etl-{trial}/), or SONDE_TRIAL in every key the program writes";
        if asked.any() {
            return Err(super::usage_hint(
                "a crash or two copies are tried only where each run has a place of its own: what one left would be the start of the next",
                HOW,
            ));
        }
        eprintln!(
            "note: what a crash or two copies do to the data is not tried without a place for each run."
        );
        return Ok(out);
    }
    // (a container outlives its `docker run` killed: no crash of it)
    if crash && sonde_proxy::container::with_settings(command, &[], &[]).is_some() {
        eprintln!(
            "note: a crash is not tried: ending `{}` does not end its container.",
            command[0]
        );
        crash = false;
    }
    out.crash = crash.then_some(points);
    out.writes = writes;
    out.copies = copies;
    Ok(out)
}

/// One try of a crash, before it is judged.
struct Try {
    point: Point,
    after: Option<sonde_analysis::trial::Where>,
    left: State,
    exit: i32,
    endless: bool,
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

struct Runs<'a> {
    s: &'a Arc<Sonde>,
    a: &'a RunArgs,
    ctx: &'a RunCtx,
    before: Option<&'a Snapshot>,
    of: String,
    file: PathBuf,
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

impl Runs<'_> {
    fn name(&self, of: &str) -> String {
        format!("{of}-{}", self.stamp)
    }

    /// The start every run has.
    fn restore(&self) {
        if let (Some(b), Ok(d)) = (self.before, sonde_core::demo::builtin_server()) {
            d.restore(b);
        }
    }

    /// Runs the program in the place `place`, its run kept as `<run>.<file>`.
    async fn one(
        &self,
        scenario: &Scenario,
        file: &str,
        place: &str,
        crash: Option<Arc<Crash>>,
    ) -> anyhow::Result<(Ran, Vec<Record>)> {
        let stem = sonde_analysis::trial::run_stem(
            &self.file,
            &Scenario {
                name: file.into(),
                ..scenario.clone()
            },
        );
        let under = Under {
            path: sonde_analysis::run::fresh_path(
                &sonde_analysis::trial::folder_for(&self.file),
                &stem,
            ),
            of: self.of.clone(),
            scenario: scenario.clone(),
            place: Some(place.into()),
            crash,
            limit: Some(self.limit),
        };
        let ran = run_once(self.s, self.a, Some(&under), self.ctx).await?;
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
        if ran.signal.is_some() {
            // half a run says nothing of the program
            let _ = std::fs::remove_file(&ran.file);
            return Ok((ran, Vec::new()));
        }
        Ok((ran, run.map_err(|e| anyhow::anyhow!(e))?.records))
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
        let mut stop = self.ctx.stop.clone();
        if stop.signal().is_some() {
            return None;
        }
        tokio::select! {
            s = self.read(place, records, base) => Some(s),
            _ = stop.asked() => None,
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
                    state.objects[i].text = data::text_of(&r.body, &[place]).or(other);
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
        let ended = tokio::select! {
            () = all => true,
            _ = self.ctx.stop.again() => false,
        };
        if !ended {
            let names: Vec<&str> = places.keys().map(String::as_str).collect();
            eprintln!(
                "  stopped before all they left was removed: look under {}",
                names.join(", ")
            );
        } else if !stuck.is_empty() {
            eprintln!(
                "  the store would not remove all they left: look under {}",
                stuck.join(", ")
            );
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
        for r in records.iter().filter(|r| sonde_analysis::left::made(r)) {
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

/// Tries the data as planned, each trial's verdict kept and printed. The
/// signal sonde was stopped by, and under what.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    s: &Arc<Sonde>,
    a: &RunArgs,
    ctx: &RunCtx,
    plan: &Plan,
    clean: &Ran,
    clean_run: &RunFile,
    before: Option<&Snapshot>,
    trying: &mut Trying,
    width: usize,
) -> anyhow::Result<Option<(i32, String)>> {
    if plan.crash.is_none() && !plan.copies {
        return Ok(None);
    }
    let ep = super::endpoint_to_record(s, ctx.rec.endpoint.as_deref()).await?;
    let runs = Runs {
        s,
        a,
        ctx,
        before,
        of: trying.of().to_string(),
        file: clean.file.clone(),
        client: s.client(&ep)?,
        stamp: stamp(),
        limit: Duration::from_secs_f64((clean.wall_ms / 1000.0 * 10.0).max(60.0)),
        wrote: Default::default(),
        unread: AtomicUsize::new(0),
    };
    let done = tried(&runs, plan, clean, clean_run, trying, width).await;
    if plan.own {
        let kept: &[String] = match &done {
            Ok(Tried::Judged(kept)) => kept,
            _ => &[],
        };
        runs.clear(kept).await;
        if !kept.is_empty() {
            eprintln!(
                "  what they left is kept to look at, under {}",
                kept.join(", ")
            );
        }
    }
    let unread = runs.unread.load(Ordering::Relaxed);
    if unread > 0 && matches!(done, Ok(Tried::Judged(_))) {
        eprintln!("  not compared: the contents of {unread} that were not read.");
    }
    Ok(match done? {
        Tried::Stopped(n, under) => Some((n, under.into())),
        Tried::Judged(_) => None,
    })
}

enum Tried {
    /// By a signal, under what.
    Stopped(i32, &'static str),
    /// The places whose data was wrong.
    Judged(Vec<String>),
}

/// [`run`], what the runs left still there.
async fn tried(
    runs: &Runs<'_>,
    plan: &Plan,
    clean: &Ran,
    clean_run: &RunFile,
    trying: &mut Trying,
    width: usize,
) -> anyhow::Result<Tried> {
    use std::io::IsTerminal;
    let color = std::io::stderr().is_terminal();
    let stopped = |under| Ok(Tried::Stopped(runs.ctx.stop.signal().unwrap_or(2), under));
    let points = plan.crash.as_deref().unwrap_or(&[]);
    eprintln!(
        "\nIts data, each time from the same start: {}. {} more runs.",
        [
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
        2 + 2 * points.len() + 4 * usize::from(plan.copies)
    );
    let crash = data_scenario(CRASH).expect("built in");
    let copies = data_scenario(COPIES).expect("built in");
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
        .chain([sonde_analysis::trial_plan::CLEAN.to_string()])
        .collect();
    let mut controls: Vec<State> = Vec::new();
    let mut untold: Option<String> = None;
    for i in 1..=2 {
        match control(runs, &quiet, i, plan.own).await? {
            Control::Stopped => return stopped(CRASH),
            Control::Not(why) => {
                untold = Some(why);
                break;
            }
            Control::Ran(state) => controls.push(state),
        }
    }
    let mut base = Baseline::of(&controls, names.clone(), plan.rules.clone());
    if untold.is_none() && base.unknown {
        untold = Some(
            "a batch of its deletes is too large to be kept, and what it left is not known".into(),
        );
    }
    if let Some(why) = untold {
        eprintln!("  not tried: {why}.");
        return Ok(Tried::Judged(Vec::new()));
    }
    let mut tries: Vec<Try> = Vec::new();
    for (i, point) in points.iter().enumerate() {
        let n = i + 1;
        let place = runs.name(&format!("{CRASH}-{n}"));
        runs.restore();
        let at = Arc::new(Crash::new(data::at_point(point.clone(), place.clone())));
        let (ran, mut records) = runs
            .one(&crash, &format!("{CRASH}-{n}"), &place, Some(at.clone()))
            .await?;
        if ran.signal.is_some() {
            return stopped(CRASH);
        }
        // it did not make that write this time: nothing was tried
        if !at.fired() {
            let _ = std::fs::remove_file(&ran.file);
            continue;
        }
        let after = data::found(point, &place, &records);
        let (ran, again) = runs
            .one(&quiet, &format!("{CRASH}-{n}-again"), &place, None)
            .await?;
        if ran.signal.is_some() {
            return stopped(CRASH);
        }
        let requests = again.len();
        records.extend(again);
        let Some(state) = runs.left(&place, &records, Some(&base)).await else {
            return stopped(CRASH);
        };
        tries.push(Try {
            point: point.clone(),
            after,
            left: state,
            exit: ran.code,
            endless: ran.stopped,
            file: ran.file,
            requests,
        });
    }
    let mut both: Vec<Both> = Vec::new();
    // begun together, then one begun half-way through the other (a schedule
    // that overlaps itself): what one interleaving leaves right by luck,
    // the other does not
    for (i, name) in [COPIES.to_string(), format!("{COPIES}-late")]
        .into_iter()
        .enumerate()
        .filter(|_| plan.copies)
    {
        let place = runs.name(&name);
        runs.restore();
        let other = format!("{name}-other");
        // (held for another time: two in step read and write the same at
        // each turn)
        let mut unlike = copies.clone();
        for r in &mut unlike.rules {
            r.effect = Effect::Delay {
                ms: COPIES_HOLD_MS * 2 / 3,
            };
        }
        let begin = Arc::new(tokio::sync::Notify::new());
        let at = half_way(plan.writes, clean_run);
        let made = std::sync::atomic::AtomicUsize::new(0);
        let tell = begin.clone();
        // (what watches for a crash, watching for that write: none is made)
        let watch = (i == 1).then(|| {
            Arc::new(Crash::new(move |r| {
                if data::changes(r)
                    && made.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == at
                {
                    tell.notify_one();
                }
                false
            }))
        });
        let (one, two) = tokio::join!(
            async {
                let ran = runs.one(&copies, &name, &place, watch).await;
                // (it ended sooner: the other begins after it)
                begin.notify_one();
                ran
            },
            async {
                if i == 1 {
                    begin.notified().await;
                }
                runs.one(&unlike, &other, &place, None).await
            },
        );
        let ((one, mut records), (two, other)) = (one?, two?);
        if one.signal.or(two.signal).is_some() {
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
            endless: one.stopped || two.stopped,
            file: one.file,
            requests,
        });
    }
    // contents that differ are held against a third run with nothing done
    // to it: what two had the same by chance is not the program's to keep
    let differs = |base: &Baseline, s: &State| base.against(s).is_some_and(|w| w.different > 0);
    if tries.iter().any(|t| differs(&base, &t.left)) || both.iter().any(|b| differs(&base, &b.left))
    {
        // (its writes held as two copies' are: a time it took, written down,
        // is not the same then)
        let held = if plan.copies { &copies } else { &quiet };
        match control(runs, held, 3, plan.own).await? {
            Control::Stopped => return stopped(CRASH),
            Control::Not(_) => {}
            Control::Ran(state) => {
                controls.push(state);
                base = Baseline::of(&controls, names, plan.rules.clone());
            }
        }
    }
    let figures = |tried: usize, writes: usize, wrong: Vec<Wrong>| Data {
        tried,
        writes,
        objects: base.objects(),
        varying: base.varying(),
        wrong,
    };
    let requests = clean_run.records.len();
    let mut keep = |mut t: sonde_analysis::trial::Trial, file: Option<&PathBuf>| {
        (t.wall_ms, t.clean_wall_ms) = (clean.wall_ms, clean.wall_ms);
        let t = trying.keep(t, file.map(PathBuf::as_path));
        eprintln!("{}", super::run::trial_line(t, color, width));
    };
    let mut wrong_places: Vec<String> = Vec::new();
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
            ),
            (shown.map_or(0, |b| b.requests), requests),
        );
        keep(t, shown.map(|b| &b.file));
    }
    Ok(Tried::Judged(wrong_places))
}

enum Control {
    Ran(State),
    Stopped,
    Not(String),
}

/// A run with nothing done to it, from the same start.
async fn control(
    runs: &Runs<'_>,
    quiet: &Scenario,
    i: usize,
    own: bool,
) -> anyhow::Result<Control> {
    let place = runs.name(&format!("clean-{i}"));
    runs.restore();
    let (ran, records) = runs.one(quiet, &format!("clean-{i}"), &place, None).await?;
    if ran.signal.is_some() {
        return Ok(Control::Stopped);
    }
    // (no trial of its own: only what it left is read)
    let _ = std::fs::remove_file(&ran.file);
    if ran.code != 0 {
        return Ok(Control::Not(format!(
            "run once more with nothing done to it, the program exited {}",
            ran.code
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
        return Ok(Control::Not(format!(
            "{}/{} does not name its run's place, and the next run would start from what this one left",
            o.bucket, o.key
        )));
    }
    Ok(Control::Ran(state))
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
                sonde_analysis::left::trial_names(&key, &[&format!("crash-3-{s}")]),
                "b/{trial}/x.json"
            );
        }
    }
}
