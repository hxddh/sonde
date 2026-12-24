//! The whole of a run's time, from its program's start to its exit, by what
//! the program was doing: what no request says.
//!
//! - [`Whole`]: each moment is one [`State`]; their times add up to the
//!   run's, and what nothing tells is said not known.
//! - [`Lane`]: the same of each of the program's processes.
//! - [`Paths`]: every way through the program that led to a request, from
//!   its entry to the line that sent it, with what went by it.
//! - [`Step`]s: two runs side by side, state by state and operation by
//!   operation, their differences adding up to the runs'.
//!
//! A moment with a request in flight is the store's, whatever else ran; else
//! it is computing when any process of the program computed, else what its
//! main process was doing (docs/dev/run-format.md, `doing`).

use std::collections::{BTreeMap, HashMap};

use reqlog::Record;
use serde::{Deserialize, Serialize};
use sonde_proxy::callers::FRAMES;

use crate::depth::{DERIVED, MEASURED};
use crate::episode::{Episode, RecordsById};
use crate::phrase::{Phrase, p};
use crate::profile::{end_us, start_us};
use crate::vitals::{Doing, Process, Span, Vitals};
use crate::why::Kind;

/// What a moment of the run went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Before the program's first line: its interpreter.
    Starting,
    Loading,
    Computing,
    /// A request in flight.
    Store,
    Threads,
    Sleeping,
    Children,
    Network,
    /// Not computing, and nothing says what for.
    Waiting,
    /// After its last line, until it exited.
    Ending,
    /// Not looked at.
    Unknown,
}

use State::*;

impl State {
    const ALL: [State; 11] = [
        Starting, Loading, Computing, Store, Threads, Sleeping, Children, Network, Waiting, Ending,
        Unknown,
    ];

    fn of(d: Doing) -> State {
        match d {
            Doing::Unsaid => Waiting,
            Doing::Computing => Computing,
            Doing::Loading => Loading,
            Doing::Sleeping => Sleeping,
            Doing::Threads => Threads,
            Doing::Network => Network,
            Doing::Children => Children,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Starting => "starting",
            Loading => "loading",
            Computing => "computing",
            Store => "store",
            Threads => "threads",
            Sleeping => "sleeping",
            Children => "children",
            Network => "network",
            Waiting => "waiting",
            Ending => "ending",
            Unknown => "unknown",
        }
    }

    /// What most of the run went to.
    fn most(self) -> &'static str {
        match self {
            Starting => "whole.most.starting",
            Loading => "whole.most.loading",
            Computing => "whole.most.computing",
            Store => "whole.most.store",
            Threads => "whole.most.threads",
            Sleeping => "whole.most.sleeping",
            Children => "whole.most.children",
            Network => "whole.most.network",
            Waiting => "whole.most.waiting",
            Ending => "whole.most.ending",
            Unknown => "whole.most.unknown",
        }
    }

    /// A stretch with nothing done.
    fn quietly(self) -> &'static str {
        match self {
            Threads => "whole.quiet.threads",
            Sleeping => "whole.quiet.sleeping",
            Children => "whole.quiet.children",
            Network => "whole.quiet.network",
            Ending => "whole.quiet.ending",
            _ => "whole.quiet.waiting",
        }
    }

    /// Its name, said.
    fn said(self) -> &'static str {
        match self {
            Starting => "whole.state.starting",
            Loading => "whole.state.loading",
            Computing => "whole.state.computing",
            Store => "whole.state.store",
            Threads => "whole.state.threads",
            Sleeping => "whole.state.sleeping",
            Children => "whole.state.children",
            Network => "whole.state.network",
            Waiting => "whole.state.waiting",
            Ending => "whole.state.ending",
            Unknown => "whole.state.unknown",
        }
    }

    /// Its name in English.
    pub fn text(self) -> String {
        p(self.said(), &[]).en()
    }

    /// The program gets nothing done in it, and no request of its is out.
    fn idle(self) -> bool {
        matches!(
            self,
            Threads | Sleeping | Children | Network | Waiting | Ending
        )
    }
}

/// The slices of the strip and the lanes: [`crate::why::Timeline`]'s.
const SLICES: usize = crate::why::SLICES;
/// The lines named of a state, the processes shown, and the least a quiet
/// stretch is said of: this long, and this part of the run.
const LINES: usize = 3;
const LANES: usize = 8;
const QUIET_US: i64 = 1_000_000;
const QUIET_PART: i64 = 10;

fn ms(us: i64) -> f64 {
    (us as f64 / 100.0).round() / 10.0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Whole {
    /// The program's start, from the first request (0 or before it).
    pub from_ms: f64,
    pub ms: f64,
    /// Its time by state, in the order of [`State`]: they add up to `ms`.
    pub parts: Vec<Part>,
    /// The state each slice of the run went to the most, as [`State`]'s
    /// place among `states`.
    pub strip: Vec<u8>,
    pub states: Vec<State>,
    /// Its processes, the one that began it first: none of a program sonde
    /// did not look into.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub processes: Vec<Lane>,
    /// The processes past those.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_processes: usize,
    /// The longest stretch in which the program got nothing done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet: Option<Quiet>,
    pub basis: &'static str,
    /// What it went to, in a sentence.
    pub phrases: Vec<Phrase>,
    pub text: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub state: State,
    pub ms: f64,
    /// Of the run, 0 to 1.
    pub share: f64,
    /// The lines it was at the longest in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Place>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Place {
    pub place: String,
    pub ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lane {
    pub pid: u32,
    pub from_ms: f64,
    pub to_ms: f64,
    pub requests: usize,
    pub computing_ms: f64,
    /// The time a request of its was in flight.
    pub store_ms: f64,
    /// Its state in each slice of the run (as [`Whole::strip`]; `unknown`
    /// where it had not begun or had ended).
    pub strip: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quiet {
    pub state: State,
    /// From the first request, as [`Whole::from_ms`].
    pub from_ms: f64,
    pub ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// A stretch (µs of the epoch) of one state, and the path of the line it
/// was at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stretch<'a> {
    from: i64,
    to: i64,
    state: State,
    path: Option<&'a str>,
    /// Inside a package's call ([`crate::vitals`]'s ` via `).
    via: bool,
}

/// The process that began it all: the first looked at.
fn main_of(v: &Vitals) -> Option<(u32, i64)> {
    v.processes
        .iter()
        .filter_map(|(k, p)| Some((p.spans.first()?.from, *k)))
        .min()
        .map(|x| x.1)
}

/// A package's work at one path, µs, in the gaps between requests: how
/// many gaps it had some in, the most in one, and the one it is in.
#[derive(Debug, Clone, Copy, Default)]
struct Beside {
    us: i64,
    gaps: i64,
    most: i64,
    now: i64,
    end: i64,
}

impl Beside {
    fn add(&mut self, from: i64, to: i64) {
        if self.gaps == 0 || from != self.end {
            self.gaps += 1;
            self.now = 0;
        }
        self.us += to - from;
        self.now += to - from;
        self.most = self.most.max(self.now);
        self.end = to;
    }

    /// Without what was done once: the longest gap (the first call making
    /// its client, loading what it needs) counted as the others are.
    fn each_time(&self) -> i64 {
        match self.gaps {
            0..4 => self.us,
            n => self.us - (self.most - (self.us - self.most) / (n - 1)).max(0),
        }
    }
}

/// The run walked once, each of its moments told: what everything here is
/// made of. (A run has a million gaps: none is held.)
pub(crate) struct Walked<'a> {
    from: i64,
    to: i64,
    strip: Strip,
    /// Each state's time, and when it was first and last.
    time: BTreeMap<State, (i64, i64, i64)>,
    /// The time at each path, by state, but the store's.
    at: HashMap<(&'a str, State), i64>,
    /// [`Walked::work`]'s, by path.
    via: HashMap<&'a str, Beside>,
    quiet: Option<(i64, i64, Stretch<'a>)>,
    quiet_now: Option<(i64, i64, Stretch<'a>)>,
    /// The stretch not yet counted: it may go on.
    last: Option<Stretch<'a>>,
}

impl<'a> Walked<'a> {
    fn push(&mut self, s: Stretch<'a>) {
        if s.to <= s.from {
            return;
        }
        match &mut self.last {
            Some(l) if l.to == s.from && (l.state, l.path, l.via) == (s.state, s.path, s.via) => {
                l.to = s.to;
            }
            _ => {
                if let Some(l) = self.last.replace(s) {
                    self.count(l);
                }
            }
        }
    }

    fn count(&mut self, s: Stretch<'a>) {
        let took = s.to - s.from;
        self.strip.add(s.from, s.to, s.state);
        let t = self.time.entry(s.state).or_insert((0, s.from, s.to));
        *t = (t.0 + took, t.1, s.to);
        if let Some(path) = s.path {
            *self.at.entry((path, s.state)).or_default() += took;
            if s.via && matches!(s.state, Computing | Network | Waiting) {
                self.via.entry(path).or_default().add(s.from, s.to);
            }
        }
        // one state after another with nothing done is one stretch, said by
        // the longest of them
        self.quiet_now = match (s.state.idle(), self.quiet_now) {
            (false, _) => None,
            (true, None) => Some((s.from, s.to, s)),
            (true, Some((from, _, long))) => {
                let longer = took > long.to - long.from;
                Some((from, s.to, if longer { s } else { long }))
            }
        };
        if let Some(r) = self.quiet_now
            && self.quiet.is_none_or(|b| r.1 - r.0 > b.1 - b.0)
        {
            self.quiet = Some(r);
        }
    }

    /// The run from `from` to `to`, `gaps` the time in it with no request
    /// in flight.
    pub fn of(gaps: &[(i64, i64)], vitals: &'a Vitals, from: i64, to: i64) -> Walked<'a> {
        let mut out = Walked {
            from,
            to,
            strip: Strip::new(from, to),
            time: BTreeMap::new(),
            at: HashMap::new(),
            via: HashMap::new(),
            quiet: None,
            quiet_now: None,
            last: None,
        };
        let plain = |from, to, state| Stretch {
            from,
            to,
            state,
            path: None,
            via: false,
        };
        // what each process did, as it changed
        let of: Vec<(&Process, bool)> = {
            let main = main_of(vitals);
            let looked = vitals.processes.iter().filter(|(_, p)| !p.spans.is_empty());
            looked.map(|(k, p)| (p, Some(*k) == main)).collect()
        };
        let mut changes: Vec<(i64, u32, u32)> = Vec::new();
        for (i, (p, _)) in of.iter().enumerate() {
            for (j, s) in p.spans.iter().enumerate() {
                changes.push((s.from, i as u32, j as u32));
            }
            // (past its last look it is no more)
            let end = p.spans.last().map_or(0, |s| s.to);
            changes.push((end, i as u32, u32::MAX));
        }
        changes.sort_unstable();
        let looked = changes.first().zip(changes.last()).map(|(a, b)| (a.0, b.0));
        let says = vitals.says_doing();
        let usage = match says {
            false => by_usage(vitals),
            true => Vec::new(),
        };
        let last_sent = gaps.last().filter(|g| g.1 >= to).map_or(to, |g| g.0);
        let mut now: Vec<Option<&'a Span>> = vec![None; of.len()];
        let (mut c, mut u, mut at) = (0, 0, from);
        for &(a, b) in gaps.iter().chain(std::iter::once(&(to, to))) {
            out.push(plain(at, a, Store));
            let mut t = a;
            loop {
                while c < changes.len() && changes[c].0 <= t {
                    let (_, i, j) = changes[c];
                    now[i as usize] = of[i as usize].0.spans.get(j as usize);
                    c += 1;
                }
                if t >= b {
                    break;
                }
                let mut next = changes.get(c).map_or(b, |x| x.0.min(b));
                let mut used = || {
                    while u < usage.len() && usage[u].0 <= t {
                        u += 1;
                    }
                    let (end, state) = usage.get(u).copied().unwrap_or((next, Unknown));
                    next = next.min(end);
                    state
                };
                let s = match (told(&now, &of), looked) {
                    (Some((i, s)), _) => {
                        let state = if says { State::of(s.doing) } else { used() };
                        Stretch {
                            from: t,
                            to: next,
                            state,
                            path: of[i].0.path_of(s),
                            via: of[i].0.in_package(s),
                        }
                    }
                    (None, Some((first, _))) if t < first => plain(t, next, Starting),
                    (None, Some((_, last))) if t >= last && t >= last_sent => {
                        plain(t, next, Ending)
                    }
                    (None, Some(_)) => plain(t, next, Unknown),
                    (None, None) => {
                        let state = used();
                        plain(t, next, state)
                    }
                };
                out.push(s);
                t = next;
            }
            at = b;
        }
        if let Some(l) = out.last.take() {
            out.count(l);
        }
        out
    }

    /// How long the program worked rather than waited, in µs: computing,
    /// and what it takes to start, load its modules and exit.
    pub fn worked(&self) -> i64 {
        let of = [Computing, Loading, Starting, Ending];
        of.iter()
            .filter_map(|s| self.time.get(s))
            .map(|t| t.0)
            .sum()
    }

    /// What the program's packages did in the gaps, by the line that called
    /// them, in µs: signing, sending, reading answers, a table's log taken
    /// in. It goes with a line's requests when they do, but for what was
    /// done once ([`Beside::each_time`]).
    pub fn work(&self) -> HashMap<&'a str, i64> {
        let mut of: HashMap<&str, i64> = HashMap::new();
        for (path, work) in &self.via {
            *of.entry(inner(path)).or_default() += work.each_time();
        }
        of
    }
}

/// Which process says what the run did: one computing (the main one
/// first), one loading, else the main one, else any.
fn told<'a>(now: &[Option<&'a Span>], of: &[(&Process, bool)]) -> Option<(usize, &'a Span)> {
    let rank = |i: usize, s: &Span| {
        let does = match s.doing {
            Doing::Computing => 0,
            Doing::Loading => 1,
            _ => 2,
        };
        (does, !of[i].1, i)
    };
    now.iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, (*s)?)))
        .min_by_key(|(i, s)| rank(*i, s))
}

/// Where no process was looked into: computing where the program used half
/// a processor or more, up to when each reading was taken. (A clock of a
/// hundred ticks a second is read over a quarter of one.)
fn by_usage(vitals: &Vitals) -> Vec<(i64, State)> {
    const OVER: i64 = 250_000;
    let u = &vitals.usage;
    let mut read = Vec::new();
    let Some(mut a) = u.first() else {
        return read;
    };
    for (i, b) in u.iter().enumerate().skip(1) {
        if b[0] - a[0] >= OVER || i + 1 == u.len() {
            let busy = (b[1] - a[1]) * 2 >= b[0] - a[0];
            read.push((b[0], if busy { Computing } else { Waiting }));
            a = b;
        }
    }
    read
}

/// The slices of a time, and which of [`State::ALL`] each went to the most.
struct Strip {
    from: i64,
    slice: f64,
    of: Vec<[i64; State::ALL.len()]>,
}

impl Strip {
    fn new(from: i64, to: i64) -> Strip {
        Strip {
            from,
            slice: ((to - from) as f64 / SLICES as f64).max(1.0),
            of: vec![Default::default(); SLICES],
        }
    }

    fn add(&mut self, a: i64, b: i64, state: State) {
        let at = |us: i64| (((us - self.from).max(0) as f64 / self.slice) as usize).min(SLICES - 1);
        let (from, slice) = (self.from, self.slice);
        let edge = |i: usize| from + (i as f64 * slice) as i64;
        let (first, last) = (at(a), at(b));
        for (s, of) in self.of[first..=last].iter_mut().enumerate() {
            let s = first + s;
            let end = if s + 1 == SLICES { b } else { edge(s + 1) };
            of[state as usize] += (b.min(end) - a.max(edge(s))).max(0);
        }
    }

    fn most(&self) -> Vec<u8> {
        self.of
            .iter()
            .map(|s| {
                let most = (0..s.len()).max_by_key(|i| (s[*i], s.len() - i));
                most.filter(|i| s[*i] > 0).unwrap_or(Unknown as usize) as u8
            })
            .collect()
    }
}

/// The innermost frame of a path.
fn inner(path: &str) -> &str {
    path.split(FRAMES).next().unwrap_or(path)
}

pub(crate) fn whole(
    records: &[Record],
    walked: &Walked,
    vitals: &Vitals,
    start: i64,
) -> Option<Whole> {
    let (from, to) = (walked.from, walked.to);
    if to <= from {
        return None;
    }
    let mut at_line: HashMap<State, HashMap<&str, i64>> = HashMap::new();
    for ((path, state), us) in &walked.at {
        let of = at_line.entry(*state).or_default();
        *of.entry(inner(path)).or_default() += us;
    }
    // the store's time by the line that waited for it
    let mut asked: HashMap<usize, Option<String>> = HashMap::new();
    let mut waited: HashMap<String, i64> = HashMap::new();
    for r in records {
        if asked.len() > 4096 {
            asked.clear();
        }
        let set = lists_of(r);
        let place = asked
            .entry(set)
            .or_insert_with(|| sonde_proxy::callers::caller(r));
        if let Some(place) = place {
            match waited.get_mut(place) {
                Some(t) => *t += r.latency_us(),
                None => {
                    waited.insert(place.clone(), r.latency_us());
                }
            }
        }
    }
    let total = to - from;
    let parts: Vec<Part> = walked
        .time
        .iter()
        .map(|(&state, &(us, ..))| {
            let at = at_line.remove(&state).unwrap_or_default();
            let mut lines: Vec<(&str, i64)> = at.into_iter().collect();
            if state == Store {
                // (requests at once: their share of the time one was in flight)
                let all: i64 = waited.values().sum::<i64>().max(1);
                lines = waited
                    .iter()
                    .map(|(l, t)| (l.as_str(), (*t as i128 * us as i128 / all as i128) as i64))
                    .collect();
            }
            lines.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            lines.truncate(LINES);
            Part {
                state,
                ms: ms(us),
                share: (us as f64 / total as f64 * 1e4).round() / 1e4,
                lines: lines
                    .into_iter()
                    .filter(|l| l.1 > 0)
                    .map(|(l, t)| Place {
                        place: l.to_string(),
                        ms: ms(t),
                    })
                    .collect(),
            }
        })
        .collect();
    let (processes, more_processes) = lanes(records, vitals, (from, start, to));
    let phrases = said(&parts);
    Some(Whole {
        from_ms: ms(from - start),
        ms: ms(total),
        strip: walked.strip.most(),
        states: State::ALL.to_vec(),
        processes,
        more_processes,
        quiet: walked.quiet.and_then(|q| quiet(q, start, total)),
        basis: match parts.iter().any(|p| p.state != Store && p.state != Unknown) {
            true => DERIVED,
            false => MEASURED,
        },
        text: crate::phrase::en(&phrases),
        phrases,
        parts,
    })
}

/// "waiting for the store 62% (1.2 s, most at etl.py:42 load), then computing 21%".
fn said(parts: &[Part]) -> Vec<Phrase> {
    let mut by: Vec<&Part> = parts.iter().filter(|p| p.state != Unknown).collect();
    by.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    let pct = |p: &Part| ((p.share * 100.0).round() as usize).to_string();
    let Some(first) = by.first() else {
        return Vec::new();
    };
    let mut out = vec![p(
        first.state.most(),
        &[("pct", pct(first)), ("time", sonde_fmt::duration(first.ms))],
    )];
    if let Some(l) = first.lines.first().filter(|l| l.ms * 2.0 >= first.ms) {
        out.push(p("whole.at", &[("place", l.place.clone())]));
    }
    if let Some(next) = by.get(1).filter(|p| p.share >= 0.1) {
        out.push(p("whole.then", &[]));
        out.push(p(
            next.state.most(),
            &[("pct", pct(next)), ("time", sonde_fmt::duration(next.ms))],
        ));
    }
    out
}

fn quiet((from, to, s): (i64, i64, Stretch), start: i64, total: i64) -> Option<Quiet> {
    if to - from < QUIET_US || (to - from) * QUIET_PART < total {
        return None;
    }
    let place = s.path.map(|p| inner(p).to_string());
    let mut phrases = vec![p(
        s.state.quietly(),
        &[("time", sonde_fmt::duration((to - from) as f64 / 1000.0))],
    )];
    if let Some(l) = &place {
        phrases.push(p("whole.at", &[("place", l.clone())]));
    }
    Some(Quiet {
        state: s.state,
        from_ms: ms(from - start),
        ms: ms(to - from),
        place,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

fn lists_of(r: &Record) -> usize {
    r.lists
        .as_ref()
        .map_or(0, |l| std::sync::Arc::as_ptr(l) as usize)
}

fn lanes(
    records: &[Record],
    vitals: &Vitals,
    (from, start, to): (i64, i64, i64),
) -> (Vec<Lane>, usize) {
    // (a process looked at again after a fork is one)
    let mut of: BTreeMap<u32, Vec<&Process>> = BTreeMap::new();
    for ((pid, _), p) in &vitals.processes {
        if !p.spans.is_empty() {
            of.entry(*pid).or_default().push(p);
        }
    }
    if of.is_empty() {
        return Default::default();
    }
    let alone = (of.len() == 1).then(|| of.keys().next().copied()).flatten();
    let mut sent: HashMap<u32, Vec<(i64, i64)>> = HashMap::new();
    let mut asked: HashMap<usize, Option<u32>> = HashMap::new();
    for r in records {
        if asked.len() > 4096 {
            asked.clear();
        }
        let pid = *asked
            .entry(lists_of(r))
            .or_insert_with(|| sonde_proxy::callers::pid(r));
        if let Some(pid) = alone.or(pid) {
            sent.entry(pid)
                .or_default()
                .push((start_us(r), end_us(r).max(start_us(r))));
        }
    }
    let first = main_of(vitals).map(|k| k.0);
    let mut lanes: Vec<(i64, Lane)> = of
        .into_iter()
        .map(|(pid, ps)| {
            let mut strip = Strip::new(from, to);
            let mut flights = sent.remove(&pid).unwrap_or_default();
            let requests = flights.len();
            flights.sort_unstable();
            flights.dedup_by(|b, a| {
                let meets = b.0 <= a.1;
                if meets {
                    a.1 = a.1.max(b.1);
                }
                meets
            });
            let store: i64 = flights.iter().map(|(a, b)| b - a).sum();
            for (a, b) in &flights {
                strip.add(*a, *b, Store);
            }
            let (mut computing, mut f) = (0, 0);
            let (mut begin, mut end) = (i64::MAX, i64::MIN);
            for p in ps {
                for (i, s) in p.spans.iter().enumerate() {
                    let b = p.spans.get(i + 1).map_or(s.to, |n| n.from);
                    let state = State::of(s.doing);
                    (begin, end) = (begin.min(s.from), end.max(b));
                    if state == Computing {
                        computing += b - s.from;
                        strip.add(s.from, b, state);
                        continue;
                    }
                    // (what it waited for with a request out is the store)
                    while f < flights.len() && flights[f].1 <= s.from {
                        f += 1;
                    }
                    let mut t = s.from;
                    for (x, y) in flights[f..].iter().take_while(|(x, _)| *x < b) {
                        strip.add(t, (*x).max(t), state);
                        t = (*y).max(t);
                    }
                    strip.add(t.min(b), b, state);
                }
            }
            let lane = Lane {
                pid,
                from_ms: ms(begin - start),
                to_ms: ms(end - start),
                requests,
                computing_ms: ms(computing),
                store_ms: ms(store),
                strip: strip.most(),
            };
            (if first == Some(pid) { 0 } else { begin }, lane)
        })
        .collect();
    // the busiest are shown, in the order they began
    let more = lanes.len().saturating_sub(LANES);
    if more > 0 {
        lanes.sort_by_key(|(at, l)| {
            let busy = (l.computing_ms + l.store_ms) as i64;
            (*at != 0, std::cmp::Reverse(busy))
        });
        lanes.truncate(LANES);
    }
    lanes.sort_by_key(|l| (l.0, l.1.pid));
    (lanes.into_iter().map(|l| l.1).collect(), more)
}

// --- the ways through the program ---

/// The nodes of a run's paths that are said, at most.
const NODES: usize = 200;

/// The program's frames that led to its requests, as a tree from its entry:
/// each node after its parent, a node's children the heaviest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paths {
    pub nodes: Vec<Node>,
    /// Requests whose caller nothing said.
    pub unnamed: usize,
    /// The nodes left out, each a small part of its parent.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

impl Paths {
    /// The `n` heaviest of its nodes (a node's caller weighs as much as it
    /// at least, and comes first), the rest counted in `more`.
    pub fn heaviest(mut self, n: usize) -> Paths {
        let mut by: Vec<usize> = (0..self.nodes.len()).collect();
        let weighs = |i: &usize| self.nodes[*i].store_ms + self.nodes[*i].own_ms;
        by.sort_by(|a, b| weighs(b).total_cmp(&weighs(a)).then(a.cmp(b)));
        by.truncate(n);
        by.sort_unstable();
        self.more += self.nodes.len() - by.len();
        let place = |old: i32| match usize::try_from(old).map(|o| by.binary_search(&o)) {
            Ok(Ok(new)) => new as i32,
            _ => -1,
        };
        self.nodes = by
            .iter()
            .map(|i| Node {
                parent: place(self.nodes[*i].parent),
                ..self.nodes[*i].clone()
            })
            .collect();
        self
    }
}

/// A frame reached by one way; its figures are its own and those of all it
/// led to.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub place: String,
    /// Its caller's place among the nodes (-1: an entry).
    pub parent: i32,
    pub requests: usize,
    pub failed: usize,
    pub bytes: u64,
    pub cost: f64,
    /// Its requests' part of the time one was in flight …
    pub store_ms: f64,
    /// … and the program's own there, with none.
    pub own_ms: f64,
}

pub(crate) fn paths(
    records: &[Record],
    waits: &[f64],
    prices: &crate::profile::RequestPrices,
    walked: &Walked,
) -> Option<Paths> {
    #[derive(Default)]
    struct Of {
        place: String,
        parent: i32,
        requests: usize,
        failed: usize,
        bytes: u64,
        cost: f64,
        store: f64,
        own: f64,
    }
    #[derive(Default)]
    struct Tree {
        nodes: Vec<Of>,
        find: HashMap<(i32, String), i32>,
    }
    impl Tree {
        fn at(&mut self, frames: &[&str]) -> i32 {
            let mut parent = -1;
            for f in frames.iter().rev() {
                // (a comprehension's frame says nothing its line does not)
                let key = (parent, f.to_string());
                parent = *self.find.entry(key).or_insert_with(|| {
                    self.nodes.push(Of {
                        place: f.to_string(),
                        parent,
                        ..Default::default()
                    });
                    self.nodes.len() as i32 - 1
                });
            }
            parent
        }
    }
    let mut tree = Tree::default();
    let mut unnamed = 0;
    let mut asked: HashMap<usize, i32> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        if asked.len() > 4096 {
            asked.clear();
        }
        let at = *asked.entry(lists_of(r)).or_insert_with(|| {
            let way = sonde_proxy::callers::path(r);
            let way: Vec<&str> = way.iter().map(String::as_str).collect();
            tree.at(&way)
        });
        let Some(n) = usize::try_from(at).ok().and_then(|i| tree.nodes.get_mut(i)) else {
            unnamed += 1;
            continue;
        };
        n.requests += 1;
        n.failed += usize::from(crate::summary::is_failure(r));
        n.bytes += r.request_bytes.get().unwrap_or(0) + r.response_bytes.get().unwrap_or(0);
        n.cost += crate::profile::price(r, prices);
        n.store += waits.get(i).copied().unwrap_or(0.0);
    }
    if unnamed == records.len() {
        return None;
    }
    let mut own: HashMap<&str, i64> = HashMap::new();
    for ((path, _), us) in &walked.at {
        *own.entry(path).or_default() += us;
    }
    for (path, us) in own {
        let way: Vec<&str> = path.split(FRAMES).collect();
        let at = tree.at(&way);
        if let Some(n) = usize::try_from(at).ok().and_then(|i| tree.nodes.get_mut(i)) {
            n.own += us as f64 / 1000.0;
        }
    }
    // each to its caller: a node is made after its parent
    for i in (0..tree.nodes.len()).rev() {
        let n = &tree.nodes[i];
        let (at, a, b, c, d, e, f) = (
            n.parent, n.requests, n.failed, n.bytes, n.cost, n.store, n.own,
        );
        if at >= 0 {
            let p = &mut tree.nodes[at as usize];
            p.requests += a;
            p.failed += b;
            p.bytes += c;
            p.cost += d;
            p.store += e;
            p.own += f;
        }
    }
    let mut under: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    for (i, n) in tree.nodes.iter().enumerate() {
        under.entry(n.parent).or_default().push(i);
    }
    let all: f64 = under.get(&-1).map_or(0.0, |r| {
        r.iter()
            .map(|i| tree.nodes[*i].store + tree.nodes[*i].own)
            .sum()
    });
    let weighs = |n: &Of| {
        let time = (n.store + n.own) / all.max(1e-9);
        time.max(n.requests as f64 / records.len() as f64)
    };
    // the heaviest are kept: a node weighs no more than its caller
    let mut kept: Vec<usize> = (0..tree.nodes.len()).collect();
    kept.sort_by(|a, b| {
        weighs(&tree.nodes[*b])
            .total_cmp(&weighs(&tree.nodes[*a]))
            .then(a.cmp(b))
    });
    kept.retain(|i| weighs(&tree.nodes[*i]) >= 0.001);
    kept.truncate(NODES);
    let kept: std::collections::HashSet<usize> = kept.into_iter().collect();
    let more = tree.nodes.len() - kept.len();
    let mut nodes: Vec<Node> = Vec::with_capacity(kept.len());
    let mut stack: Vec<(usize, i32)> = Vec::new();
    let heaviest_last = |mut of: Vec<usize>| {
        of.retain(|i| kept.contains(i));
        of.sort_by(|a, b| {
            let (x, y) = (&tree.nodes[*a], &tree.nodes[*b]);
            weighs(x).total_cmp(&weighs(y)).then(y.place.cmp(&x.place))
        });
        of
    };
    let roots = heaviest_last(under.get(&-1).cloned().unwrap_or_default());
    stack.extend(roots.into_iter().map(|i| (i, -1)));
    let tenth = |v: f64| (v * 10.0).round() / 10.0;
    while let Some((i, parent)) = stack.pop() {
        let n = &tree.nodes[i];
        let at = nodes.len() as i32;
        nodes.push(Node {
            place: n.place.clone(),
            parent,
            requests: n.requests,
            failed: n.failed,
            bytes: n.bytes,
            cost: (n.cost * 1e9).round() / 1e9,
            store_ms: tenth(n.store),
            own_ms: tenth(n.own),
        });
        let next = heaviest_last(under.get(&(i as i32)).cloned().unwrap_or_default());
        stack.extend(next.into_iter().map(|c| (c, at)));
    }
    let phrases = paths_said(&nodes, records.len());
    Some(Paths {
        nodes,
        unnamed,
        more,
        basis: DERIVED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

/// Which caller most requests come from, where a line that sends them is
/// reached from more than one: "etl.py:9 fetch sent 128 requests: 64 of them for etl.py:20 orders".
fn paths_said(nodes: &[Node], total: usize) -> Vec<Phrase> {
    // the lines that send, by all their ways
    let mut led = vec![0usize; nodes.len()];
    for n in nodes {
        if n.parent >= 0 {
            led[n.parent as usize] += n.requests;
        }
    }
    let mut sends: HashMap<&str, (usize, BTreeMap<&str, usize>)> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let own = n.requests.saturating_sub(led[i]);
        if own == 0 {
            continue;
        }
        let s = sends.entry(&n.place).or_default();
        s.0 += own;
        // the first caller out that is not the same on every way is told below
        let mut at = n.parent;
        while at >= 0 {
            *s.1.entry(&nodes[at as usize].place).or_default() += own;
            at = nodes[at as usize].parent;
        }
    }
    let mut by: Vec<_> = sends.into_iter().collect();
    by.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(b.0)));
    let Some((place, (n, callers))) = by.first() else {
        return Vec::new();
    };
    let mut out = vec![p(
        "paths.most",
        &[
            ("place", place.to_string()),
            ("n", n.to_string()),
            ("of", total.to_string()),
        ],
    )];
    let of = callers.iter().filter(|(_, m)| **m < *n);
    if let Some((caller, m)) = of.max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) {
        out.push(p(
            "paths.for",
            &[("n", m.to_string()), ("place", caller.to_string())],
        ));
    }
    out
}

// --- two runs side by side ---

/// One thing a run's time went to, kept to be compared with another run's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Went {
    /// A [`State`]'s name, or a kind of operation's (`commits`, `GetObject`).
    pub kind: String,
    /// What the operations are on; none of a state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    pub ms: f64,
    #[serde(default)]
    pub requests: usize,
    #[serde(default)]
    pub count: usize,
    /// When the first began and the last ended, from the program's start.
    pub from_ms: f64,
    pub to_ms: f64,
}

/// What a run's time went to: its states but the store's, and its store's
/// time by kind of operation (the rest of them as `other`).
pub(crate) fn went(
    walked: &Walked,
    records: &[Record],
    waits: &[f64],
    (kinds, kind_of): (&[Kind], &[i32]),
    episodes: &[Episode],
    by_id: &RecordsById,
) -> Vec<Went> {
    let from = walked.from;
    let mut out: Vec<Went> = walked
        .time
        .iter()
        .filter(|(s, _)| **s != Store)
        .map(|(state, (us, a, b))| Went {
            kind: state.name().into(),
            on: None,
            ms: ms(*us),
            requests: 0,
            count: 0,
            from_ms: ms(a - from),
            to_ms: ms(b - from),
        })
        .collect();
    let mut of: BTreeMap<i32, (f64, i64, i64, usize, usize)> = BTreeMap::new();
    for (e, k) in episodes.iter().zip(kind_of) {
        let o = of.entry(*k).or_insert((0.0, i64::MAX, i64::MIN, 0, 0));
        o.4 += 1;
        for i in e.records.iter().filter_map(|id| by_id.place(id)) {
            let r = &records[i];
            o.0 += waits.get(i).copied().unwrap_or(0.0);
            o.1 = o.1.min(start_us(r));
            o.2 = o.2.max(end_us(r));
            o.3 += 1;
        }
    }
    for (k, (waited, a, b, requests, count)) in of {
        let kind = usize::try_from(k).ok().and_then(|k| kinds.get(k));
        out.push(Went {
            kind: kind.map_or("other", |k| &k.kind).into(),
            on: Some(kind.map_or("", |k| &k.on).into()),
            ms: (waited * 10.0).round() / 10.0,
            requests,
            count: kind.map_or(count, |k| k.count),
            from_ms: ms(a.min(b) - from),
            to_ms: ms(b - from),
        });
    }
    out
}

/// One thing of two runs: what each spent on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    pub before: Option<Went>,
    pub after: Option<Went>,
    /// What it moved by, after less before.
    pub ms: f64,
    /// `faster`, `slower`, `same`, `new` or `gone`.
    pub moved: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// A step that moved by less than this, or this part of itself, is the same.
const SAME_MS: f64 = 1.0;
const SAME_PART: f64 = 0.1;

/// Two runs step by step, what moved the most first.
pub fn steps(before: &[Went], after: &[Went]) -> Vec<Step> {
    type Key<'a> = (&'a str, Option<&'a str>);
    fn key(w: &Went) -> Key<'_> {
        (&w.kind, w.on.as_deref())
    }
    let mut of: BTreeMap<Key, (Option<&Went>, Option<&Went>)> = BTreeMap::new();
    for w in before {
        of.entry(key(w)).or_default().0 = Some(w);
    }
    for w in after {
        of.entry(key(w)).or_default().1 = Some(w);
    }
    let mut out: Vec<Step> = of
        .into_iter()
        .map(|((kind, on), (a, b))| {
            let (x, y) = (a.map_or(0.0, |w| w.ms), b.map_or(0.0, |w| w.ms));
            let by = y - x;
            let moved = match (a, b) {
                (None, _) => "new",
                (_, None) => "gone",
                _ if by.abs() < SAME_MS.max(x.max(y) * SAME_PART) => "same",
                _ if by < 0.0 => "faster",
                _ => "slower",
            };
            let n = b.or(a).map_or(0, |w| w.count);
            let phrases = match on {
                None => {
                    let state = State::ALL.into_iter().find(|s| s.name() == kind);
                    vec![p(state.unwrap_or(Unknown).said(), &[])]
                }
                Some("") if kind == "other" => vec![p("whole.other", &[])],
                Some(on) => crate::why::name_of(kind, on, n),
            };
            Step {
                kind: kind.into(),
                on: on.map(str::to_string),
                before: a.cloned(),
                after: b.cloned(),
                ms: (by * 10.0).round() / 10.0,
                moved,
                text: crate::phrase::en(&phrases),
                phrases,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.ms.abs()
            .total_cmp(&a.ms.abs())
            .then((&a.kind, &a.on).cmp(&(&b.kind, &b.on)))
    });
    out
}
