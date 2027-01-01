//! A run as a window shows it: analysed once, then looked at in pages.
//! The view carries the totals, the signals, the profile, the findings and
//! the first page of operations; the rest are asked for in ranges, sorted
//! and narrowed here. What is sent does not grow with the run.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::episode::{Episode, Observation, Outcome, Shape, observations_of, shared_notes};
use crate::fixes::WhatIf;
use crate::profile::{Profile, RequestPrices};
use crate::run::RunFile;
use crate::signals::Signals;
use crate::summary::Summary;

/// Operations in a page when none is asked for, and at most.
pub const PAGE: usize = 500;
pub const PAGE_MAX: usize = 5000;
/// Operations a finding lists in the view (the rest: [`Analysis::finding_episodes`]).
pub const FINDING_EPISODES: usize = 200;
/// Request ids an operation's row carries (all of them: [`Analysis::episode`]).
pub const ROW_RECORDS: usize = 64;
/// Operations [`Analysis::episodes_at`] names at most.
const AT_MOST: usize = 200;

/// What the table sorts by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    #[default]
    Time,
    Duration,
    Requests,
}

/// A range of a run's operations, as the table asks for it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub offset: usize,
    pub limit: Option<usize>,
    pub sort: Sort,
    pub descending: bool,
    /// Only the operations of this finding (its place in the findings).
    pub finding: Option<usize>,
    /// Only the operations running in this window, in ms from the first
    /// operation's start.
    pub slice: Option<(f64, f64)>,
    /// Only the operations whose title or notes hold this, whatever its case.
    pub text: Option<String>,
    /// Only the operations that did not end well.
    pub failed: bool,
    /// Only the operations that sent a request of this kind (`GetObject`).
    pub kind: Option<String>,
    /// Only the operations that got this answer: a row of the run's
    /// statuses ([`crate::signals::StatusRow`]), its status (none: no
    /// answer) and S3's code.
    pub status: Option<StatusPick>,
    /// Only the operations with a request in this bucket of the latency
    /// histogram ([`crate::profile::LATENCY_EDGES`]): the edge under it
    /// and its own (none: the last, everything slower). The bucket is the
    /// one its upper edge names, whatever the edge under it says.
    pub latency: Option<(f64, Option<f64>)>,
    /// Only the operations with a request under this prefix: a row of the
    /// run's prefixes (`other`: the rest), or a stretch's.
    pub prefix: Option<String>,
    /// Only the operations with a request from this caller: the place in
    /// the program's code its `x-sonde-caller` named, or an imported log's
    /// requester ([`sonde_proxy::callers::caller`]).
    pub caller: Option<String>,
}

/// A row of the run's statuses, as a query names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct StatusPick {
    pub status: Option<u16>,
    pub code: Option<String>,
    /// And the answers of the same status that came with no code of S3's
    /// (a HEAD's 404 has no body): the app's one row per status.
    pub bare: bool,
}

impl Query {
    /// What decides which operations and in what order: all but the range.
    fn order_key(&self) -> Query {
        Query {
            offset: 0,
            limit: None,
            text: self
                .text
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_lowercase),
            ..self.clone()
        }
    }
}

/// What an operation's requests were and got: what a query by kind, answer or
/// latency reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Masks {
    /// The kinds of request, as bits of `kind_names` (the 64th holds every
    /// kind past the 63rd).
    kinds: u64,
    /// The answers, as bits of `status_names` (as `kinds`).
    statuses: u64,
    /// The latency buckets ([`crate::profile::LATENCY_EDGES`]) they fell in.
    latencies: u16,
}

/// A run, analysed.
pub struct Analysis {
    pub episodes: Vec<Episode>,
    pub observations: Vec<Observation>,
    pub shared_notes: Vec<String>,
    pub summary: Summary,
    pub profile: Profile,
    pub signals: Signals,
    pub what_if: Option<WhatIf>,
    /// The findings as diagnoses, in order: one each root cause.
    pub diagnoses: Vec<crate::fixes::Diagnosis>,
    /// Where its time went.
    pub time: Option<crate::summary::TimeAccount>,
    /// Its money a month, when that can be said ([`crate::month`]).
    pub month: Option<crate::month::Month>,
    /// The SDK that sent most of its requests (`boto3 1.44`).
    pub sdk: Option<String>,
    /// The requests a fault scenario answered, by id.
    pub injected: Vec<u64>,
    /// Why the store was never reached, when it was not ([`crate::signals::unreachable`]).
    pub unreachable: Option<crate::phrase::Phrase>,
    /// Where the program sent S3 requests that are not in the run ([`crate::pointed::elsewhere`]).
    pub elsewhere: Vec<crate::pointed::Gone>,
    /// What limits it ([`crate::depth::limit`]).
    pub limit: Option<crate::depth::Limit>,
    /// Where its slowest requests' time went ([`crate::depth::tail`]).
    pub tail: Option<crate::depth::Tail>,
    /// How far its busiest prefixes are from throttling ([`crate::depth::headroom`]).
    pub headroom: Vec<crate::depth::Headroom>,
    /// What each caller sent and cost ([`crate::depth::ledger`]).
    pub ledger: Option<crate::depth::Ledger>,
    /// What one operation of each kind takes, what the program did itself,
    /// and the run at a store's distance ([`crate::why`]).
    pub why: crate::why::Why,
    /// Which operation each request belongs to.
    owner: crate::episode::Owners,
    /// What each operation sent and got, by its place in `masks` (a million
    /// operations are of a few kinds).
    sent: Vec<u32>,
    masks: Vec<Masks>,
    kind_names: Vec<String>,
    status_names: Vec<(Option<u16>, Option<String>)>,
    /// The folders each operation's requests went to: `folder_ids[at[i]..at[i + 1]]`
    /// of `folder_names` (as [`crate::profile::folder_of`] names them).
    folder_at: Vec<u32>,
    folder_ids: Vec<u32>,
    folder_names: Vec<String>,
    /// The operations each caller sent a request of (the place its
    /// `x-sonde-caller` named, an imported log's requester), in order: a
    /// map, not bits, so no caller past the 63rd is folded into another.
    callers: std::collections::HashMap<String, Vec<u32>>,
    /// Its callers are an imported log's requesters (no request named a
    /// place in code): said "requester", not "caller".
    requesters: bool,
    /// The first operation's start and the last end.
    span: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// The order last asked for: the next page of it does not sort again.
    order: Mutex<Option<(Query, Arc<Vec<u32>>)>>,
}

/// The bit of `name` among `names`, which it joins if it is new: one of the
/// first 63, or the 64th for every one past them.
fn bit_of<N, K: Copy>(
    names: &mut Vec<N>,
    name: K,
    same: impl Fn(&N, K) -> bool,
    own: impl Fn(K) -> N,
) -> u32 {
    match names.iter().position(|n| same(n, name)) {
        Some(b) => b as u32,
        None if names.len() < 63 => {
            names.push(own(name));
            names.len() as u32 - 1
        }
        None => 63,
    }
}

/// The bucket of the latency histogram a request of `ms` is counted in.
fn latency_bucket(ms: f64) -> usize {
    use crate::profile::LATENCY_EDGES;
    LATENCY_EDGES
        .iter()
        .position(|e| ms <= *e)
        .unwrap_or(LATENCY_EDGES.len() - 1)
}

fn millis(a: DateTime<Utc>, b: DateTime<Utc>) -> f64 {
    (b - a).num_microseconds().unwrap_or(0) as f64 / 1000.0
}

impl Analysis {
    /// Adds the trial's findings ([`crate::trial::findings`]) to the run's,
    /// each a diagnosis of its own: one that broke among what is wrong, first
    /// ([`crate::fixes::wrong`]); one that degraded, no saving, last.
    pub fn add_trials(&mut self, trials: &[crate::trial::Trial]) {
        let mut all: Vec<(crate::fixes::Diagnosis, Vec<usize>)> =
            std::mem::take(&mut self.diagnoses)
                .into_iter()
                .map(|d| {
                    let g = d.findings.clone();
                    (d, g)
                })
                .collect();
        for o in crate::trial::findings(trials) {
            all.push((
                crate::fixes::Diagnosis {
                    id: o.identity.clone(),
                    findings: Vec::new(),
                    identities: Vec::new(),
                    level: "info",
                    serial: None,
                    moot: false,
                    work_ms: 0.0,
                    saves_ms: 0.0,
                    saves_cost: 0.0,
                    saves_requests: 0,
                    basis: None,
                    simulated: None,
                    saving: Vec::new(),
                    saving_text: String::new(),
                    rest: None,
                    at_once: None,
                },
                vec![self.observations.len()],
            ));
            self.observations.push(o);
        }
        let obs = &self.observations;
        all.sort_by_key(|(_, g)| !g.first().is_some_and(|&i| crate::fixes::wrong(&obs[i])));
        self.diagnoses = crate::fixes::in_order(all, &mut self.observations);
    }

    /// `path` (a run, its `header` and `records`, analysed as this) against
    /// its program's run before it, its history in `dir`
    /// ([`crate::fixloop::since_last`]). Its
    /// operations are not made again, and its findings at any threshold
    /// only when there is a run before to judge: 18.0 made both for every
    /// `show`, a third more time and memory at a million requests.
    pub fn since_last(
        &self,
        dir: &std::path::Path,
        path: &std::path::Path,
        header: &crate::run::RunHeader,
        records: &[reqlog::Record],
        prices: &dyn Fn(&str) -> RequestPrices,
    ) -> Option<crate::fixloop::SinceLast> {
        self.since(dir, path, header, records, prices, None)
    }

    /// [`Analysis::since_last`] against `named` (`sonde run --since`) when
    /// given, else the program's run before it.
    pub fn since(
        &self,
        dir: &std::path::Path,
        path: &std::path::Path,
        header: &crate::run::RunHeader,
        records: &[reqlog::Record],
        prices: &dyn Fn(&str) -> RequestPrices,
        named: Option<&std::path::Path>,
    ) -> Option<crate::fixloop::SinceLast> {
        let key = crate::program::key_of(header)?;
        if !header.is_recording() {
            return None;
        }
        let before = named
            .map(std::path::Path::to_path_buf)
            .or_else(|| crate::fixloop::previous_run(dir, &key, header, path));
        let traces = match &before {
            Some(_) => crate::episode::traces_of(header, records, &self.episodes),
            None => Vec::new(),
        };
        // (only ever the later run compared: its asks are not read; and with
        // none before it, what a comparison alone reads is not worked out)
        let (profile, observations) = (self.profile.clone(), self.observations.clone());
        let mut run = match &before {
            Some(_) => crate::profile::Run::later(records, profile, observations, traces),
            None => crate::profile::Run::alone(records.len(), profile, observations),
        };
        // its time the program's, as the run before's and its head line's
        match &before {
            Some(_) => run.of_header(header, records),
            None => run.program_ms = crate::run::compared_ms(header, records),
        }
        // what its pool was offered: its program's next run is judged by it
        run.pool = crate::pool::tried(self.limit.as_ref(), &self.observations);
        run.went = self.why.went.clone();
        crate::fixloop::since_last(dir, path, header, records, run, prices, named)
    }

    fn masks_of(&self, operation: usize) -> &Masks {
        &self.masks[self.sent[operation] as usize]
    }

    pub fn of(s: &RunFile, prices: &RequestPrices) -> Analysis {
        Analysis::with(&s.header, &s.records, &s.vitals, prices)
    }

    /// [`Analysis::with`] of requests alone.
    pub fn of_records(
        header: &crate::run::RunHeader,
        records: &[reqlog::Record],
        prices: &RequestPrices,
    ) -> Analysis {
        Analysis::with(header, records, &Default::default(), prices)
    }

    /// Everything a run amounts to, worked out once: its counts, its
    /// signals, where its time went, its operations and its findings.
    pub fn with(
        header: &crate::run::RunHeader,
        records: &[reqlog::Record],
        vitals: &crate::vitals::Vitals,
        prices: &RequestPrices,
    ) -> Analysis {
        let n = records.len();
        // (what several of the steps ask, worked out once)
        let _held = crate::signals::held(records);
        crate::at_once::parts! { n;
            episodes = crate::episode::episodes(records);
            signals = crate::signals::of_run(records, prices, header);
            profile = crate::profile::profile(records, prices);
        }
        // (these after those, whose lists together are the most of any step)
        crate::at_once::parts! { n;
            summary = crate::summary::summarize_run(records, header);
            repeated = crate::why::again(records);
        }
        profile.of_header(header, records);
        let mut observations = observations_of(header, records, &episodes);
        profile.slowed = crate::detect::slower::drawn(records, &observations);
        // (an imported log's times are to the second: its waiting is not known)
        let timed = !header.whole_seconds;
        let reckoning = crate::fixes::Reckoning::of(records, &profile, timed).on(header);
        crate::fixes::rank_by_saving(&mut observations, &reckoning);
        let shared_notes = shared_notes(&episodes)
            .into_iter()
            .map(|(_, n, _, _)| n)
            .collect();
        let mut what_if = crate::fixes::what_if(&reckoning, &observations);
        let month = crate::month::month(
            header,
            summary.seconds,
            profile.cost.amount,
            &profile.cost.currency,
        );
        let mut diagnoses =
            crate::fixes::diagnose(&mut observations, &episodes, &reckoning, month.as_ref());
        let work = crate::why::work(records, vitals, header);
        crate::fixes::add_work(
            &mut diagnoses,
            &mut observations,
            &reckoning,
            &work,
            month.as_ref(),
        );
        if let Some(w) = &mut what_if {
            w.add_work(&diagnoses, reckoning.most_ms);
        }
        crate::evidence::draw(&mut observations, &episodes, records);
        let at_store = crate::why::at_store(header, &reckoning, &observations, &diagnoses);
        let (mut limit, pool) = crate::pool::of_run(records, &reckoning, &summary, header);
        let waits = reckoning.waits;
        // (a run held again, in the order it is replayed: 45 MB at a million, let
        // go before the operations are counted over)
        drop((reckoning.orders, reckoning.chains));
        crate::at_once::parts! { n;
            why = crate::why::why(
                records,
                &repeated,
                &episodes,
                vitals,
                header,
                waits,
                prices,
                &reckoning.by_id,
                &profile.chains,
                at_store,
            );
            counted = {
                // the kinds each operation sent, a bit a kind; the answers it got, the
                // latency buckets its requests fell in, and the folders they went to
                let mut kind_names: Vec<String> = Vec::new();
                let mut sent: Vec<u32> = Vec::with_capacity(episodes.len());
                let mut masks: Vec<Masks> = Vec::new();
                let mut mask_at: std::collections::HashMap<Masks, u32> = Default::default();
                let mut status_names: Vec<(Option<u16>, Option<String>)> = Vec::new();
                let mut folder_names: Vec<String> = Vec::new();
                let mut folder_of: std::collections::HashMap<(&str, &str), u32> = Default::default();
                let mut folder_at: Vec<u32> = Vec::with_capacity(episodes.len() + 1);
                let mut folder_ids: Vec<u32> = Vec::with_capacity(episodes.len());
                let mut callers: std::collections::HashMap<String, Vec<u32>> = Default::default();
                let (mut placed, mut requested) = (false, false);
                for (i, e) in episodes.iter().enumerate() {
                    folder_at.push(folder_ids.len() as u32);
                    let mine = folder_ids.len();
                    let mut mask = Masks::default();
                    for r in e.records.iter().filter_map(|id| reckoning.by_id.get(id)) {
                        mask.kinds |= 1
                            << bit_of(
                                &mut kind_names,
                                r.kind.as_str(),
                                |n, k| n == k,
                                |k| k.to_string(),
                            );
                        let answer = (
                            r.status,
                            r.rare()
                                .error_body
                                .as_deref()
                                .and_then(crate::signals::s3_code),
                        );
                        mask.statuses |= 1
                            << bit_of(
                                &mut status_names,
                                answer,
                                |n, a| n.0 == a.0 && n.1.as_deref() == a.1,
                                |a| (a.0, a.1.map(str::to_string)),
                            );
                        mask.latencies |= 1 << latency_bucket(crate::signals::took_ms(r));
                        let b = r.bucket.as_deref().unwrap_or("");
                        let k = r.key.as_deref().unwrap_or("");
                        let dir = k.rfind('/').map_or("", |at| &k[..=at]);
                        let id = *folder_of.entry((b, dir)).or_insert_with(|| {
                            folder_names.push(crate::profile::folder_of(r));
                            folder_names.len() as u32 - 1
                        });
                        if !folder_ids[mine..].contains(&id) {
                            folder_ids.push(id);
                        }
                        if let Some(c) = sonde_proxy::callers::caller(r) {
                            match r.requester().map(sonde_proxy::callers::role_of) == Some(c.as_str()) {
                                true => requested = true,
                                false => placed = true,
                            }
                            let ops = callers.entry(c).or_default();
                            if ops.last() != Some(&(i as u32)) {
                                ops.push(i as u32);
                            }
                        }
                    }
                    sent.push(*mask_at.entry(mask).or_insert_with(|| {
                        masks.push(mask);
                        masks.len() as u32 - 1
                    }));
                }
                folder_at.push(folder_ids.len() as u32);
                drop(folder_of);
                (sent, masks, kind_names, status_names, folder_at, folder_ids, folder_names, callers, requested && !placed)
            };
        }
        let mut why = why;
        let (
            sent,
            masks,
            kind_names,
            status_names,
            folder_at,
            folder_ids,
            folder_names,
            callers,
            requesters,
        ) = counted;
        crate::why::mark(
            &mut why,
            records,
            &reckoning.by_id,
            header,
            &diagnoses,
            &observations,
        );
        // queued for the client's pool: a diagnosis of its own, so the plan
        // leads to its settings (38.0)
        if let Some(f) = pool {
            crate::pool::into_plan(f, &mut diagnoses, &mut observations);
        }
        let tail = crate::depth::tail(records, &profile, timed);
        let headroom = crate::depth::headroom(records, timed);
        let ledger = crate::depth::ledger(&profile, &observations, requesters);
        let mut time = crate::summary::time_account(records, &summary, &profile, header);
        crate::summary::said_once(&mut time, &mut limit);
        let owner = crate::episode::Owners::of(&episodes);
        let span = episodes.iter().map(|e| e.start).min().and_then(|start| {
            let end = episodes.iter().map(|e| e.end).max()?;
            Some((start, end))
        });
        Analysis {
            sdk: sonde_proxy::callers::sdk_of(records),
            summary,
            signals,
            injected: records
                .iter()
                .filter(|r| r.rare().injected.is_some())
                .map(|r| r.id)
                .collect(),
            unreachable: crate::signals::unreachable_phrase(records, &header.url),
            elsewhere: crate::pointed::elsewhere(vitals, records),
            episodes,
            observations,
            shared_notes,
            profile,
            what_if,
            diagnoses,
            time,
            month,
            owner,
            sent,
            masks,
            kind_names,
            status_names,
            folder_at,
            folder_ids,
            folder_names,
            callers,
            requesters,
            limit,
            tail,
            headroom,
            ledger,
            why,
            span,
            order: Mutex::new(None),
        }
    }

    /// An operation as a row: what the table and the inspector read. Its
    /// title is its phrases (the English is sent only where there are
    /// none), its requests' ids are cut to `records` at most.
    fn row(&self, index: usize, records: usize) -> Option<Value> {
        let e = self.episodes.get(index)?;
        let mut v = serde_json::to_value(e).ok()?;
        let o = v.as_object_mut()?;
        if !o["titleText"].as_array().is_none_or(Vec::is_empty) {
            o.remove("title");
        }
        if e.records.len() > records {
            o.insert("records".into(), json!(&e.records[..records]));
        }
        o.insert("index".into(), json!(index));
        o.insert("requests".into(), json!(e.records.len()));
        // how long it took, to the µs: its times as ISO text read to the ms
        // alone in a page, and said "0 ms" of a 0.2 ms operation
        let took = (e.end - e.start).num_microseconds().unwrap_or(0).max(0);
        o.insert("tookMs".into(), json!(took as f64 / 1000.0));
        if e.shape == Shape::Probe || e.title().contains("found nothing") {
            o.insert("miss".into(), json!(true));
        }
        Some(v)
    }

    /// One operation, with every request's id.
    pub fn episode(&self, index: usize) -> Option<Value> {
        self.row(index, usize::MAX)
    }

    /// The operation a request belongs to.
    pub fn episode_of(&self, record: u64) -> Option<usize> {
        self.owner.get(record).map(|i| i as usize)
    }

    /// The operations a query shows, in its order.
    fn order(&self, q: &Query) -> Arc<Vec<u32>> {
        let key = q.order_key();
        if let Some((k, order)) = &*self.order.lock()
            && *k == key
        {
            return order.clone();
        }
        let eps = &self.episodes;
        let t0 = self.span.map(|s| s.0);
        // a kind no request had narrows to nothing; one past the 63rd to every one past it
        let kind_bit =
            key.kind
                .as_deref()
                .map(|k| match self.kind_names.iter().position(|n| n == k) {
                    Some(b) => 1u64 << b,
                    None if self.kind_names.len() >= 63 => 1u64 << 63,
                    None => 0,
                });
        // a row of the statuses as a bit, as a kind is
        let status_bit = key.status.as_ref().map(|want| {
            let bit = |code: Option<&str>| match self
                .status_names
                .iter()
                .position(|(s, c)| *s == want.status && c.as_deref() == code)
            {
                Some(b) => 1u64 << b,
                None if self.status_names.len() >= 63 => 1u64 << 63,
                None => 0,
            };
            let mut mask = bit(want.code.as_deref());
            if want.bare {
                mask |= bit(None);
            }
            mask
        });
        // the bucket its upper edge names (none: the last)
        let latency_bit = key.latency.map(|(_, hi)| {
            let last = crate::profile::LATENCY_EDGES.len() - 1;
            1u16 << hi.map_or(last, latency_bucket)
        });
        // the folders under the prefix: as the run's prefixes count them, or
        // (a stretch's, no row of the run's) every folder under it
        let folders: Option<Vec<bool>> = key.prefix.as_deref().map(|want| {
            let p = &self.profile;
            let row = p.prefixes.iter().any(|x| x.prefix == want);
            self.folder_names
                .iter()
                .map(|f| match row {
                    true => {
                        crate::profile::prefix_row(&p.prefix_groups, &p.prefixes, f) == Some(want)
                    }
                    false => f.starts_with(want),
                })
                .collect()
        });
        // a caller no request named narrows to nothing
        let caller: Option<&[u32]> = key
            .caller
            .as_deref()
            .map(|c| self.callers.get(c).map_or(&[][..], Vec::as_slice));
        let keep = |i: &u32| {
            let e = &eps[*i as usize];
            let at = *i as usize;
            if let Some(ops) = caller
                && ops.binary_search(i).is_err()
            {
                return false;
            }
            if key.failed && *e.outcome() == Outcome::Ok {
                return false;
            }
            if let Some(bit) = kind_bit
                && self.masks_of(at).kinds & bit == 0
            {
                return false;
            }
            if let Some(bit) = status_bit
                && self.masks_of(at).statuses & bit == 0
            {
                return false;
            }
            if let Some(bit) = latency_bit
                && self.masks_of(at).latencies & bit == 0
            {
                return false;
            }
            if let Some(under) = &folders {
                let (a, b) = (self.folder_at[at] as usize, self.folder_at[at + 1] as usize);
                if !self.folder_ids[a..b].iter().any(|f| under[*f as usize]) {
                    return false;
                }
            }
            if let (Some((a, b)), Some(t0)) = (key.slice, t0)
                && !(millis(t0, e.start) < b && millis(t0, e.end) >= a)
            {
                return false;
            }
            if let Some(text) = &key.text {
                let holds = |t: &str| t.to_lowercase().contains(text.as_str());
                if !holds(&e.title()) && !e.notes().iter().any(|n| holds(n)) {
                    return false;
                }
            }
            true
        };
        let mut order: Vec<u32> = match key.finding {
            Some(f) => self
                .observations
                .get(f)
                .map(|o| o.episodes.iter().map(|i| *i as u32).collect())
                .unwrap_or_default(),
            None => (0..eps.len() as u32).collect(),
        };
        order.retain(keep);
        // (already in time order: sorted only for another key, or backwards)
        if key.sort != Sort::Time || key.descending {
            let by = |i: u32| -> i64 {
                let e = &eps[i as usize];
                match key.sort {
                    Sort::Time => e.start.timestamp_micros(),
                    Sort::Duration => (e.end - e.start).num_microseconds().unwrap_or(i64::MAX),
                    Sort::Requests => e.records.len() as i64,
                }
            };
            // equal ones in the run's order, whichever way the rest go
            order.sort_by(|a, b| {
                let (x, y) = (by(*a), by(*b));
                let c = if key.descending { y.cmp(&x) } else { x.cmp(&y) };
                c.then(a.cmp(b))
            });
        }
        let order = Arc::new(order);
        *self.order.lock() = Some((key, order.clone()));
        order
    }

    /// A page of operations: `{ total, offset, rows }`.
    pub fn page(&self, q: &Query) -> Value {
        let order = self.order(q);
        let limit = q.limit.unwrap_or(PAGE).min(PAGE_MAX);
        let rows: Vec<Value> = order
            .iter()
            .skip(q.offset)
            .take(limit)
            .filter_map(|i| self.row(*i as usize, ROW_RECORDS))
            .collect();
        json!({ "total": order.len(), "offset": q.offset, "rows": rows })
    }

    /// The row a query shows an operation at; `None` when it leaves it out.
    pub fn row_of(&self, q: &Query, index: usize) -> Option<usize> {
        self.order(q).iter().position(|i| *i as usize == index)
    }

    /// The operations running at `at` (the first [`AT_MOST`]), or else the
    /// nearest one: output is read a moment after it is written, so a line
    /// can come in just after the request it announced.
    pub fn episodes_at(&self, at: DateTime<Utc>) -> Vec<usize> {
        let running: Vec<usize> = self
            .episodes
            .iter()
            .enumerate()
            .filter(|(_, e)| e.start <= at && at <= e.end)
            .map(|(i, _)| i)
            .take(AT_MOST)
            .collect();
        if !running.is_empty() {
            return running;
        }
        self.episodes
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| {
                if at < e.start {
                    e.start - at
                } else {
                    at - e.end
                }
            })
            .map(|(i, _)| vec![i])
            .unwrap_or_default()
    }

    /// A range of the operations a finding is about.
    pub fn finding_episodes(&self, finding: usize, offset: usize, limit: usize) -> Vec<usize> {
        self.observations
            .get(finding)
            .map(|o| {
                o.episodes
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .copied()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What a window opens with: everything but the operations past the
    /// first page, and the findings' operations past the first
    /// [`FINDING_EPISODES`].
    pub fn view(&self, path: &str, header: &crate::run::RunHeader) -> Map<String, Value> {
        let mut formats: std::collections::BTreeMap<&str, usize> = Default::default();
        let mut shapes: std::collections::BTreeMap<String, usize> = Default::default();
        for e in &self.episodes {
            if let Some(f) = e.format {
                *formats.entry(f.name()).or_default() += 1;
            }
            let shape = serde_json::to_value(e.shape)
                .ok()
                .and_then(|k| k.as_str().map(String::from))
                .unwrap_or_default();
            *shapes.entry(shape).or_default() += 1;
        }
        let findings: Vec<Value> = self
            .observations
            .iter()
            .map(|o| {
                let mut v = to(o);
                if let Some(m) = v.as_object_mut() {
                    if o.episodes.len() > FINDING_EPISODES {
                        m.insert("operations".into(), json!(&o.episodes[..FINDING_EPISODES]));
                    }
                    m.insert("operationsTotal".into(), json!(o.episodes.len()));
                    if let Some(e) = o.episodes.first().and_then(|i| self.episodes.get(*i)) {
                        m.insert("firstStart".into(), json!(e.start));
                    }
                }
                v
            })
            .collect();
        let first: Vec<Value> = (0..self.episodes.len().min(PAGE))
            .filter_map(|i| self.row(i, ROW_RECORDS))
            .collect();
        let mut v = Map::new();
        v.insert("path".into(), json!(path));
        v.insert("header".into(), to(header));
        v.insert("summary".into(), to(&self.summary));
        v.insert("profile".into(), to(&self.profile));
        v.insert("signals".into(), to(&self.signals));
        v.insert("whatIf".into(), to(&self.what_if));
        v.insert("diagnoses".into(), to(&self.diagnoses));
        v.insert("time".into(), to(&self.time));
        v.insert("month".into(), to(&self.month));
        v.insert("limit".into(), to(&self.limit));
        // (the app's run says it as its head: 39.0 said "limited by your program's own work")
        if let Some(u) = &self.unreachable {
            v.insert("unreachable".into(), to(u));
        }
        if !self.elsewhere.is_empty() {
            v.insert("elsewhere".into(), to(&self.elsewhere));
        }
        if let Some(t) = &self.tail {
            v.insert("tail".into(), to(t));
        }
        if !self.headroom.is_empty() {
            v.insert("headroom".into(), to(&self.headroom));
        }
        if let Some(l) = &self.ledger {
            v.insert("ledger".into(), to(l));
        }
        v.insert("why".into(), to(&self.why));
        v.insert("injected".into(), json!(self.injected));
        v.insert("sdk".into(), json!(self.sdk));
        if self.requesters {
            v.insert("requesters".into(), json!(true));
        }
        v.insert("operations".into(), Value::Array(first));
        v.insert("operationsTotal".into(), json!(self.episodes.len()));
        v.insert(
            "span".into(),
            match self.span {
                Some((start, end)) => json!({ "start": start, "end": end }),
                None => Value::Null,
            },
        );
        v.insert(
            "families".into(),
            json!({ "formats": formats, "kinds": shapes }),
        );
        v.insert("observations".into(), Value::Array(findings));
        v.insert("sharedNotes".into(), json!(self.shared_notes));
        v
    }
}

/// Anything that serializes, as a JSON value (null when it cannot be).
fn to<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqlog::Record;

    fn run(n: u64) -> RunFile {
        let records = (0..n)
            .map(|i| Record {
                id: i + 1,
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 100).unwrap(),
                method: if i % 7 == 0 { "PUT" } else { "GET" }.into(),
                kind: if i % 7 == 0 { "PutObject" } else { "GetObject" }.into(),
                bucket: Some("b".into()),
                key: Some(format!("data/k{i:05}").into()),
                status: Some(if i % 50 == 3 { 500 } else { 200 }),
                // the later, the quicker: sorting by time taken is not the order they came in
                latency_ms: 1.0 + (n - i) as f64 / 10.0,
                ..Default::default()
            })
            .collect();
        RunFile {
            header: crate::run::RunHeader::new("e", "https://e", "r", None),
            records,
            logs: Vec::new(),
            vitals: Default::default(),
            afresh: false,
        }
    }

    #[test]
    fn the_view_carries_the_first_page_and_the_count_of_the_rest() {
        let s = run(1800);
        let a = Analysis::of(&s, &RequestPrices::default());
        assert_eq!(a.episodes.len(), 1800);
        let v = a.view("p.sonde", &s.header);
        assert_eq!(v["operations"].as_array().unwrap().len(), PAGE);
        assert_eq!(v["operationsTotal"], 1800);
        let row = &v["operations"][3];
        assert_eq!(row["index"], 3);
        assert_eq!(row["requests"], 1);
        // said once: by its phrases
        assert!(row.get("title").is_none() && row["titleText"][0]["key"] == "request");
        assert_eq!(v["span"]["start"], json!(a.episodes[0].start));
        assert_eq!(v["families"]["kinds"]["request"], 1800);
        // the view of 1800 operations is no larger than that of 500
        let small = Analysis::of(&run(500), &RequestPrices::default());
        let (big, little) = (
            serde_json::to_string(&v["operations"]).unwrap().len(),
            serde_json::to_string(&small.view("p", &s.header)["operations"])
                .unwrap()
                .len(),
        );
        // (each row's `tookMs` is as long as its figure: a few bytes either way)
        assert!(big.abs_diff(little) <= PAGE * 4, "{big} against {little}");
    }

    #[test]
    fn a_caller_narrows_to_the_operations_it_sent_and_a_requester_is_said_so() {
        let mut s = run(300);
        // two places in the code, every third request from the second; the rest name none
        for r in &mut s.records {
            let place = match r.id % 3 {
                0 => "etl/load.py:212 read_manifest",
                1 => "etl/load.py:40 main",
                _ => continue,
            };
            r.lists_mut()
                .request_headers
                .push(reqlog::Header::new("x-sonde-caller", place));
        }
        let a = Analysis::of(&s, &RequestPrices::default());
        let q = |json: Value| -> Query { serde_json::from_value(json).unwrap() };
        let first = a.page(&q(json!({ "caller": "etl/load.py:212 read_manifest" })));
        assert_eq!(first["total"], 100);
        assert!(
            first["rows"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["records"][0].as_u64().unwrap() % 3 == 0)
        );
        assert_eq!(
            a.page(&q(json!({ "caller": "etl/load.py:40 main" })))["total"],
            100
        );
        // with another narrowing, both hold
        let both = a.page(&q(
            json!({ "caller": "etl/load.py:40 main", "kind": "PutObject" }),
        ));
        assert!(both["total"].as_u64().unwrap() > 0 && both["total"].as_u64().unwrap() < 100);
        // a caller no request named: nothing
        assert_eq!(a.page(&q(json!({ "caller": "nowhere.py:1" })))["total"], 0);
        assert!(a.view("p", &s.header).get("requesters").is_none());
        // an imported log's requester: the same narrowing, said as one
        let mut log = run(20);
        for r in &mut log.records {
            r.lists_mut().requester = Some(format!("arn:aws:iam::1:user/u{}", r.id % 2).into());
        }
        let a = Analysis::of(&log, &RequestPrices::default());
        assert_eq!(
            a.page(&q(json!({ "caller": "arn:aws:iam::1:user/u1" })))["total"],
            10
        );
        assert_eq!(a.view("p", &log.header)["requesters"], true);
    }

    #[test]
    fn pages_follow_the_tables_sorting_and_narrowing() {
        let s = run(1800);
        let a = Analysis::of(&s, &RequestPrices::default());
        let q = |json: Value| -> Query { serde_json::from_value(json).unwrap() };
        // the next page of the run's own order
        let p = a.page(&q(json!({ "offset": 500, "limit": 3 })));
        assert_eq!(p["total"], 1800);
        let idx = |p: &Value| -> Vec<u64> {
            p["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["index"].as_u64().unwrap())
                .collect()
        };
        assert_eq!(idx(&p), [500, 501, 502]);
        // the slowest first: the earliest took longest
        let slow = a.page(&q(
            json!({ "sort": "duration", "descending": true, "limit": 2 }),
        ));
        assert_eq!(idx(&slow), [0, 1]);
        // and where the table shows an operation under that order
        let by_duration = q(json!({ "sort": "duration" }));
        assert_eq!(a.row_of(&by_duration, 1799), Some(0));
        assert_eq!(a.row_of(&by_duration, 0), Some(1799));
        // those that failed, by a word of their title
        let failed = a.page(&q(json!({ "failed": true })));
        assert_eq!(failed["total"], 36);
        assert_eq!(idx(&failed)[..2], [3, 53]);
        // those that sent a kind of request
        let puts = a.page(&q(json!({ "kind": "PutObject" })));
        assert_eq!(puts["total"], 258);
        assert_eq!(idx(&puts)[..2], [0, 7]);
        assert_eq!(a.page(&q(json!({ "kind": "DeleteObject" })))["total"], 0);
        let named = a.page(&q(json!({ "text": "K00042" })));
        assert_eq!(idx(&named), [42]);
        assert_eq!(a.row_of(&q(json!({ "text": "k00042" })), 7), None);
        // a slice of time: the operations running in it (100 ms apart, the
        // first taking 181 ms)
        let slice = a.page(&q(json!({ "slice": [1000.0, 1200.0] })));
        assert!(
            idx(&slice).contains(&10) && idx(&slice).contains(&11) && !idx(&slice).contains(&12)
        );
        // a request's operation, and the operations at a moment
        assert_eq!(a.episode_of(43), Some(42));
        assert_eq!(
            a.episodes_at(s.records[1799].time + chrono::Duration::hours(1)),
            [1799]
        );
        assert_eq!(a.episode(42).unwrap()["records"], json!([43]));
    }

    /// 34.6: a row of the statuses, a bar of the latency's histogram and a
    /// row of the prefixes, each pressed, narrow the operations as a kind does.
    #[test]
    fn a_status_a_latency_bucket_and_a_prefix_narrow_the_operations() {
        let mut s = run(300);
        for (i, r) in s.records.iter_mut().enumerate() {
            r.key = Some(format!("{}/k{i}", ["logs", "data/a", "data/b"][i % 3]).into());
            r.latency_ms = if i % 10 == 0 { 600.0 } else { 3.0 };
            if i == 7 {
                r.status = Some(503);
                r.rare_mut().error_body = Some("<Error><Code>SlowDown</Code></Error>".into());
            }
        }
        let a = Analysis::of(&s, &RequestPrices::default());
        let q = |json: Value| -> Query { serde_json::from_value(json).unwrap() };
        let total = |json: Value| a.page(&q(json))["total"].as_u64().unwrap();
        // the statuses' rows: a status and its code; none: no answer
        assert_eq!(
            total(json!({ "status": { "status": 503, "code": "SlowDown" } })),
            1
        );
        assert_eq!(total(json!({ "status": { "status": 500 } })), 6);
        assert_eq!(total(json!({ "status": { "status": 503 } })), 0);
        assert_eq!(total(json!({ "status": { "status": null } })), 0);
        // a status's row whole: with its code, and with none (none here had none)
        assert_eq!(
            total(json!({ "status": { "status": 503, "code": "SlowDown", "bare": true } })),
            1
        );
        assert_eq!(
            total(json!({ "status": { "status": 500, "code": "InternalError", "bare": true } })),
            6
        );
        // the bucket its upper edge names (500 ms to 1 s), and the last for none
        assert_eq!(total(json!({ "latency": [500.0, 1000.0] })), 30);
        assert_eq!(total(json!({ "latency": [2.0, 5.0] })), 270);
        assert_eq!(total(json!({ "latency": [10000.0, null] })), 0);
        // a prefix as the run's prefixes count it, and one of a stretch's that is no row of them
        let rows: Vec<&str> = a
            .profile
            .prefixes
            .iter()
            .map(|p| p.prefix.as_str())
            .collect();
        assert!(rows.contains(&"b/logs/"), "{rows:?}");
        assert_eq!(total(json!({ "prefix": "b/logs/" })), 100);
        assert_eq!(total(json!({ "prefix": "b/data/" })), 200);
        assert_eq!(total(json!({ "prefix": "b/nowhere/" })), 0);
        // with the rest of what narrows
        assert_eq!(
            total(json!({ "prefix": "b/logs/", "latency": [500.0, 1000.0] })),
            10
        );
        assert_eq!(
            total(json!({ "prefix": "b/logs/", "kind": "PutObject" })),
            15
        );
    }

    #[test]
    fn a_finding_lists_some_of_its_operations_and_counts_them_all() {
        // one key read 600 times: a finding about 600 operations
        let mut s = run(600);
        for r in &mut s.records {
            r.key = Some("conf.json".into());
            r.method = "GET".into();
            r.kind = "GetObject".into();
            r.status = Some(200);
        }
        let a = Analysis::of(&s, &RequestPrices::default());
        let v = a.view("p", &s.header);
        let hot = v["observations"]
            .as_array()
            .unwrap()
            .iter()
            .position(|o| o["phrases"][0]["key"] == "obs.hot")
            .expect("a hot key");
        let o = &v["observations"][hot];
        assert_eq!(o["operations"].as_array().unwrap().len(), FINDING_EPISODES);
        assert_eq!(o["operationsTotal"], 600);
        assert_eq!(o["firstStart"], json!(a.episodes[0].start));
        assert_eq!(a.finding_episodes(hot, 598, 10), [598, 599]);
        let q: Query = serde_json::from_value(json!({ "finding": hot, "offset": 590 })).unwrap();
        assert_eq!(a.page(&q)["rows"].as_array().unwrap().len(), 10);
    }
}
