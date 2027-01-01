//! Why a run is as it is, and where it goes from here: what its requests
//! alone do not say.
//!
//! - [`Kind`]: its operations by what they are (a table's commits, its
//!   reads, the objects of a folder written), each with what one takes, how
//!   that grows from the first to the last ([`Growth`]), and what of it was
//!   read before.
//! - [`Own`]: the time no request was in flight, as computing and waiting,
//!   and the lines of the program it passed at ([`crate::vitals`]).
//! - [`AtStore`]: the run timed again on a store as far away as S3 is, when
//!   its own answers in a millisecond.
//! - [`Lane`]s: the program's lines over the run, for the one timeline that
//!   shows line, operation and request together.
//!
//! What it says rests on [`crate::depth`]'s three grounds, named by each.

use std::collections::{BTreeMap, HashMap, HashSet};

use reqlog::Record;
use serde::Serialize;
use sonde_proxy::part::{Format, part_of};

use crate::depth::{DERIVED, MEASURED, MODELLED};
use crate::episode::{Episode, RecordsById, Shape};
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};
use crate::vitals::Vitals;
use crate::whole::Walked;

/// The kinds of operation said, and the points of one's series.
pub const KINDS: usize = 12;
pub const POINTS: usize = 120;
/// The lines of the program said, and the slices of the timeline.
const LINES: usize = 8;
pub(crate) const SLICES: usize = 120;

fn tenth(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

// --- operations by what they are ---

/// Operations of one kind on one table or folder.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kind {
    /// What they are: `commits`, `reads`, or the kind of request.
    pub kind: String,
    /// What they are on (`demo/orders`).
    pub on: String,
    pub phrases: Vec<Phrase>,
    pub text: String,
    pub count: usize,
    pub requests: usize,
    /// Of one: the median, and the most.
    pub median_requests: usize,
    pub most_requests: usize,
    pub median_ms: f64,
    pub bytes_down: u64,
    pub bytes_up: u64,
    /// Requests, and bytes, to the table's own log and metadata, of a
    /// table format's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Metadata>,
    /// Requests that read what the run had read before, and their bytes.
    pub again_requests: usize,
    pub again_bytes: u64,
    /// How it grows, when each takes more than the one before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub growth: Option<Growth>,
    /// Each one's requests, bytes and time, in the order they ran (thinned
    /// to [`POINTS`]): of operations of more than one request.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<Point>,
    pub basis: &'static str,
    /// The first of them, among the run's operations.
    pub first: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Metadata {
    pub requests: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Point {
    /// Which it is, from 1.
    pub n: usize,
    pub requests: usize,
    pub bytes: u64,
    pub ms: f64,
}

/// Each operation takes more requests than the one before, near a line.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Growth {
    pub first: usize,
    pub last: usize,
    /// Requests more, each one than the one before.
    pub each: f64,
    /// What the `at`th would take, should it go on so.
    pub at: usize,
    pub then: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// The least operations a growth is read from, what the last takes over the
/// first at least, and how near a line they are (r²).
const GROWS_FROM: usize = 6;
const GROWS_BY: f64 = 1.5;
const NEAR_LINE: f64 = 0.8;

/// How the counts of `each` operation grow, when they do. The first is
/// left out: opening a table, or making it, is not what each does.
pub fn growth(each: &[usize]) -> Option<Growth> {
    let of = each.get(1..)?;
    let n = of.len();
    if n + 1 < GROWS_FROM {
        return None;
    }
    let (mx, my) = (
        (n - 1) as f64 / 2.0,
        of.iter().sum::<usize>() as f64 / n as f64,
    );
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (i, y) in of.iter().enumerate() {
        let (dx, dy) = (i as f64 - mx, *y as f64 - my);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    if syy == 0.0 {
        return None;
    }
    let (slope, near) = (sxy / sxx, sxy * sxy / (sxx * syy));
    let (start, end) = (my - slope * mx, my + slope * mx);
    // (requests are counted: a rise of a request or two is none)
    if slope <= 0.0 || near < NEAR_LINE || end < start.max(1.0) * GROWS_BY || end - start < 4.0 {
        return None;
    }
    let count = each.len();
    // ten times as many, to a round figure
    let at = [100, 1000, 10_000, 100_000]
        .into_iter()
        .find(|a| *a >= count * 3)?;
    // (modelled: two figures of it, wherever it is said)
    let then = two_figures((start + slope * (at - 2) as f64).round() as usize);
    let phrases = vec![p(
        "why.grows",
        &[
            ("first", of[0].to_string()),
            ("last", of[n - 1].to_string()),
            ("of", count.to_string()),
            ("at", at.to_string()),
            ("then", then.to_string()),
        ],
    )];
    Some(Growth {
        first: of[0],
        last: of[n - 1],
        each: tenth(slope),
        at,
        then,
        basis: MODELLED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

/// A modelled count, to two figures: 199 is 200.
fn two_figures(n: usize) -> usize {
    let mut of = 1;
    while n / of >= 100 {
        of *= 10;
    }
    (n + of / 2) / of * of
}

/// What an operation is and on what, in its requests' own names: its
/// kind, the bucket, the table or folder, and whether it is a table.
type What<'a> = (&'a str, Option<&'a str>, &'a str, bool);

fn what_of<'a>(e: &Episode, first: &'a Record, by_id: &RecordsById<'a>) -> What<'a> {
    let key = first.key.as_deref().unwrap_or("");
    let folder = &key[..key.rfind('/').map_or(0, |i| i + 1)];
    let bucket = first.bucket.as_deref();
    match e.shape {
        Shape::Step => match table_step(e, by_id) {
            Some((kind, (b, table))) => (kind, Some(b), table, true),
            None => ("steps", bucket, folder, false),
        },
        Shape::Multipart => ("uploads", bucket, folder, false),
        _ => (&first.kind, bucket, folder, false),
    }
}

/// The kind and the place of [`What`] as they are said: the folders of a
/// partition each (`day=1/`, `day=2/`) are one.
fn named(w: What, first: &Record) -> (String, String) {
    let on = match w {
        (_, Some(b), table, true) => format!("{b}/{table}"),
        _ => crate::profile::stable(crate::profile::folder_of(first).trim_end_matches('/')),
    };
    (w.0.to_string(), on)
}

/// What a step of a table format is (a commit, a read of the table), and of
/// which table: its bucket and its path.
pub(crate) fn table_step<'a>(
    e: &Episode,
    by_id: &RecordsById<'a>,
) -> Option<(&'static str, (&'a str, &'a str))> {
    e.format?;
    let table = e
        .records
        .iter()
        .filter_map(|id| by_id.get(id))
        .find_map(table_of)?;
    let kind = match e.title_key() {
        "delta.commit" | "lance.commit" | "icechunk.commit" | "iceberg.metadata"
        | "iceberg.metadata.v" | "hudi.instant" | "paimon.snapshot" => "commits",
        "read.table" | "lance.read" | "lance.read.v" => "reads",
        "slate.wal" => "walFlushes",
        "slate.sst" => "sstFlushes",
        "slate.manifest" => "manifestWrites",
        _ => "steps",
    };
    Some((kind, table))
}

/// The table a format's request is of: `demo` and `orders`. (Hudi's own
/// metadata table is part of its table.)
fn table_of(r: &Record) -> Option<(&str, &str)> {
    let (_, root) = crate::episode::log_of(r)?;
    let root = root.trim_end_matches('/');
    let root = (root.strip_suffix(".hoodie/metadata")).map_or(root, |t| t.trim_end_matches('/'));
    Some((r.bucket.as_deref()?, root))
}

/// The run's operations by what they are, the most requests first; and of
/// each operation, which of them it is.
pub(crate) fn kinds(
    episodes: &[Episode],
    repeated: &Again,
    by_id: &RecordsById,
) -> (Vec<Kind>, Vec<i32>) {
    #[derive(Default)]
    struct Of {
        /// How long each took …
        ms: Vec<f32>,
        /// … and its requests and bytes, of those that are more than one
        /// request each. (A run has a million: what is held of each is
        /// what is said of them.)
        each: Vec<(u32, u64)>,
        first: usize,
        requests: usize,
        down: u64,
        up: u64,
        metadata: Metadata,
        format: bool,
        again: usize,
        again_bytes: u64,
    }
    const NONE: u32 = u32::MAX;
    /// The names looked up last, at most: a folder each may be as many as
    /// the operations.
    const NAMES: usize = 4096;
    let mut of: Vec<Of> = Vec::new();
    let mut names: HashMap<(String, String), u32> = HashMap::new();
    let mut looked: HashMap<What, u32> = HashMap::new();
    let mut is: Vec<u32> = vec![NONE; episodes.len()];
    for (i, e) in episodes.iter().enumerate() {
        let Some(first) = e.records.first().and_then(|id| by_id.get(id)) else {
            continue;
        };
        let what = what_of(e, first, by_id);
        let at = *looked.get(&what).unwrap_or(&NONE);
        let at = match at {
            NONE => {
                let at = *names.entry(named(what, first)).or_insert_with(|| {
                    of.push(Of {
                        first: i,
                        ..Default::default()
                    });
                    of.len() as u32 - 1
                });
                if looked.len() >= NAMES {
                    looked.clear();
                }
                looked.insert(what, at);
                at
            }
            at => at,
        };
        is[i] = at;
        let k = &mut of[at as usize];
        // (requests of no step are each an operation: a burst of reads, a
        // key polled)
        match e.shape {
            Shape::Step | Shape::Multipart => {
                k.ms.push(e.millis() as f32);
                k.each
                    .push((e.records.len() as u32, e.bytes_down + e.bytes_up));
            }
            _ => k.ms.extend(
                e.records
                    .iter()
                    .filter_map(|id| by_id.get(id))
                    .map(|r| crate::signals::took_ms(r) as f32),
            ),
        }
        k.requests += e.records.len();
        k.down += e.bytes_down;
        k.up += e.bytes_up;
        k.format |= e.format.is_some_and(Format::is_table);
        for r in e.records.iter().filter_map(|id| by_id.get(id)) {
            let bytes = r.response_bytes.get().unwrap_or(0);
            if repeated.contains(r.id) {
                k.again += 1;
                k.again_bytes += bytes;
            }
            if e.format.is_some_and(Format::is_table) && of_metadata(r) {
                k.metadata.requests += 1;
                k.metadata.bytes += bytes + r.request_bytes.get().unwrap_or(0);
            }
        }
    }
    // the ones shown: the most requests first
    let mut of: Vec<(u32, (String, String), Of)> = {
        let mut names: Vec<(u32, (String, String))> =
            names.into_iter().map(|(w, i)| (i, w)).collect();
        names.sort_unstable();
        names
            .into_iter()
            .zip(of)
            .map(|((i, w), k)| (i, w, k))
            .collect()
    };
    of.sort_by(|a, b| {
        b.2.requests
            .cmp(&a.2.requests)
            .then(a.2.first.cmp(&b.2.first))
    });
    of.truncate(KINDS);
    let place: HashMap<u32, i32> = of
        .iter()
        .enumerate()
        .map(|(i, k)| (k.0, i as i32))
        .collect();
    let of_each = is
        .iter()
        .map(|w| place.get(w).copied().unwrap_or(-1))
        .collect();
    let out: Vec<Kind> = of
        .into_iter()
        .map(|(_, (kind, on), k)| {
            let count = k.ms.len();
            let each: Vec<usize> = k.each.iter().map(|p| p.0 as usize).collect();
            let mut requests: Vec<u32> = k.each.iter().map(|p| p.0).collect();
            requests.sort_unstable();
            let median = count.div_ceil(2).saturating_sub(1);
            let one = usize::from(count > 0);
            let median_requests = requests.get(median).map_or(one, |n| *n as usize);
            let most_requests = requests.last().map_or(one, |n| *n as usize);
            drop(requests);
            let mut ms = k.ms.clone();
            ms.sort_unstable_by(f32::total_cmp);
            let median_ms = tenth(ms.get(median).map_or(0.0, |v| f64::from(*v)));
            drop(ms);
            let name = name_of(&kind, &on, count);
            Kind {
                text: crate::phrase::en(&name),
                phrases: name,
                count,
                requests: k.requests,
                median_requests,
                most_requests,
                median_ms,
                bytes_down: k.down,
                bytes_up: k.up,
                metadata: k.format.then_some(k.metadata),
                again_requests: k.again,
                again_bytes: k.again_bytes,
                growth: growth(&each),
                series: match count >= 2 && k.requests > count && k.each.len() == count {
                    true => thinned(count)
                        .map(|i| {
                            let p = k.each[i];
                            Point {
                                n: i + 1,
                                requests: p.0 as usize,
                                bytes: p.1,
                                ms: tenth(f64::from(k.ms[i])),
                            }
                        })
                        .collect(),
                    false => Vec::new(),
                },
                basis: MEASURED,
                first: k.first,
                kind,
                on,
            }
        })
        .collect();
    (out, of_each)
}

pub(crate) fn name_of(kind: &str, on: &str, n: usize) -> Vec<Phrase> {
    let key = match kind {
        "commits" => "why.kind.commits",
        "reads" => "why.kind.reads",
        "uploads" => "why.kind.uploads",
        "walFlushes" => "why.kind.wal",
        "sstFlushes" => "why.kind.sst",
        "manifestWrites" => "why.kind.manifests",
        "steps" => "why.kind.steps",
        _ => "why.kind.requests",
    };
    vec![p(
        key,
        &[
            ("n", n.to_string()),
            ("s", plural(n)),
            ("es", if n == 1 { "" } else { "es" }.to_string()),
            ("on", on.to_string()),
            ("op", kind.to_string()),
        ],
    )]
}

/// "requests for 1 commit to b/orders": a kind of operation, by one of it.
pub(crate) fn one_of(kind: &str, on: &str) -> Vec<Phrase> {
    vec![p("trend.of", &[])]
        .into_iter()
        .chain(name_of(kind, on, 1))
        .collect()
}

/// Whether a request of a table format's is to its log or metadata.
pub(crate) fn of_metadata(r: &Record) -> bool {
    match r.key.as_deref() {
        None => true,
        Some(k) => part_of(k).is_some_and(|p| {
            use sonde_proxy::part::Part::*;
            !p.is_content() && !matches!(p, SlateSst)
        }),
    }
}

/// The ids of reads, in order.
pub(crate) struct Again(Vec<u64>);

impl Again {
    pub fn contains(&self, id: u64) -> bool {
        self.0.binary_search(&id).is_ok()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// The reads of what the run had read before: the same object, version and
/// range, found, with no write of it between. (Each read is held as the hash
/// of what it reads and how often that was written: a run has a million.)
pub(crate) fn again(records: &[Record]) -> Again {
    use std::hash::{BuildHasher, RandomState};
    let hash = RandomState::new();
    let mut written: HashMap<(Option<&str>, &str), u32> = HashMap::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut again = Vec::new();
    for r in records {
        let Some(k) = r.key.as_deref() else { continue };
        let at = (r.bucket.as_deref(), k);
        if !crate::profile::is_read(r) {
            *written.entry(at).or_default() += 1;
        } else if r.method == "GET"
            && !r.is_error()
            && !crate::summary::is_miss(r)
            && r.status != Some(304)
        {
            let times = written.get(&at).copied().unwrap_or(0);
            if !seen.insert(hash.hash_one((at, times, crate::episode::header(r, "range")))) {
                again.push(r.id);
            }
        }
    }
    again.sort_unstable();
    Again(again)
}

/// Which of `n` points to show, [`POINTS`] at most, the first and the last
/// among them.
fn thinned(n: usize) -> impl Iterator<Item = usize> {
    let shown = n.min(POINTS);
    (0..shown).map(move |i| match n <= POINTS {
        true => i,
        false => i * (n - 1) / (POINTS - 1),
    })
}

// --- the program's own time ---

/// The time no request was in flight, by what the program did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Own {
    pub ms: f64,
    /// Its processes computing, at most: none where their CPU was not read …
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computing_ms: Option<f64>,
    /// … and doing nothing of their own: asleep, or waiting for something
    /// that is not this store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_ms: Option<f64>,
    /// The most memory its processes held.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak_bytes: Option<u64>,
    pub cpu_ms: Option<f64>,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// The least time the CPU of a program is read over: its clock ticks a
/// hundred times a second.
const CPU_OVER_US: i64 = 250_000;

/// A request that waited less than this for the program waited for the store
/// alone, where the run is told moment by moment.
const WAITED_MS: f32 = 0.5;

/// When the program was not waiting for the store, from `from` to `to`, in
/// time order (µs): no request in flight, or most of those in flight waiting
/// for the program (52.0).
fn gaps(records: &[Record], from: i64, to: i64) -> Vec<(i64, i64)> {
    if (records.iter()).any(|r| r.waited.sending + r.waited.taking >= WAITED_MS) {
        return gaps_waited(records, from, to);
    }
    let span = |r: &Record| (start_us(r), end_us(r).max(start_us(r)));
    let (mut at, mut out) = (from, Vec::new());
    let mut one = |(a, b): (i64, i64)| {
        if a > at {
            out.push((at, a.min(to)));
        }
        at = at.max(b);
    };
    // (a run is in the order its requests were sent: a million of them are
    // not held again to sort them)
    match records.is_sorted_by_key(start_us) {
        true => records.iter().map(span).for_each(one),
        false => {
            let mut spans: Vec<(i64, i64)> = records.iter().map(span).collect();
            spans.sort_unstable();
            spans.into_iter().for_each(&mut one);
        }
    }
    if to > at {
        out.push((at, to));
    }
    out
}

/// [`gaps`] where requests waited for the program: each moment is the
/// store's when half of those in flight are at it.
fn gaps_waited(records: &[Record], from: i64, to: i64) -> Vec<(i64, i64)> {
    // (when, in flight, at the store) changes
    let mut events: Vec<(i64, i8, i8)> = Vec::with_capacity(records.len() * 2);
    for r in records {
        let (s, e) = (start_us(r), end_us(r));
        if e <= s {
            continue;
        }
        let (a, b) = match r.waited.sending + r.waited.taking >= WAITED_MS {
            true => crate::profile::at_store_us(r),
            false => (s, e),
        };
        if (a, b) == (s, e) {
            events.extend([(s, 1, 1), (e, -1, -1)]);
        } else {
            events.extend([(s, 1, 0), (a, 0, 1), (b, 0, -1), (e, -1, 0)]);
        }
    }
    events.sort_unstable_by_key(|e| e.0);
    let (mut out, mut at): (Vec<(i64, i64)>, i64) = (Vec::new(), from);
    let (mut flying, mut stored) = (0i64, 0i64);
    let mut add = |a: i64, b: i64| match out.last_mut() {
        _ if b <= a => {}
        Some(l) if l.1 == a => l.1 = b,
        _ => out.push((a, b)),
    };
    for (t, f, s) in events {
        if t > at {
            if stored == 0 || stored * 2 < flying {
                add(at, t.min(to));
            }
            at = t;
        }
        flying += i64::from(f);
        stored += i64::from(s);
    }
    add(at, to);
    out
}

/// Each request's part of the time that is the store's (`gaps` is not): its
/// part of the waiting, less what it waited for the program, the parts
/// adding up to that time.
fn at_store_ms(records: &[Record], waits: Vec<f64>, gaps: &[(i64, i64)], all_us: i64) -> Vec<f64> {
    if !(records.iter()).any(|r| r.waited.sending + r.waited.taking >= WAITED_MS) {
        return waits;
    }
    let own: i64 = gaps.iter().map(|(a, b)| b - a).sum();
    let mut of: Vec<f64> = (records.iter().zip(waits))
        .map(|(r, w)| w * (1.0 - crate::profile::program_share(r)))
        .collect();
    let sum: f64 = of.iter().sum();
    let scale = (all_us - own).max(0) as f64 / 1000.0 / sum.max(1e-9);
    of.iter_mut().for_each(|w| *w *= scale);
    of
}

/// `told`: how long of it the program computed, where its hook said.
pub fn own(
    gaps: &[(i64, i64)],
    vitals: &Vitals,
    from: i64,
    to: i64,
    told: Option<i64>,
) -> Option<Own> {
    let total: i64 = gaps.iter().map(|(a, b)| b - a).sum();
    if total <= 0 {
        return None;
    }
    let use_ = &vitals.usage;
    let mut computing = None;
    if let (Some(first), Some(last)) = (use_.first(), use_.last())
        && use_.len() >= 2
    {
        // in stretches: what was computed in one, no more than its time
        // with nothing in flight
        let (mut sum, mut g) = (0i64, 0usize);
        let (mut a, mut cpu) = (from.min(first[0]), 0i64);
        for (i, u) in use_.iter().enumerate() {
            let end = i + 1 == use_.len();
            if u[0] - a < CPU_OVER_US && !end {
                continue;
            }
            let b = if end { to.max(u[0]) } else { u[0] };
            while g < gaps.len() && gaps[g].1 <= a {
                g += 1;
            }
            let idle: i64 = gaps[g..]
                .iter()
                .take_while(|(x, _)| *x < b)
                .map(|(x, y)| ((*y).min(b) - (*x).max(a)).max(0))
                .sum();
            sum += idle.min(u[1] - cpu);
            (a, cpu) = (b, u[1]);
        }
        computing = Some((told.unwrap_or(sum).clamp(0, total), last[1]));
    }
    let ms = |us: i64| tenth(us as f64 / 1000.0);
    let peak = use_.iter().map(|u| u[2]).max().filter(|m| *m > 0);
    let mut phrases = Vec::new();
    if let Some((c, _)) = computing {
        let pct = |v: i64| ((v * 100 + total / 2) / total).to_string();
        let time = |v: i64| sonde_fmt::duration(v as f64 / 1000.0);
        phrases.push(p(
            "why.own",
            &[
                ("time", time(total)),
                ("computing", time(c)),
                ("pct", pct(c)),
                ("idle", time(total - c)),
                (
                    "idlePct",
                    (100 - pct(c).parse::<i64>().unwrap_or(0)).to_string(),
                ),
            ],
        ));
    }
    Some(Own {
        ms: ms(total),
        computing_ms: computing.map(|c| ms(c.0)),
        waiting_ms: computing.map(|c| ms(total - c.0)),
        peak_bytes: peak.map(|k| k as u64 * 1024),
        cpu_ms: computing.map(|c| ms(c.1)),
        basis: DERIVED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

// --- the program's lines ---

/// A line of the program and the run's time it was at.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineTime {
    /// `etl.py:25 process`.
    pub place: String,
    pub ms: f64,
    /// Of it, the time no request was in flight.
    pub own_ms: f64,
    /// The requests sent from it.
    pub requests: usize,
}

/// A stretch of time (µs of the epoch) the program was at a line.
type At<'a> = (i64, i64, &'a str);

fn lines<'a>(
    records: &[Record],
    gaps: &[(i64, i64)],
    vitals: &'a Vitals,
) -> (Vec<LineTime>, Vec<At<'a>>) {
    // the main process is the one looked at the longest
    let Some(main) = vitals.processes.values().max_by_key(|p| {
        p.spans
            .first()
            .zip(p.spans.last())
            .map_or(0, |(a, b)| b.to - a.from)
    }) else {
        return Default::default();
    };
    // one stretch a line, to where the next begins
    let mut spans: Vec<At> = Vec::new();
    for (i, s) in main.spans.iter().enumerate() {
        let to = main.spans.get(i + 1).map_or(s.to, |n| n.from);
        let Some(line) = main.line_of(s) else {
            continue;
        };
        match spans.last_mut() {
            Some(l) if l.2 == line && l.1 == s.from => l.1 = to,
            _ => spans.push((s.from, to, line)),
        }
    }
    let mut of: BTreeMap<&str, (i64, i64, usize)> = BTreeMap::new();
    let mut g = 0;
    for &(a, b, line) in &spans {
        while g < gaps.len() && gaps[g].1 <= a {
            g += 1;
        }
        let idle: i64 = gaps[g..]
            .iter()
            .take_while(|(x, _)| *x < b)
            .map(|(x, y)| (*y).min(b) - (*x).max(a))
            .sum();
        let l = of.entry(line).or_default();
        l.0 += b - a;
        l.1 += idle;
    }
    let mut sent: HashMap<String, usize> = HashMap::new();
    for r in records {
        if let Some(c) = sonde_proxy::callers::caller(r) {
            *sent.entry(c).or_default() += 1;
        }
    }
    let ms = |us: i64| tenth(us as f64 / 1000.0);
    let mut lines: Vec<LineTime> = of
        .into_iter()
        .map(|(line, (all, own, _))| {
            let place = first_frame(line).to_string();
            LineTime {
                requests: sent.get(&place).copied().unwrap_or(0),
                place,
                ms: ms(all),
                own_ms: ms(own),
            }
        })
        .collect();
    // (a line reached from two places is one line)
    lines.sort_by(|a, b| a.place.cmp(&b.place));
    lines.dedup_by(|b, a| {
        let same = a.place == b.place;
        if same {
            a.ms = tenth(a.ms + b.ms);
            a.own_ms = tenth(a.own_ms + b.own_ms);
        }
        same
    });
    lines.sort_by(|a, b| b.ms.total_cmp(&a.ms).then(a.place.cmp(&b.place)));
    lines.truncate(LINES);
    (lines, spans)
}

/// The place itself of a caller's frames (`a.py:1 f < b.py:2 g`).
fn first_frame(line: &str) -> &str {
    line.split(sonde_proxy::callers::FRAMES)
        .next()
        .unwrap_or(line)
}

// --- the layers over one time ---

/// The run in even slices of its time, each layer beside the others: the
/// line of the program, the operation, the requests, the processor.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    /// Its first slice's start, from the first request (before it, where
    /// the program had begun), and a slice's length.
    pub from_ms: f64,
    pub slice_ms: f64,
    pub slices: usize,
    /// The lines requests were sent from, or the program was at the longest.
    pub lines: Vec<String>,
    /// The line of `lines` the program was at the longest, slice by slice
    /// (-1 another, or none known); empty where the program was not looked at.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<i32>,
    /// What was in flight: one a slice, line and kind of operation (its
    /// place in [`Why::kinds`]; -1 another), in time order.
    pub cells: Vec<Cell>,
    /// Processors kept busy, slice by slice (1.0: one, all of it), and the
    /// memory held; empty where they were not read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cpu: Vec<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub memory: Vec<u64>,
    /// The bytes read out of the store, and sent to it, slice by slice:
    /// each request's over the time it took (46.0).
    pub down: Vec<u64>,
    pub up: Vec<u64>,
    /// Where each of the first diagnoses' requests were sent (45.0).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<Problem>,
}

/// The slices a diagnosis's requests were sent in.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub diagnosis: String,
    pub slices: Vec<usize>,
}

/// The diagnoses a timeline marks.
const PROBLEMS: usize = 3;

/// Marks on a run's timeline where the requests its diagnoses would save
/// were sent.
pub(crate) fn mark(
    why: &mut Why,
    records: &[Record],
    by_id: &RecordsById,
    header: &crate::run::RunHeader,
    diagnoses: &[crate::fixes::Diagnosis],
    findings: &[crate::episode::Observation],
) {
    // (one a finding says broke is a mistake, said there)
    let broke = crate::premises::broke(findings.iter().map(|o| o.kind.as_ref()));
    why.premises = why.premises.take().and_then(|x| x.without(&broke));
    let Some(t) = &mut why.timeline else { return };
    let (from, _, _) = span(records, header, &Vitals::default());
    for d in diagnoses.iter().take(PROBLEMS) {
        let ids = d.findings.iter().filter_map(|&i| findings.get(i));
        let mut slices: Vec<usize> = ids
            .flat_map(|o| &o.saved_ids)
            .filter_map(|id| by_id.get(id))
            .map(|r| ((start_us(r) - from).max(0) as f64 / 1000.0 / t.slice_ms) as usize)
            .map(|i| i.min(t.slices - 1))
            .collect();
        slices.sort_unstable();
        slices.dedup();
        if !slices.is_empty() {
            t.problems.push(Problem {
                diagnosis: d.id.clone(),
                slices,
            });
        }
    }
}

/// `[slice, line, operation, requests sent in it, ms in flight, failed]`.
pub type Cell = (usize, i32, i32, usize, f64, usize);

fn timeline(
    records: &[Record],
    episodes: &[Episode],
    kind_of: &[i32],
    by_id: &RecordsById,
    (from, start, to): (i64, i64, i64),
    said: &[LineTime],
    spans: &[At],
    vitals: &Vitals,
) -> Option<Timeline> {
    if records.len() < 2 || to <= from {
        return None;
    }
    let slice = ((to - from) as f64 / SLICES as f64).max(1.0);
    let at_slice = |us: i64| (((us - from).max(0) as f64 / slice) as usize).min(SLICES - 1);
    let edge = |i: usize| from + (i as f64 * slice) as i64;
    // each request's line: records share their headers, so each set is read
    // once (the ones read last are kept). And what each did in each slice,
    // by its line and its operation
    const SETS: usize = 4096;
    let mut names: Vec<String> = Vec::new();
    let mut busy: Vec<i64> = Vec::new();
    let mut line_of: HashMap<usize, i32> = HashMap::new();
    let mut sent: BTreeMap<(usize, i32, i32), (usize, i64, usize)> = BTreeMap::new();
    let (mut down, mut up) = (vec![0f64; SLICES], vec![0f64; SLICES]);
    for (e, op) in episodes.iter().zip(kind_of) {
        for r in e.records.iter().filter_map(|id| by_id.get(id)) {
            let (a, b) = (start_us(r), end_us(r).max(start_us(r)));
            let set = r
                .lists
                .as_ref()
                .map_or(0, |l| std::sync::Arc::as_ptr(l) as usize);
            if line_of.len() >= SETS && !line_of.contains_key(&set) {
                line_of.clear();
            }
            let line = *line_of.entry(set).or_insert_with(|| {
                let Some(place) = sonde_proxy::callers::caller(r) else {
                    return -1;
                };
                names.iter().position(|n| *n == place).unwrap_or_else(|| {
                    names.push(place);
                    busy.push(0);
                    names.len() - 1
                }) as i32
            });
            if line >= 0 {
                busy[line as usize] += b - a;
            }
            let (first, last) = (at_slice(a), at_slice(b));
            let bytes = |n: reqlog::Size| n.get().unwrap_or(0) as f64;
            let (read, sent_up) = (bytes(r.response_bytes), bytes(r.request_bytes));
            for s in first..=last {
                let part = match b > a {
                    true => (b.min(edge(s + 1)) - a.max(edge(s))).max(0) as f64 / (b - a) as f64,
                    false => 1.0,
                };
                down[s] += read * part;
                up[s] += sent_up * part;
                let c = sent.entry((s, line, *op)).or_default();
                c.1 += (b.min(edge(s + 1)) - a.max(edge(s))).max(0);
                if s == first {
                    c.0 += 1;
                    c.2 += usize::from(crate::summary::is_failure(r));
                }
            }
        }
    }
    // the lines shown: by the time requests of theirs took, or the program
    // was at them
    for l in said {
        let us = (l.ms * 1000.0) as i64;
        match names.iter().position(|n| *n == l.place) {
            Some(i) => busy[i] = busy[i].max(us),
            None => {
                names.push(l.place.clone());
                busy.push(us);
            }
        }
    }
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by(|a, b| busy[*b].cmp(&busy[*a]).then(names[*a].cmp(&names[*b])));
    order.truncate(LINES);
    let mut shown = vec![-1i32; names.len()];
    for (i, l) in order.iter().enumerate() {
        shown[*l] = i as i32;
    }
    let mut cells: BTreeMap<(usize, i32, i32), (usize, i64, usize)> = BTreeMap::new();
    for ((s, line, op), (n, us, failed)) in sent {
        let line = match line {
            -1 => -1,
            l => shown[l as usize],
        };
        let c = cells.entry((s, line, op)).or_default();
        *c = (c.0 + n, c.1 + us, c.2 + failed);
    }
    let mut at = Vec::new();
    if !spans.is_empty() {
        let place: HashMap<&str, i32> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), shown[i]))
            .collect();
        let mut i = 0;
        for s in 0..SLICES {
            let (a, b) = (edge(s), edge(s + 1));
            while i < spans.len() && spans[i].1 <= a {
                i += 1;
            }
            let mut time: BTreeMap<i32, i64> = BTreeMap::new();
            for x in spans[i..].iter().take_while(|x| x.0 < b) {
                let l = place.get(first_frame(x.2)).copied().unwrap_or(-1);
                *time.entry(l).or_default() += x.1.min(b) - x.0.max(a);
            }
            at.push(
                time.into_iter()
                    .max_by_key(|(_, t)| *t)
                    .map_or(-1, |(l, _)| l),
            );
        }
    }
    let (mut cpu, mut memory) = (Vec::new(), Vec::new());
    if vitals.usage.len() >= 2 {
        // the CPU used by a moment, between the readings beside it
        let used = |t: i64| -> f64 {
            let i = vitals.usage.partition_point(|u| u[0] <= t);
            match (
                i.checked_sub(1).map(|i| vitals.usage[i]),
                vitals.usage.get(i),
            ) {
                (None, Some(b)) => {
                    let lead = (b[0] - from).max(1) as f64;
                    b[1] as f64 * ((t - from).max(0) as f64 / lead)
                }
                (Some(a), Some(b)) => {
                    let part = (t - a[0]) as f64 / (b[0] - a[0]).max(1) as f64;
                    a[1] as f64 + (b[1] - a[1]) as f64 * part
                }
                (Some(a), None) => a[1] as f64,
                (None, None) => 0.0,
            }
        };
        for s in 0..SLICES {
            let (a, b) = (edge(s), edge(s + 1));
            let share = (used(b) - used(a)).max(0.0) / (b - a).max(1) as f64;
            cpu.push((share * 100.0).round() / 100.0);
            let i = vitals.usage.partition_point(|u| u[0] <= b);
            let kib = i.checked_sub(1).map_or(0, |i| vitals.usage[i][2]);
            memory.push(kib.max(0) as u64 * 1024);
        }
    }
    let ms = |us: f64| (us / 10.0).round() / 100.0;
    Some(Timeline {
        from_ms: ms((from - start) as f64),
        slice_ms: slice / 1000.0,
        slices: SLICES,
        lines: order
            .into_iter()
            .map(|i| std::mem::take(&mut names[i]))
            .collect(),
        at,
        cells: cells
            .into_iter()
            .map(|((s, l, k), (n, us, failed))| (s, l, k, n, ms(us as f64), failed))
            .collect(),
        cpu,
        memory,
        down: down.into_iter().map(|v| v.round() as u64).collect(),
        up: up.into_iter().map(|v| v.round() as u64).collect(),
        problems: Vec::new(),
    })
}

// --- at a store's distance ---

/// The first byte each request is given here: tens of ms is what a client in
/// S3's own region sees of a small one. The near end of it: S3's
/// documentation says roughly 100–200 ms, and what is said of a run by this
/// is not to be more than it would be.
pub const FIRST_BYTE_MS: f64 = 25.0;
/// A store whose median first byte is under this is on the program's own
/// machine or beside it: its times are not what S3's would be.
const NEAR_MS: f64 = 5.0;

/// The run timed again with each request's first byte coming no sooner
/// than [`FIRST_BYTE_MS`]: its chains of requests as they were, the
/// program's own work between them kept.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AtStore {
    pub first_byte_ms: f64,
    pub wall_ms: f64,
    /// The least it takes, of a run that had more than one request out at
    /// once: its requests as many at once all through as it had at its
    /// most. An asynchronous client is nearer this than `wall_ms`, whose
    /// requests wait for those they waited for here (45.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub least_ms: Option<f64>,
    /// Of it, waiting for the store.
    pub waiting_ms: f64,
    /// What each diagnosis saves there, by its id.
    pub saves: BTreeMap<String, f64>,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// Everything here, of one run.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Why {
    /// (`kinds` is a key `show -f json` leaves out.)
    #[serde(rename = "operations")]
    pub kinds: Vec<Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<Own>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<LineTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<Timeline>,
    /// The whole of its time, by what the program was doing (45.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whole: Option<crate::whole::Whole>,
    /// The ways through the program that led to its requests (45.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paths: Option<crate::whole::Paths>,
    /// What decided how long it took, from its end back (46.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub critical: Option<crate::critical::Critical>,
    /// What its retries cost it; none where nothing was sent again (46.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retries: Option<crate::retried::Retried>,
    /// What became of the bytes it moved, and the way they went (46.1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<crate::used::Used>,
    /// What of its requests one after another could go at once, and what
    /// had to wait (46.1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<crate::order::Order>,
    /// The order it wrote, marked and deleted in, and where a crash leaves
    /// what it should not (46.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publishing: Option<crate::publish::Publishing>,
    /// What a few of its objects went through: each version, and the reads
    /// that saw it (46.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<crate::history::History>,
    /// Where the keys it asked for came from, and which could go at once
    /// (47.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origins: Option<crate::origins::Origins>,
    /// What became of each call that failed (48.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aftermath: Option<crate::aftermath::Aftermath>,
    /// Which of its writes took the place of another (48.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over: Option<crate::over::Over>,
    /// What came to a folder it lists while it ran, and what it never
    /// asked for (49.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub came: Option<crate::came::Came>,
    /// What must hold for it to have been right, and nothing in it makes
    /// sure of (49.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub premises: Option<crate::premises::Premises>,
    /// What each of its outputs was made of (50.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lineage: Option<crate::lineage::Lineage>,
    /// The names its listings gave, and those it asked for (49.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken: Option<crate::taken::Taken>,
    /// What its time went to, to be held against another run's (45.0).
    #[serde(skip)]
    pub went: Vec<crate::whole::Went>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_store: Option<AtStore>,
}

/// [`Why`] of a run.
pub(crate) fn why(
    records: &[Record],
    repeated: &Again,
    episodes: &[Episode],
    vitals: &Vitals,
    header: &crate::run::RunHeader,
    waits: Vec<f64>,
    prices: &crate::profile::RequestPrices,
    by_id: &RecordsById,
    chains: &[crate::profile::Chain],
    at_store: Option<AtStore>,
) -> Why {
    let (kinds, kind_of) = kinds(episodes, repeated, by_id);
    let timed = !header.whole_seconds && !records.is_empty();
    if !timed {
        return Why {
            kinds,
            data: crate::used::used(records),
            aftermath: crate::aftermath::aftermath(records, header.program_exit),
            ..Default::default()
        };
    }
    let (from, start, to) = span(records, header, vitals);
    // (what does not hang on another step's, the longest first)
    crate::at_once::parts! { records.len();
        origins [20] = crate::origins::origins(records, start);
        laid = {
            let gaps = gaps(records, from, to);
            let walked = Walked::of(&gaps, vitals, from, to);
            let waits = at_store_ms(records, waits, &gaps, to - from);
            let whole = crate::whole::whole(records, &walked, vitals, start);
            let paths = crate::whole::paths(records, &waits, prices, &walked);
            let went = crate::whole::went(
                &walked,
                records,
                &waits,
                (&kinds, &kind_of),
                episodes,
                by_id,
            );
            // (each let go once it is done with: 8 MB, and 4 below, at a million)
            drop(waits);
            let told = vitals.says_doing().then(|| walked.worked());
            drop(walked);
            let own = header
                .program_ms
                .and_then(|_| own(&gaps, vitals, from, to, told))
                .filter(|o| o.computing_ms.is_some());
            let (lines, spans) = lines(records, &gaps, vitals);
            let timeline = timeline(
                records,
                episodes,
                &kind_of,
                by_id,
                (from, start, to),
                &lines,
                &spans,
                vitals,
            );
            (whole, paths, went, own, lines, timeline)
        };
        order = crate::order::order(records, chains, by_id);
        data [6] = crate::used::used(records);
        batches = crate::detect::batch_deletes(records);
        kind_at [8] = {
            let mut kind_at = vec![-1; records.len()];
            for (e, kind) in episodes.iter().zip(&kind_of) {
                for r in e.records.iter().filter_map(|id| by_id.get(id)) {
                    // (`by_id` holds records of this very list)
                    let at = (std::ptr::from_ref(r) as usize - records.as_ptr() as usize)
                        / std::mem::size_of::<Record>();
                    kind_at[at] = *kind;
                }
            }
            kind_at
        };
        over [5] = crate::over::over(records);
        aftermath = crate::aftermath::aftermath(records, header.program_exit);
    }
    let (whole, paths, went, own, lines, timeline) = laid;
    let formats = (episodes.iter()).any(|e| e.format.is_some_and(Format::is_table));
    let wall_ms = (to - from) as f64 / 1000.0;
    crate::at_once::parts! { records.len();
        rests [6] = crate::premises::rests(records, &batches);
        folders [13] = crate::came::came(records, &batches);
        lineage [14] = crate::lineage::lineage(records, &batches, start);
        taken = crate::taken::taken(records, &batches);
        publishing [6] = crate::publish::publishing(records, start, formats);
        history [6] = crate::history::history(records, start);
        retries = crate::retried::retried(records, &kinds, &kind_at, prices, wall_ms);
        critical [8] = crate::critical::critical(records, &kinds, &kind_at, (from, start, to));
    }
    let tables: Vec<_> = (publishing.iter())
        .flat_map(|p| p.tables.iter().chain(&p.undrawn))
        .collect();
    let premises = crate::premises::premises(records, rests, &folders, &tables, start);
    let came = crate::came::told(records, folders, start);
    // (several programs': no one's time, nor what one made of what it read)
    if crate::program::several(header, records).is_some() {
        return Why {
            kinds,
            lines,
            timeline,
            data,
            publishing,
            history,
            aftermath,
            over,
            came,
            premises,
            taken,
            ..Default::default()
        };
    }
    Why {
        kinds,
        own,
        lines,
        timeline,
        whole,
        paths,
        critical,
        retries,
        data,
        order,
        publishing,
        history,
        origins,
        aftermath,
        over,
        came,
        premises,
        lineage,
        taken,
        went,
        at_store,
    }
}

/// What a run's time went to ([`crate::whole::went`]), of a run read to be
/// compared.
pub(crate) fn went(
    records: &[Record],
    episodes: &[Episode],
    vitals: &Vitals,
    header: &crate::run::RunHeader,
    waits: &[f64],
) -> Vec<crate::whole::Went> {
    if header.whole_seconds || records.is_empty() {
        return Vec::new();
    }
    let by_id = RecordsById::of(records);
    let (kinds, kind_of) = kinds(episodes, &again(records), &by_id);
    let (from, _, to) = span(records, header, vitals);
    let gaps = gaps(records, from, to);
    let walked = Walked::of(&gaps, vitals, from, to);
    let waits = at_store_ms(records, waits.to_vec(), &gaps, to - from);
    crate::whole::went(
        &walked,
        records,
        &waits,
        (&kinds, &kind_of),
        episodes,
        &by_id,
    )
}

/// When a run began (its program, else its first request), its first
/// request, and its end, in µs of the epoch. One still running (or cut
/// short) ends where its program was last seen: stuck with no request, it
/// is there that it is stuck.
fn span(records: &[Record], header: &crate::run::RunHeader, vitals: &Vitals) -> (i64, i64, i64) {
    let start = records.iter().map(start_us).min().unwrap_or(0);
    let end = records.iter().map(end_us).max().unwrap_or(0);
    let from = header
        .program_start
        .map_or(start, |t| t.timestamp_micros().min(start));
    let to = header
        .program_ms
        .map_or(end.max(vitals.seen_us().unwrap_or(end)), |ms| {
            (from + (ms * 1000.0) as i64).max(end)
        });
    (from, start, to)
}

/// The program's work beside its requests, by the line that sent them, in
/// ms ([`Walked::work`]): none of a run nothing looked into.
pub(crate) fn work(
    records: &[Record],
    vitals: &Vitals,
    header: &crate::run::RunHeader,
) -> HashMap<String, f64> {
    if vitals.processes.is_empty() || header.whole_seconds || records.is_empty() {
        return HashMap::new();
    }
    let (from, _, to) = span(records, header, vitals);
    let gaps = gaps(records, from, to);
    let walked = Walked::of(&gaps, vitals, from, to);
    let ms = |us: i64| us as f64 / 1000.0;
    let work = walked.work().into_iter();
    work.map(|(line, us)| (line.to_string(), ms(us))).collect()
}

/// [`AtStore`]: none when the store is as far already, or the run's chains
/// cannot be told. (Asked apart from [`why`]: the reckoning is a run held
/// again, and is let go before the rest is worked out.)
pub(crate) fn at_store(
    header: &crate::run::RunHeader,
    r: &crate::fixes::Reckoning,
    findings: &[crate::episode::Observation],
    diagnoses: &[crate::fixes::Diagnosis],
) -> Option<AtStore> {
    if header.whole_seconds {
        return None;
    }
    let mut first: Vec<f64> = r
        .records
        .iter()
        .filter(|x| crate::profile::reached_store(x))
        .filter(|x| x.first_byte_ms.get().is_some())
        .map(|x| x.split().store)
        .collect();
    if first.is_empty() {
        return None;
    }
    first.sort_by(f64::total_cmp);
    if crate::profile::percentile(&first, 0.5) >= NEAR_MS {
        return None;
    }
    let far = |i: usize| -> f64 {
        let x = &r.records[i];
        x.latency_ms + (FIRST_BYTE_MS - x.split().store).max(0.0)
    };
    let wall = r.wall_ms + r.longer_by(&far)?;
    let inside = crate::profile::program_in_ms(r.records.iter().zip(&r.waits));
    let own = (r.wall_ms - r.profile.in_flight_ms + inside).max(0.0);
    let waiting = (wall - own).max(0.0);
    let peak = r.profile.peak_in_flight.max(1);
    let all: f64 = (0..r.records.len()).map(far).sum();
    let least = (own + all / peak as f64).max(r.wall_ms);
    let least = Some(least).filter(|l| peak > 1 && *l < wall * 0.85);
    let mut saves = BTreeMap::new();
    for d in diagnoses {
        let of: Vec<&crate::episode::Observation> =
            d.findings.iter().filter_map(|i| findings.get(*i)).collect();
        let kept: HashSet<u64> = of.iter().flat_map(|o| o.kept_ids.iter().copied()).collect();
        let place = |id: &u64| r.by_id.place(id);
        // a request whose bytes are read still takes its body's time
        let mut gone: HashMap<usize, bool> = HashMap::new();
        for o in &of {
            for i in o
                .saved_ids
                .iter()
                .filter(|id| !kept.contains(id))
                .filter_map(place)
            {
                let all = gone.entry(i).or_insert(!o.keeps_bytes);
                *all |= !o.keeps_bytes;
            }
        }
        let mut ms = 0.0;
        if !gone.is_empty() {
            let left = |i: usize| match gone.get(&i) {
                Some(true) => 0.0,
                Some(false) => {
                    let x = &r.records[i];
                    x.latency_ms - x.split().store
                }
                None => far(i),
            };
            ms = wall - r.wall_ms - r.longer_by(&left).unwrap_or(wall - r.wall_ms);
        }
        // sent at once: all but a part of their round trips
        let at_once: f64 = of
            .iter()
            .flat_map(|o| o.timed_ids.iter())
            .filter_map(place)
            .filter(|i| !gone.contains_key(i))
            .map(far)
            .sum();
        ms += at_once * (1.0 - 1.0 / crate::profile::CHAIN_CONCURRENCY as f64);
        if ms >= 1.0 {
            saves.insert(d.id.clone(), tenth(ms.min(waiting)));
        }
    }
    let mut phrases = vec![p(
        "why.atStore",
        &[
            ("ms", format!("{FIRST_BYTE_MS}")),
            ("wall", sonde_fmt::duration(wall)),
            ("waiting", sonde_fmt::duration(waiting)),
            (
                "pct",
                ((waiting * 100.0 / wall.max(1.0)).round() as usize).to_string(),
            ),
        ],
    )];
    if let Some(l) = least {
        phrases.push(p(
            "why.atStore.least",
            &[("least", sonde_fmt::duration(l)), ("n", peak.to_string())],
        ));
    }
    // (of a run that may go either way, what a change saves goes with it)
    if least.is_none()
        && let Some(s) = diagnoses.first().and_then(|d| saves.get(&d.id))
    {
        phrases.push(p(
            "why.atStore.saves",
            &[
                ("time", sonde_fmt::duration(*s)),
                (
                    "pct",
                    ((s * 100.0 / wall.max(1.0)).round() as usize).to_string(),
                ),
            ],
        ));
    }
    Some(AtStore {
        first_byte_ms: FIRST_BYTE_MS,
        wall_ms: tenth(wall),
        least_ms: least.map(tenth),
        waiting_ms: tenth(waiting),
        saves,
        basis: MODELLED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vitals::{Line, PlacesLine, UsageLine};
    use chrono::{DateTime, Utc};

    #[test]
    fn each_commit_taking_two_more_requests_grows_and_a_steady_one_does_not() {
        let each: Vec<usize> = (0..30).map(|i| 6 + i * 2).collect();
        let g = growth(&each).unwrap();
        assert_eq!((g.first, g.last, g.each, g.at), (8, 64, 2.0, 100));
        assert_eq!(g.then, 200);
        // the same each time, a jump once, and too few
        assert_eq!(growth(&[5; 30]), None);
        let mut jump = vec![5; 30];
        jump[29] = 60;
        assert_eq!(growth(&jump), None);
        assert_eq!(growth(&[1, 2, 3, 4]), None);
        // the first alone larger (it makes the table)
        let mut first = vec![5; 30];
        first[0] = 90;
        assert_eq!(growth(&first), None);
        assert_eq!(
            (two_figures(204), two_figures(99), two_figures(12_649)),
            (200, 99, 13_000)
        );
    }

    fn rec(id: u64, at_ms: i64, ms: f64) -> Record {
        Record {
            id,
            time: DateTime::<Utc>::from_timestamp_micros(1_000_000_000 + at_ms * 1000).unwrap(),
            latency_ms: ms,
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(format!("k{id}").into()),
            status: Some(200),
            ..Default::default()
        }
    }

    #[test]
    fn the_programs_own_time_is_computing_as_far_as_its_cpu_went() {
        let base = 1_000_000_000;
        // two requests of 100 ms, at 400 and at 900, in 2 s
        let rs = [rec(1, 400, 100.0), rec(2, 900, 100.0)];
        let g = gaps(&rs, base, base + 2_000_000);
        assert_eq!(g.len(), 3);
        // it computed the first second whole, and slept the next
        let mut v = Vitals::default();
        v.add(Line::Usage(UsageLine {
            time: base,
            at: (0..=20)
                .map(|i| [i * 100_000, (i * 100_000).min(1_000_000), 2048])
                .collect(),
        }));
        let o = own(&g, &v, base, base + 2_000_000, None).unwrap();
        assert_eq!(o.ms, 1800.0);
        let c = o.computing_ms.unwrap();
        assert!((790.0..=1000.0).contains(&c), "{c}");
        assert_eq!(o.peak_bytes, Some(2 << 20));
    }

    #[test]
    fn a_line_has_its_time_its_own_and_its_requests() {
        let base = 1_000_000_000;
        let rs = [rec(1, 100, 100.0), rec(2, 200, 100.0)];
        let mut v = Vitals::default();
        v.add(Line::Places(PlacesLine {
            pid: 1,
            time: base,
            known: 0,
            names: vec!["a.py:1 f".into(), "a.py:2 f < b.py:1 g".into()],
            at: vec![[0, 390_000, 0, 0], [400_000, 900_000, 1, -1]],
            ..Default::default()
        }));
        let mut rs = rs.to_vec();
        v.name_callers(&mut rs);
        let g = gaps(&rs, base, base + 900_000);
        let (lines, spans) = lines(&rs, &g, &v);
        let said: Vec<_> = lines
            .iter()
            .map(|l| (l.place.as_str(), l.ms, l.own_ms, l.requests))
            .collect();
        assert_eq!(
            said,
            [("a.py:2 f", 500.0, 500.0, 0), ("a.py:1 f", 400.0, 200.0, 2)]
        );
        assert_eq!(
            spans,
            [
                (base, base + 400_000, "a.py:1 f"),
                (base + 400_000, base + 900_000, "a.py:2 f < b.py:1 g")
            ]
        );
        // in slices: the line the program was at beside what was in flight
        let by_id = RecordsById::of(&rs);
        let range = (base, base + 100_000, base + 900_000);
        let eps = crate::episode::episodes(&rs);
        let none = vec![-1; eps.len()];
        let t = timeline(&rs, &eps, &none, &by_id, range, &lines, &spans, &v).unwrap();
        assert_eq!((t.from_ms, t.slice_ms), (-100.0, 7.5));
        assert_eq!(t.lines, ["a.py:2 f", "a.py:1 f"]);
        assert_eq!((t.at[0], t.at[60], t.at[119]), (1, 0, 0));
        let busy: f64 = t.cells.iter().map(|c| c.4).sum();
        assert!((busy - 200.0).abs() < 0.5, "{busy}");
        assert!(t.cells.iter().all(|c| (c.1, c.2) == (1, -1)));
        assert_eq!(t.cells.iter().map(|c| c.3).sum::<usize>(), 2);
    }
}
