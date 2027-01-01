//! A run read past its findings: what limits it ([`limit`]), where its
//! slowest requests' time went ([`tail`]), how far its busiest prefixes are
//! from S3's documented rate ([`headroom`]), who in the program sent what
//! ([`ledger`]), the time a run without some requests is left with when its
//! chains of requests are timed again ([`Chains`]), and how a fix's prediction compared
//! with what the run after it measured ([`calibrate`]).
//!
//! Each figure says what it rests on ([`MEASURED`], [`DERIVED`],
//! [`MODELLED`]): a count or a time the run recorded; one worked out from
//! those (a request's part of the waiting); or one a model of the run gives,
//! said as a range (docs/cli.md#what-limits-a-run).

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, plural};
use crate::profile::{Profile, end_us, start_us};

/// What the run recorded.
pub const MEASURED: &str = "measured";
/// Worked out from what the run recorded (a request's part of the waiting).
pub const DERIVED: &str = "derived";
/// What a model of the run gives: a range, never a point.
pub const MODELLED: &str = "modelled";

/// A modelled figure as a range, the least first.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Range {
    pub low: f64,
    pub high: f64,
    pub basis: &'static str,
}

impl Range {
    /// Time saved, in ms, to a tenth: `low` never above `high`, neither
    /// under 0.
    pub fn ms(low: f64, high: f64) -> Range {
        let r = |v: f64| (v.max(0.0) * 10.0).round() / 10.0;
        Range {
            low: r(low.min(high)),
            high: r(high),
            basis: MODELLED,
        }
    }

    /// An attributed time saved (`ms`) held within this modelled range: the
    /// run's chains timed again say how much the time can move, and a
    /// saving said beside its range is never outside it (36.0: 78.3 ms beside
    /// 61.8–68.3 ms).
    pub fn bound(&self, ms: f64) -> f64 {
        ms.clamp(self.low, self.high.max(self.low))
    }
}

/// [`Range::bound`] of a saving and its range, when it has one.
pub fn bounded(ms: f64, range: Option<Range>) -> f64 {
    range.map_or(ms, |r| r.bound(ms))
}

// --- the replay ---

/// The places of a run's requests in the order they started (none when
/// they are in that order already) and ended: what every replay of the run
/// sweeps, made once ([`crate::fixes::Reckoning`]).
pub(crate) struct Orders {
    by_start: Option<Vec<u32>>,
    by_end: Vec<u32>,
}

fn ends_at(r: &Record) -> i64 {
    end_us(r).max(start_us(r))
}

impl Orders {
    pub(crate) fn of(records: &[Record]) -> Orders {
        let n = records.len() as u32;
        let mut by_end: Vec<u32> = (0..n).collect();
        by_end.sort_by_cached_key(|&i| ends_at(&records[i as usize]));
        let by_start = (!records.is_sorted_by_key(start_us)).then(|| {
            let mut o: Vec<u32> = (0..n).collect();
            o.sort_by_cached_key(|&i| start_us(&records[i as usize]));
            o
        });
        Orders { by_start, by_end }
    }
}

/// Sweeps a run's timeline, moment by moment: `at(dt, kept, gone, share)`
/// for each stretch of `dt` µs with requests in flight, `kept` of them
/// staying and `gone` going, the parts of them that go added (`share`). A
/// request goes when `part` gives it more than 0 (all of it, 1; its round
/// trip alone, the part of its time before its first byte). A request
/// that took no time is in no moment.
fn sweep(
    records: &[Record],
    o: &Orders,
    part: &dyn Fn(usize) -> f64,
    at: &mut dyn FnMut(f64, i64, i64, f64),
) {
    let n = records.len();
    let start_at = |a: usize| o.by_start.as_ref().map_or(a, |v| v[a] as usize);
    let live = |i: usize| ends_at(&records[i]) > start_us(&records[i]);
    let (mut a, mut kept, mut gone, mut share, mut last) = (0usize, 0i64, 0i64, 0f64, i64::MIN);
    let mut step = |t: i64, kept: i64, gone: i64, share: f64, last: &mut i64| {
        if *last != i64::MIN && t > *last && kept + gone > 0 {
            at((t - *last) as f64, kept, gone, share);
        }
        *last = (*last).max(t);
    };
    for &e in &o.by_end {
        let e = e as usize;
        if !live(e) {
            continue;
        }
        let end = ends_at(&records[e]);
        while a < n && start_us(&records[start_at(a)]) < end {
            let i = start_at(a);
            a += 1;
            if !live(i) {
                continue;
            }
            step(start_us(&records[i]), kept, gone, share, &mut last);
            match part(i) {
                f if f > 0.0 => (gone, share) = (gone + 1, share + f),
                _ => kept += 1,
            }
        }
        step(end, kept, gone, share, &mut last);
        match part(e) {
            f if f > 0.0 => {
                gone -= 1;
                share = if gone == 0 { 0.0 } else { share - f };
            }
            _ => kept -= 1,
        }
    }
}

/// No request: a chain's first has no one before it on its chain.
const NONE: u32 = u32::MAX;

/// A run's requests as chains of dependency, inferred once from what the
/// records say ([`Chains::replayed`]). A program's worker sends a request
/// when the one before it is answered and its own work after it is done: a
/// request follows, on its chain, a request answered before it started (an
/// earlier attempt of the same SDK invocation, `amz-sdk-invocation-id`,
/// first); a chain is opened only when none is free, so there are as many
/// as the most in flight at once. Which free chain it follows is told two
/// ways, the one answered last (a worker that just finished) and the one
/// free longest (a pool's idle workers in turn): where they disagree, the
/// chains are ambiguous. A chain's first request follows the request
/// answered last before it started (what opened the worker), and a request
/// started with none in flight follows all before it.
pub(crate) struct Chains {
    /// The requests' places in the order they started.
    order: Vec<u32>,
    /// Of each place, the request answered last before it started, and
    /// whether none was in flight then.
    after: Vec<u32>,
    quiet: Vec<bool>,
    /// Of each place, the request before it on its chain, the two ways (the
    /// second none when they agree).
    ways: [Vec<u32>; 2],
}

/// Of a run replayed without some requests, the two ways' savings apart by
/// more than half the most (and a millisecond): the chains cannot be told.
const AMBIGUOUS: f64 = 0.5;

impl Chains {
    pub(crate) fn of(records: &[Record], o: &Orders) -> Chains {
        use std::collections::{BTreeSet, HashMap};
        let n = records.len();
        let order: Vec<u32> = o
            .by_start
            .clone()
            .unwrap_or_else(|| (0..n as u32).collect());
        let (mut after, mut quiet, mut done) = (vec![NONE; n], vec![false; n], vec![false; n]);
        let (mut e, mut last_end) = (0usize, i64::MIN);
        for &i in &order {
            let i = i as usize;
            let s = start_us(&records[i]);
            while e < n && ends_at(&records[o.by_end[e] as usize]) <= s {
                e += 1;
            }
            // (one answered as it started, at the same instant, is not yet seen)
            after[i] = o.by_end[..e]
                .iter()
                .rev()
                .take(8)
                .find(|&&j| done[j as usize])
                .copied()
                .unwrap_or(NONE);
            quiet[i] = last_end != i64::MIN && last_end <= s;
            last_end = last_end.max(ends_at(&records[i]));
            done[i] = true;
        }
        let way = |longest_free: bool| -> Vec<u32> {
            let mut pred = vec![NONE; n];
            // each chain by when its last request was answered, and that request
            let mut chains: BTreeSet<(i64, u32)> = BTreeSet::new();
            let (mut end, mut last): (Vec<i64>, Vec<u32>) = (Vec::new(), Vec::new());
            let mut invocation: HashMap<&str, u32> = HashMap::new();
            for &i in &order {
                let r = &records[i as usize];
                let s = start_us(r);
                let inv = r.header("amz-sdk-invocation-id");
                let free = |c: &u32| end[*c as usize] <= s;
                let pick = inv
                    .and_then(|v| invocation.get(v).copied())
                    .filter(free)
                    .or_else(|| match longest_free {
                        false => chains.range(..=(s, u32::MAX)).next_back().map(|c| c.1),
                        true => chains.first().filter(|c| c.0 <= s).map(|c| c.1),
                    });
                let c = match pick {
                    Some(c) => {
                        chains.remove(&(end[c as usize], c));
                        pred[i as usize] = last[c as usize];
                        c
                    }
                    None => {
                        end.push(0);
                        last.push(NONE);
                        end.len() as u32 - 1
                    }
                };
                end[c as usize] = ends_at(r);
                last[c as usize] = i;
                chains.insert((ends_at(r), c));
                if let Some(v) = inv {
                    invocation.insert(v, c);
                }
            }
            pred
        };
        let best = way(false);
        let other = way(true);
        let other = if other == best { Vec::new() } else { other };
        Chains {
            order,
            after,
            quiet,
            ways: [best, other],
        }
    }

    /// The run replayed without the requests `part` takes away (all of a
    /// request, 1; its round trip alone, the part before its first byte):
    /// each chain timed again, a request starting as long after the one it
    /// follows as it did (the program's own work between requests kept),
    /// what it took less the part that goes. What the run's last answer
    /// comes earlier by, in ms, the two ways, the least first: no more
    /// requests at once than the chains, the most the run had in flight.
    /// None when the two ways are too far apart to say ([`AMBIGUOUS`]).
    pub(crate) fn replayed(
        &self,
        records: &[Record],
        part: &dyn Fn(usize) -> f64,
    ) -> Option<(f64, f64)> {
        let took = |i: usize| {
            let r = &records[i];
            (ends_at(r) - start_us(r)) as f64 * (1.0 - part(i).clamp(0.0, 1.0))
        };
        let one = self.retimed(records, &self.ways[0], &took).max(0.0);
        let two = match self.ways[1].is_empty() {
            true => one,
            false => self.retimed(records, &self.ways[1], &took).max(0.0),
        };
        let (low, high) = (one.min(two), one.max(two));
        (high - low <= (AMBIGUOUS * high).max(1.0)).then_some((low, high))
    }

    /// The run with each request taking `took` (µs) in place of its own
    /// time, each after the one it follows as it was: what its last answer
    /// comes later by, in ms (the middle of the two ways).
    pub(crate) fn longer_by(&self, records: &[Record], took: &dyn Fn(usize) -> f64) -> f64 {
        let one = self.retimed(records, &self.ways[0], took);
        let two = match self.ways[1].is_empty() {
            true => one,
            false => self.retimed(records, &self.ways[1], took),
        };
        -(one + two) / 2.0
    }

    fn retimed(&self, records: &[Record], pred: &[u32], took: &dyn Fn(usize) -> f64) -> f64 {
        let mut new_end = vec![0f64; records.len()];
        let (mut last_new, mut last_end) = (f64::MIN, i64::MIN);
        for &i in &self.order {
            let i = i as usize;
            let r = &records[i];
            let (s, e) = (start_us(r), ends_at(r));
            let from = match pred[i] {
                NONE => self.after[i],
                p => p,
            };
            // started with none in flight, it waited for all before it: the
            // program's own work since the last answer is what it follows
            let at = match (self.quiet[i], from) {
                (true, _) => last_new + (s - last_end) as f64,
                (false, NONE) => s as f64,
                (false, f) => new_end[f as usize] + (s - ends_at(&records[f as usize])) as f64,
            };
            new_end[i] = at + took(i);
            last_new = last_new.max(new_end[i]);
            last_end = last_end.max(e);
        }
        match last_end {
            i64::MIN => 0.0,
            _ => (last_end as f64 - last_new) / 1000.0,
        }
    }
}

/// The time with at least `k` requests in flight, in ms.
fn at_least_ms(records: &[Record], o: &Orders, k: i64) -> f64 {
    let mut out = 0.0;
    sweep(records, o, &|_| 0.0, &mut |dt, kept, _, _| {
        if kept >= k {
            out += dt;
        }
    });
    out / 1000.0
}

/// The requests that began once `k` had been in flight at once: those that
/// may have waited for a place in the client's pool.
fn began_after_full(records: &[Record], o: &Orders, k: i64) -> usize {
    let (n, mut e) = (records.len(), 0);
    let by_start = |i: usize| o.by_start.as_ref().map_or(i, |v| v[i] as usize);
    for i in 0..n {
        let s = start_us(&records[by_start(i)]);
        while e < n && ends_at(&records[o.by_end[e] as usize]) <= s {
            e += 1;
        }
        if i as i64 + 1 - e as i64 >= k {
            return n - i - 1;
        }
    }
    0
}

// --- what limits a run ---

/// The run's time by what it went to, in ms: what [`Limit`] chooses among.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Parts {
    /// The program's own work: no request in flight (not an SDK waiting
    /// between the attempts of one call: that is `throttled` or `failed`,
    /// 41.0), and a request in flight that waited for the program (52.0).
    pub program_ms: f64,
    /// Of it, the last: requests waiting for the program to send their
    /// bodies, or to take their answers.
    pub program_in_ms: f64,
    /// Waiting for answers to start (requests that went well; where the
    /// run does not say when their first byte came, all of their time).
    pub first_byte_ms: f64,
    /// Moving bodies, after their first byte.
    pub transfer_ms: f64,
    /// Requests the store refused to slow the program down (503 SlowDown,
    /// 429), and the SDK's wait before it tried each again.
    pub throttled_ms: f64,
    /// Other failed attempts (5xx, 4xx but misses, no answer), and the
    /// SDK's wait before it tried each again.
    pub failed_ms: f64,
}

/// What limits a run: the one thing most of its time went to, and its
/// share of the run's time. Each request's part of the waiting
/// ([`crate::profile::waits_ms`]) is split by what it did: waiting for its
/// first byte, moving its body, being throttled, failing; the time with
/// none in flight is the program's own. Waiting for first bytes is read
/// further: about one request at a time over many (`roundTrips`: their
/// count is the limit), or the client's most at once in flight for most of
/// it (`concurrency`: requests queued behind its pool).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// `program`, `firstByte`, `roundTrips`, `concurrency`, `transfer`,
    /// `throttled`, `failed`; `unknown` when it cannot be told (`why`).
    /// `failed` with a `why` when every request failed (41.0): why, said
    /// in place of what limits it.
    pub kind: &'static str,
    /// Its share of the run's time, 0 to 1.
    pub share: f64,
    pub ms: f64,
    pub wall_ms: f64,
    /// The next one, when it is near (no one limit stands out).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub second: Option<&'static str>,
    /// With `unknown`: `untimed`, `several`, `nothing`. With `failed`, every request
    /// failed ([`every_failed`]): `unreachable`, `refused`, `keysRefused`,
    /// `noBucket`, `allFailed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
    pub parts: Parts,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
    /// Queued for the client's pool (`concurrency`, or the store's limit
    /// a larger pool was read not to help, 40.0): whether more at once got
    /// more done (38.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_once: Option<crate::pool::AtOnce>,
    /// `concurrency`, unless more at once did not get more done: the
    /// client's settings that keep more in flight (38.0).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<crate::fixes::Fix>,
    /// Queued: the time with the client at its most in flight (nine
    /// tenths of its peak): what a larger pool works on.
    #[serde(skip)]
    pub queued_ms: f64,
    /// The client's most at once, when its requests queued for its pool:
    /// `concurrency`, or the store's limit when a larger pool was read not
    /// to help (40.0). What [`crate::pool::tried`] keeps for the next run.
    #[serde(skip)]
    pub queued_at: Option<usize>,
}

/// A request throttled by the store (or by a trial's fault in its place:
/// the program was slowed all the same).
fn is_throttle(r: &Record) -> bool {
    matches!(r.status, Some(503 | 429))
        || r.rare()
            .error_body
            .as_deref()
            .is_some_and(|b| b.contains("<Code>SlowDown</Code>"))
}

/// The time an SDK waited between the attempts of one call, with no
/// request in flight, in ms: (after a throttle, after another failure).
/// Each gap runs from a failure's answer to its retry
/// ([`crate::signals::retry_links`]); a gap after a throttle is the
/// throttle's where the two meet. 40.0 counted it as the program's own
/// work: a run of SlowDowns backed off for 12 s read "limited by your
/// program's own work: 100%".
pub(crate) fn backoff_ms(records: &[Record]) -> (f64, f64) {
    let links = crate::signals::retry_links(records);
    if links.is_empty() {
        return (0.0, 0.0);
    }
    // (time, in flight, throttle gaps, failure gaps) changes, by time
    let mut events: Vec<(i64, i32, i32, i32)> = Vec::with_capacity(records.len() * 2);
    for r in records {
        let (s, e) = (start_us(r), ends_at(r));
        if e > s {
            events.push((s, 1, 0, 0));
            events.push((e, -1, 0, 0));
        }
    }
    for &(failure, retry) in links.iter() {
        let (f, r) = (&records[failure], &records[retry]);
        let (s, e) = (ends_at(f), start_us(r));
        if e > s {
            let (t, x) = if is_throttle(f) { (1, 0) } else { (0, 1) };
            events.push((s, 0, t, x));
            events.push((e, 0, -t, -x));
        }
    }
    events.sort_by_key(|e| e.0);
    let (mut flying, mut throttle, mut failure) = (0, 0, 0);
    let (mut out, mut last) = ((0.0, 0.0), i64::MIN);
    for (t, f, th, fa) in events {
        if last != i64::MIN && t > last && flying == 0 {
            let dt = (t - last) as f64 / 1000.0;
            if throttle > 0 {
                out.0 += dt;
            } else if failure > 0 {
                out.1 += dt;
            }
        }
        last = t;
        (flying, throttle, failure) = (flying + f, throttle + th, failure + fa);
    }
    out
}

/// Under this share the limit named is one among others: a second within
/// [`NEAR`] of it is named too.
const STANDS_OUT: f64 = 0.5;
const NEAR: f64 = 0.1;
/// About one request at a time.
const ONE_AT_A_TIME: f64 = 1.5;
/// Of the waiting with the client's most in flight (nine tenths of its
/// peak, four at least), what says its pool is full: requests queue.
const QUEUED: f64 = 0.5;
/// Of the time with requests in flight, what they waited for the program,
/// that says more of them at once would only wait longer for it.
const FOR_PROGRAM: f64 = 0.25;

/// What limits the run ([`Limit`]); none when it sent nothing. `waits` is
/// each request's part of the waiting, `orders` its timeline's; a run whose
/// times are to the second (an imported log's) is `unknown`.
pub(crate) fn limit(
    records: &[Record],
    waits: &[f64],
    orders: Option<&Orders>,
    profile: &Profile,
    summary: &crate::summary::Summary,
    header: &crate::run::RunHeader,
) -> Option<Limit> {
    if records.is_empty() {
        return None;
    }
    let wall_ms = summary.wall_ms().max(profile.in_flight_ms);
    // several services' requests (a trace, a log): no one program's time
    let several = crate::program::several(header, records);
    let known = !header.whole_seconds && profile.timed && several.is_none();
    let (Some(orders), true) = (orders, known) else {
        let why = match several {
            Some(_) if !header.whole_seconds && profile.timed => "several",
            _ => "untimed",
        };
        let t = match (why, several) {
            ("several", Some(n)) => p("limit.several", &[("n", n.to_string())]),
            _ => p("limit.untimed", &[]),
        };
        let phrases: Vec<Phrase> = std::iter::once(t)
            .chain(crate::episode::expired_note(records, header))
            .collect();
        return Some(Limit {
            kind: "unknown",
            share: 0.0,
            ms: 0.0,
            wall_ms,
            second: None,
            why: Some(why),
            parts: Parts::default(),
            basis: DERIVED,
            text: crate::phrase::en(&phrases),
            phrases,
            at_once: None,
            fixes: Vec::new(),
            queued_ms: 0.0,
            queued_at: None,
        });
    };
    // the SDK's backoff between the attempts of one call is the throttle's,
    // or the failure's, not the program's own work
    let program_ms = (wall_ms - profile.in_flight_ms).max(0.0);
    let (backoff_throttled, backoff_failed) = backoff_ms(records);
    let backoff = (backoff_throttled + backoff_failed).min(program_ms);
    let scale = if backoff_throttled + backoff_failed > 0.0 {
        backoff / (backoff_throttled + backoff_failed)
    } else {
        0.0
    };
    let mut parts = Parts {
        program_ms: program_ms - backoff,
        throttled_ms: backoff_throttled * scale,
        failed_ms: backoff_failed * scale,
        ..Parts::default()
    };
    let mut unsplit = 0.0;
    for (r, &w) in records.iter().zip(waits) {
        if is_throttle(r) {
            parts.throttled_ms += w;
        } else if crate::summary::is_failure(r) {
            parts.failed_ms += w;
        } else {
            if r.latency_ms > 0.0 {
                let s = r.split();
                let part = w / r.latency_ms;
                parts.program_in_ms += part * s.program;
                parts.first_byte_ms += part * s.store;
                parts.transfer_ms += part * s.transfer;
            } else {
                parts.first_byte_ms += w;
            }
            if r.first_byte_ms.get().is_none() {
                unsplit += w;
            }
        }
    }
    parts.program_ms += parts.program_in_ms;
    // every request failed: why, in place of what limits it, said once
    // here for the CLI, the app and `-f json` alike (40.0: the JSON said
    // `program`, and the CLI and the app each filtered it)
    if let Some((why, mut phrases)) = every_failed(records, header) {
        phrases.extend(crate::episode::expired_note(records, header));
        let ms = parts.failed_ms + parts.throttled_ms;
        let round = |v: f64| (v * 10.0).round() / 10.0;
        let text = crate::phrase::en(&phrases)
            .trim_start_matches([' ', '·'])
            .to_string();
        return Some(Limit {
            kind: "failed",
            share: if wall_ms > 0.0 {
                (ms / wall_ms * 1000.0).round() / 1000.0
            } else {
                0.0
            },
            ms: round(ms),
            wall_ms: round(wall_ms),
            second: None,
            why: Some(why),
            parts: Parts {
                program_ms: round(parts.program_ms),
                program_in_ms: round(parts.program_in_ms),
                first_byte_ms: round(parts.first_byte_ms),
                transfer_ms: round(parts.transfer_ms),
                throttled_ms: round(parts.throttled_ms),
                failed_ms: round(parts.failed_ms),
            },
            basis: DERIVED,
            text,
            phrases,
            at_once: None,
            fixes: Vec::new(),
            queued_ms: 0.0,
            queued_at: None,
        });
    }
    let mut ranked = [
        ("program", parts.program_ms),
        ("firstByte", parts.first_byte_ms),
        ("transfer", parts.transfer_ms),
        ("throttled", parts.throttled_ms),
        ("failed", parts.failed_ms),
    ];
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (top, ms) = ranked[0];
    let share = |ms: f64| if wall_ms > 0.0 { ms / wall_ms } else { 0.0 };
    let pct = |ms: f64| ((share(ms) * 100.0).round() as usize).min(100).to_string();
    let time = sonde_fmt::duration;
    let n = records.len();
    let mut kind = top;
    let mut at_once = None;
    let mut queued_ms = 0.0;
    // the client's most at once, its requests queued for its pool
    let mut queued_at = None;
    let mut judged = None;
    // requests out that wait for the program, not the store: more of them at
    // once get no more done
    let inside = parts.program_in_ms + parts.first_byte_ms + parts.transfer_ms;
    let for_program = parts.program_in_ms >= inside * FOR_PROGRAM && inside > 0.0;
    let mut phrase = match top {
        // much of it with requests in flight that waited for it: said, as
        // more of them at once would not help
        "program" if parts.program_in_ms >= ms * 0.2 => p(
            "limit.program.in",
            &[
                ("pct", pct(ms)),
                ("time", time(ms)),
                ("in", time(parts.program_in_ms)),
            ],
        ),
        "program" => p("limit.program", &[("pct", pct(ms)), ("time", time(ms))]),
        "transfer" => {
            let bytes = summary.bytes_up + summary.bytes_down;
            let rate = if ms > 0.0 {
                sonde_fmt::bytes((bytes as f64 * 1000.0 / ms) as u64)
            } else {
                "—".into()
            };
            p(
                "limit.transfer",
                &[
                    ("pct", pct(ms)),
                    ("size", sonde_fmt::bytes(bytes)),
                    ("rate", rate),
                ],
            )
        }
        "throttled" => p("limit.throttled", &[("pct", pct(ms)), ("time", time(ms))]),
        "failed" => p("limit.failed", &[("pct", pct(ms)), ("time", time(ms))]),
        _ => {
            let median = time(profile.p50_ms);
            // the store's own time: when the first byte came, or not recorded
            let store = |median: String| {
                if unsplit * 2.0 > ms {
                    p("limit.store", &[("pct", pct(ms)), ("median", median)])
                } else {
                    p("limit.firstByte", &[("pct", pct(ms)), ("median", median)])
                }
            };
            let peak = profile.peak_in_flight as i64;
            let full = (peak - peak / 10).max(4);
            // a run before offered a larger pool: held down to half (39.0)
            let held = header.pool_before.as_ref().is_some_and(|b| b.offered);
            let queued_share = if held { QUEUED / 2.0 } else { QUEUED };
            let mut queued = || {
                // (a pool's worth of requests after it filled: a few sent all at once wait for no place, 43.0)
                peak >= 4
                    && profile.in_flight_ms > 0.0
                    && began_after_full(records, orders, full) as i64 >= peak
                    && {
                        queued_ms = at_least_ms(records, orders, full);
                        queued_ms >= queued_share * profile.in_flight_ms
                    }
            };
            if n >= crate::signals::FEW && profile.mean_in_flight < ONE_AT_A_TIME {
                kind = "roundTrips";
                p(
                    "limit.roundTrips",
                    &[
                        ("pct", pct(ms)),
                        ("n", n.to_string()),
                        ("s", plural(n)),
                        ("median", median),
                    ],
                )
            } else if !for_program && queued() {
                // queued for the client's pool: its limit only when a larger
                // pool is offered; more at once read not to help, or a larger
                // pool made no faster, is the store's (40.0: "limited by the
                // client's concurrency" and "the store is the limit" in one line)
                at_once = crate::pool::at_once(profile);
                queued_at = Some(profile.peak_in_flight);
                let now_ms = crate::run::compared_ms(header, records).unwrap_or(profile.wall_ms);
                let j = crate::pool::judged(
                    at_once.as_ref(),
                    profile.peak_in_flight,
                    now_ms,
                    n,
                    header.pool_before.as_ref(),
                );
                judged = Some(j);
                if j == crate::pool::Judged::Offer {
                    kind = "concurrency";
                    p(
                        "limit.concurrency",
                        &[
                            ("pct", pct(ms)),
                            ("k", profile.peak_in_flight.to_string()),
                            ("median", median),
                        ],
                    )
                } else {
                    store(median)
                }
            } else {
                store(median)
            }
        }
    };
    if ms <= 0.0 {
        kind = "unknown";
        phrase = p("limit.nothing", &[]);
    }
    // most of what failed is an answer the program did not get: said so
    let unheard = (kind == "failed")
        .then(|| crate::signals::unheard(records))
        .flatten()
        .filter(|(_, waited)| *waited * 2.0 >= ms);
    if let Some((r, waited)) = unheard {
        phrase = p(
            "limit.unheard",
            &[
                ("pct", pct(ms)),
                ("kind", r.kind.to_string()),
                ("id", r.id.to_string()),
                ("answered", time(r.latency_ms - waited)),
                ("waited", time(waited)),
            ],
        );
    }
    let mut phrases = vec![phrase];
    // queued for the client's pool: whether more at once got more done,
    // and a larger pool than the run before's did
    let fixes = match judged {
        Some(crate::pool::Judged::Offer) => {
            crate::pool::fixes(records, at_once.as_ref(), profile.peak_in_flight)
        }
        _ => Vec::new(),
    };
    // 16, 4.5: a tenth only under ten
    let at = |v: Option<f64>| match v.unwrap_or(0.0) {
        v if v >= 10.0 => sonde_fmt::count(v.round() as u64),
        v => sonde_fmt::to_fixed(v, 1).trim_end_matches(".0").to_string(),
    };
    match (judged, at_once.as_ref()) {
        _ if kind == "unknown" => {}
        _ if for_program
            && matches!(kind, "program" | "firstByte")
            && profile.peak_in_flight >= 4
            && profile.mean_in_flight >= 2.0 =>
        {
            phrases.push(p(
                "limit.atOnce.program",
                &[
                    (
                        "pct",
                        format!("{:.0}", parts.program_in_ms * 100.0 / inside),
                    ),
                    ("n", profile.peak_in_flight.to_string()),
                ],
            ))
        }
        (Some(crate::pool::Judged::Store { at_once: was, ms }), _) => phrases.push(p(
            "limit.atOnce.store",
            &[
                ("was", was.to_string()),
                ("n", profile.peak_in_flight.to_string()),
                ("before", time(ms)),
            ],
        )),
        (Some(_), Some(a)) if a.reading == "rises" => phrases.push(p("limit.atOnce.rises", &[])),
        (Some(_), Some(a)) if a.reading == "flat" => phrases.push(p(
            "limit.atOnce.flat",
            &[("n", at(a.from)), ("rate", at(a.rate))],
        )),
        // held: the run before's said more at once would not help
        (Some(crate::pool::Judged::Not), a) => phrases.push(p(
            "limit.atOnce.held",
            &[(
                "n",
                at(a.and_then(|a| a.from)
                    .or(Some(profile.peak_in_flight as f64))),
            )],
        )),
        (Some(_), Some(a)) => phrases.push(p("limit.atOnce.narrow", &[("n", at(a.from))])),
        _ => {}
    }
    // no one limit: the next is said beside it
    let (next, next_ms) = ranked[1];
    let second = (kind != "unknown"
        && share(ms) < STANDS_OUT
        && next_ms > 0.0
        && share(next_ms) >= share(ms) - NEAR)
        .then_some(next);
    if let Some(next) = second {
        let key = match next {
            "program" => "limit.and.program",
            "firstByte" => "limit.and.firstByte",
            "transfer" => "limit.and.transfer",
            "throttled" => "limit.and.throttled",
            _ => "limit.and.failed",
        };
        phrases.push(p(key, &[("pct", pct(next_ms))]));
    }
    phrases.extend(crate::episode::expired_note(records, header));
    // (the demo store's times are said indicative once, on the time line)
    let round = |v: f64| (v * 10.0).round() / 10.0;
    Some(Limit {
        kind,
        share: (share(ms) * 1000.0).round() / 1000.0,
        ms: round(ms),
        wall_ms: round(wall_ms),
        second,
        why: match kind {
            "unknown" => Some("nothing"),
            _ => unheard.map(|_| "unheard"),
        },
        parts: Parts {
            program_ms: round(parts.program_ms),
            program_in_ms: round(parts.program_in_ms),
            first_byte_ms: round(parts.first_byte_ms),
            transfer_ms: round(parts.transfer_ms),
            throttled_ms: round(parts.throttled_ms),
            failed_ms: round(parts.failed_ms),
        },
        basis: DERIVED,
        text: crate::phrase::en(&phrases),
        phrases,
        at_once: at_once.filter(|_| kind != "unknown"),
        fixes,
        queued_ms: if kind == "unknown" || queued_at.is_none() {
            0.0
        } else {
            round(queued_ms)
        },
        queued_at: queued_at.filter(|_| kind != "unknown"),
    })
}

/// Where a run's time went ([`Limit::parts`]), as [`limit`] reads it from
/// its records and header: none for a run that sent nothing, or whose
/// times are not known (an imported log's, to the second). What two runs
/// compared are split by ([`crate::profile::RunChange::limit`]).
pub fn parts(
    records: &[Record],
    profile: &Profile,
    header: &crate::run::RunHeader,
) -> Option<Parts> {
    if records.is_empty() || header.whole_seconds || !profile.timed {
        return None;
    }
    let summary = crate::summary::summarize_run(records, header);
    let waits = crate::profile::waits_ms(records);
    let orders = Orders::of(records);
    limit(records, &waits, Some(&orders), profile, &summary, header)
        .filter(|l| l.kind != "unknown")
        .map(|l| l.parts)
}

/// [`parts`] of a run as it is compared with another
/// ([`crate::profile::RunChange::limit`]): of the time it is compared by,
/// from its first request ([`crate::run::compared_ms`]), so that they add
/// up to `since.change.wallMs`. The program's own time before its first
/// request (an interpreter starting cold) is in neither (37.0: it was in
/// the parts, not in the time).
pub fn compared_parts(
    records: &[Record],
    profile: &Profile,
    header: &crate::run::RunHeader,
) -> Option<Parts> {
    if header.program_ms.is_none() || header.program_start.is_none() {
        return parts(records, profile, header);
    }
    let mut compared = header.clone();
    compared.program_ms = crate::run::compared_ms(header, records);
    parts(records, profile, &compared)
}

/// The store's codes for keys it does not take: sonde's, as it signs each
/// request again with the endpoint's.
pub const KEYS_REFUSED: [&str; 4] = [
    "InvalidAccessKeyId",
    "SignatureDoesNotMatch",
    "ExpiredToken",
    "InvalidToken",
];

/// Every request of the run failed (lookups that found nothing are no
/// failure): why, as [`Limit::why`] names it (`unreachable`, `refused`,
/// `keysRefused`, `noBucket`, `allFailed`), and as it is said: the store
/// never reached, else [`all_failed`]'s. None when some request went
/// through.
fn every_failed(
    records: &[Record],
    header: &crate::run::RunHeader,
) -> Option<(&'static str, Vec<Phrase>)> {
    if records.is_empty() || !records.iter().all(crate::summary::is_failure) {
        return None;
    }
    if let Some(u) =
        crate::signals::unreachable_phrase(records, &header.url).filter(|u| u.key == "unreachable")
    {
        return Some(("unreachable", vec![u]));
    }
    let said = all_failed(records, header);
    let why = match said.first().map(|p| p.key) {
        Some("limit.refused") => "refused",
        Some("limit.keysRefused") => "keysRefused",
        Some("limit.noBucket") => "noBucket",
        _ => "allFailed",
    };
    if said.is_empty() {
        return Some((why, vec![p("limit.allFailed.none", &[])]));
    }
    Some((why, said))
}

/// Every request of the run failed: what for, as the store said it (37.0:
/// nothing said, a program that only met NoSuchBucket had no finding and
/// no word of why). A bucket not there is named, and on the demo store the
/// buckets it has. None said when no request has a code of the store's.
fn all_failed(records: &[Record], header: &crate::run::RunHeader) -> Vec<Phrase> {
    let code = |r: &Record| crate::episode::code_of(r).map(str::to_string);
    let missing: std::collections::BTreeSet<&str> = records
        .iter()
        .filter(|r| code(r).as_deref() == Some("NoSuchBucket"))
        .filter_map(|r| r.bucket.as_deref())
        .collect();
    // sonde's own proxy refused them (not signed, a policy): its reason,
    // which was only in each request's error body (39.0: "1 × refused by sonde")
    let refused = |r: &Record| {
        r.response_headers()
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("x-sonde-proxy"))
    };
    if records.iter().all(refused) {
        let why = records[0]
            .rare()
            .error_body
            .as_deref()
            .map(|b| {
                b.trim_start_matches("sonde refused the request: ")
                    .to_string()
            })
            .unwrap_or_default();
        return vec![p("limit.refused", &[("why", why)])];
    }
    // the store refused the keys sonde signed with: not the program's (sonde
    // signs each request again), where the program says only "the key you
    // provided" (39.0: said by `sonde run` alone, the app said nothing)
    let mut out = Vec::new();
    let codes: std::collections::BTreeSet<String> = records.iter().filter_map(code).collect();
    if header.endpoint != "demo"
        && !codes.is_empty()
        && codes.iter().all(|c| KEYS_REFUSED.contains(&c.as_str()))
    {
        let code: Vec<&str> = codes.iter().map(String::as_str).take(3).collect();
        out.push(p(
            "limit.keysRefused",
            &[
                ("code", code.join(", ")),
                ("endpoint", header.endpoint.clone()),
            ],
        ));
    } else if !missing.is_empty() && codes.iter().all(|c| c == "NoSuchBucket") {
        // (no bucket only when that is every code: one whose name was
        // invalid too is said by its codes, 40.0)
        let names: Vec<&str> = missing.into_iter().collect();
        out.push(p("limit.noBucket", &[("bucket", names.join(", "))]));
        if header.endpoint == "demo" {
            out.push(p("limit.demoBuckets", &[]));
        }
    } else {
        // (an answer that never came, or a 200 whose body was cut, has no
        // code: 38.0 said "(0)" and "(200)"; why is said elsewhere)
        let mut codes: Vec<String> = records
            .iter()
            .filter_map(|r| {
                code(r).or_else(|| r.status.filter(|&s| s >= 300).map(|s| s.to_string()))
            })
            .collect();
        codes.sort();
        codes.dedup();
        codes.truncate(3);
        if !codes.is_empty() {
            out.push(p("limit.allFailed", &[("code", codes.join(", "))]));
        }
    }
    out
}

// --- the slowest requests ---

/// Where the slowest requests' time went: the slowest hundredth (five at
/// least) of a run of [`TAIL_RUN`] or more, each request's own time split
/// into waiting for its first byte (the connection, TLS and the store's
/// own time: sonde does not time them apart), moving its body, and failing
/// (an attempt throttled or failed, whole).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tail {
    pub requests: usize,
    /// The fastest of them.
    pub threshold_ms: f64,
    /// Their time at the store, added up, and its parts.
    pub ms: f64,
    pub first_byte_ms: f64,
    pub transfer_ms: f64,
    /// Besides it, waiting for the program: a body to come, an answer to be
    /// taken (52.0; in `ms` until 53.0).
    pub program_ms: f64,
    pub failed_ms: f64,
    /// Of requests that went well whose first byte is not recorded.
    pub unsplit_ms: f64,
    /// How many of them opened a new connection, when the run says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_connections: Option<usize>,
    /// The run's median request, beside them.
    pub median_ms: f64,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// The fewest requests a run's tail is read of.
pub const TAIL_RUN: usize = 50;
const TAIL_LEAST: usize = 5;

/// The run's tail ([`Tail`]); none for fewer than [`TAIL_RUN`] requests,
/// or a run whose times are not known.
pub fn tail(records: &[Record], profile: &Profile, timed: bool) -> Option<Tail> {
    use crate::signals::took_ms;
    let n = records.len();
    if !timed || !profile.timed || n < TAIL_RUN {
        return None;
    }
    let k = (n / 100).max(TAIL_LEAST);
    let mut order: Vec<u32> = (0..n as u32).collect();
    order.select_nth_unstable_by(k - 1, |a, b| {
        took_ms(&records[*b as usize]).total_cmp(&took_ms(&records[*a as usize]))
    });
    order.truncate(k);
    let (mut ms, mut first, mut transfer, mut failed, mut unsplit) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let mut program = 0.0;
    let mut threshold = f64::INFINITY;
    let mut opened = 0;
    for &i in &order {
        let r = &records[i as usize];
        let t = took_ms(r);
        threshold = threshold.min(t);
        ms += t;
        opened += r.opened_connection() as usize;
        if is_throttle(r) || crate::summary::is_failure(r) {
            failed += t;
            continue;
        }
        // (`took_ms` holds an absurd time down: its parts with it)
        let s = r.split();
        let part = if r.latency_ms > 0.0 {
            crate::signals::whole_ms(r) / r.latency_ms
        } else {
            0.0
        };
        program += s.program * part;
        transfer += s.transfer * part;
        match r.first_byte_ms.get() {
            Some(_) => first += s.store * part,
            None => unsplit += s.store * part,
        }
    }
    let marks = records.iter().any(|r| r.opened_connection());
    let pct = |v: f64| match ms > 0.0 {
        true => ((v * 100.0 / ms).round() as usize).to_string(),
        false => "0".into(),
    };
    let time = sonde_fmt::duration;
    let mut phrases = vec![p(
        "tail.split",
        &[
            ("n", k.to_string()),
            ("at", time(threshold)),
            ("median", time(profile.p50_ms)),
            ("fb", pct(first)),
            ("tr", pct(transfer)),
            ("fa", pct(failed)),
        ],
    )];
    if program > 0.0 && program >= ms * 0.05 {
        phrases.push(p("tail.program", &[("time", time(program))]));
    }
    if unsplit > 0.0 {
        phrases.push(p("tail.unsplit", &[("pct", pct(unsplit))]));
    }
    if marks && opened > 0 {
        phrases.push(p("tail.connections", &[("c", opened.to_string())]));
    }
    let round = |v: f64| (v * 10.0).round() / 10.0;
    Some(Tail {
        requests: k,
        threshold_ms: round(threshold),
        ms: round(ms),
        first_byte_ms: round(first),
        transfer_ms: round(transfer),
        program_ms: round(program),
        failed_ms: round(failed),
        unsplit_ms: round(unsplit),
        new_connections: marks.then_some(opened),
        median_ms: round(profile.p50_ms),
        basis: MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

// --- how far a prefix is from throttling ---

/// How far a busy prefix (a key's folder, three levels at most) is from
/// throttling, as a multiple of its load: S3's documented rate for one
/// prefix ([`crate::profile::READS_PER_PREFIX`], `WRITES_PER_PREFIX`) over
/// its busiest second (`scale.low`: bursts like it grown) and over its mean
/// second while busy (`scale.high`: its steady rate grown). Of a prefix the
/// store throttled already ([`THROTTLES_LEAST`] times or more), the rate it
/// throttled at stands for the documented one (`scale.high` 1): the median,
/// over its throttles, of the requests of the throttled one's kind started
/// in the second up to it ([`throttled_rate`]). S3 partitions keys as it sees fit and
/// does not say how; a busy prefix hints at a hot partition, it is no proof
/// of one: modelled.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Headroom {
    pub prefix: String,
    pub requests: usize,
    /// `reads` or `writes`: the kind most throttled; else the nearer its limit.
    pub of: &'static str,
    /// The most started in any one second, and the mean of the seconds it was busy.
    pub peak_per_second: usize,
    pub mean_per_second: f64,
    /// The rate it is held to: S3's documented one, or what it was throttled at.
    pub reference: f64,
    /// Requests the store throttled there.
    pub throttled: usize,
    /// The multiple of its load throttling would start at.
    pub scale: Range,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// The fewest requests a prefix is weighed with.
const HEADROOM_LEAST: usize = 20;
/// The prefixes said, nearest throttling first.
pub const HEADROOM_SAID: usize = 3;

/// The busiest prefixes' headroom ([`Headroom`]), nearest throttling
/// first; none for a run whose times are not known.
pub fn headroom(records: &[Record], timed: bool) -> Vec<Headroom> {
    use crate::profile::{
        READS_PER_PREFIX, WRITES_PER_PREFIX, is_read, peak_second, prefix_named, prefix_parts,
    };
    use std::collections::HashMap;
    if !timed {
        return Vec::new();
    }
    // reads, writes, the moments of throttles of each there
    type Times = (Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>);
    let mut per: HashMap<(&str, &str), Times> = HashMap::new();
    for r in records {
        let e = per.entry(prefix_parts(r)).or_default();
        let t = start_us(r);
        let throttled = crate::profile::throttled(r);
        if is_read(r) {
            e.0.push(t);
            if throttled {
                e.2.push(t);
            }
        } else {
            e.1.push(t);
            if throttled {
                e.3.push(t);
            }
        }
    }
    let mut out: Vec<Headroom> = Vec::new();
    for (place, (mut reads, mut writes, read_throttles, write_throttles)) in per {
        let requests = reads.len() + writes.len();
        if requests < HEADROOM_LEAST {
            continue;
        }
        reads.sort_unstable();
        writes.sort_unstable();
        let busy = |t: &[i64]| -> (usize, f64) {
            let mut seconds: Vec<i64> = t.iter().map(|us| us.div_euclid(1_000_000)).collect();
            seconds.dedup();
            let mean = t.len() as f64 / seconds.len().max(1) as f64;
            (peak_second(t), mean)
        };
        let (pr, mr) = busy(&reads);
        let (pw, mw) = busy(&writes);
        let nearer_reads =
            pr as f64 / READS_PER_PREFIX as f64 >= pw as f64 / WRITES_PER_PREFIX as f64;
        // throttled: of the kind most throttled, each throttle weighed
        // against requests of its own kind; else the nearer its limit
        let reads_of = match (read_throttles.len(), write_throttles.len()) {
            (0, 0) => nearer_reads,
            (r, w) => r > w || (r == w && nearer_reads),
        };
        let (of, peak, mean, documented, times, throttles) = match reads_of {
            true => (
                "reads",
                pr,
                mr,
                READS_PER_PREFIX as f64,
                &reads,
                &read_throttles,
            ),
            false => (
                "writes",
                pw,
                mw,
                WRITES_PER_PREFIX as f64,
                &writes,
                &write_throttles,
            ),
        };
        if peak == 0 {
            continue;
        }
        let throttled = read_throttles.len() + write_throttles.len();
        let prefix = prefix_named(place.0, place.1);
        let at = throttled_rate(
            &mut throttles
                .iter()
                .map(|t| started_in_second(times, *t))
                .collect::<Vec<_>>(),
        );
        let (reference, scale, phrases) = match at {
            None => {
                let scale = Range {
                    low: scale_round(documented / peak as f64),
                    high: scale_round(documented / mean.max(1e-9)),
                    basis: MODELLED,
                };
                // its busiest second and its steady rate alike: one figure
                let one = fmt_scale(scale.low) == fmt_scale(scale.high);
                let key = match (of, one) {
                    ("reads", false) => "headroom.reads",
                    ("reads", true) => "headroom.reads.one",
                    (_, false) => "headroom.writes",
                    (_, true) => "headroom.writes.one",
                };
                let mut phrases = vec![p(
                    key,
                    &[
                        ("prefix", prefix.clone()),
                        ("limit", sonde_fmt::count(documented as u64)),
                        ("low", fmt_scale(scale.low)),
                        ("high", fmt_scale(scale.high)),
                    ],
                )];
                // throttled, too few times to say at what rate
                if throttled > 0 {
                    phrases.push(p("headroom.throttled.few", &[("n", throttled.to_string())]));
                }
                (documented, scale, phrases)
            }
            Some(at) => {
                let scale = Range {
                    low: scale_round((at as f64 / peak as f64).min(1.0)),
                    high: 1.0,
                    basis: MODELLED,
                };
                let t = p(
                    "headroom.throttled",
                    &[
                        ("prefix", prefix.clone()),
                        ("n", throttled.to_string()),
                        ("rate", sonde_fmt::count(at as u64)),
                        ("s", plural(at)),
                        ("low", fmt_scale(scale.low)),
                    ],
                );
                (at as f64, scale, vec![t])
            }
        };
        out.push(Headroom {
            prefix,
            requests,
            of,
            peak_per_second: peak,
            mean_per_second: (mean * 100.0).round() / 100.0,
            reference,
            throttled,
            scale,
            text: crate::phrase::en(&phrases),
            phrases,
        });
    }
    out.sort_by(|a, b| {
        a.scale
            .low
            .total_cmp(&b.scale.low)
            .then(a.prefix.cmp(&b.prefix))
    });
    out.truncate(HEADROOM_SAID);
    out
}

/// The fewest throttles a rate they came at is said from: one retried in
/// a quiet second says nothing of the rate the store refuses.
pub const THROTTLES_LEAST: usize = 3;

/// Of `times` (µs, sorted: the starts of one prefix's requests of one
/// kind), those started in the second up to `t`, the one at `t` included.
pub(crate) fn started_in_second(times: &[i64], t: i64) -> usize {
    let to = times.partition_point(|x| *x <= t);
    let from = times.partition_point(|x| *x <= t - 1_000_000);
    (to - from).max(1)
}

/// The rate throttles came at, of the rates at each ([`started_in_second`]
/// of its own prefix and kind): their median, robust to a throttle or two
/// alone in a quiet second. None under [`THROTTLES_LEAST`].
pub(crate) fn throttled_rate(rates: &mut [usize]) -> Option<usize> {
    if rates.len() < THROTTLES_LEAST {
        return None;
    }
    rates.sort_unstable();
    let n = rates.len();
    Some(match n % 2 {
        1 => rates[n / 2],
        _ => (rates[n / 2 - 1] + rates[n / 2]).div_ceil(2),
    })
}

/// The rate a run's throttles came at ([`throttled_rate`]), each against
/// the requests of its own kind (reads, writes) at its own prefix.
pub(crate) fn throttles_rate(records: &[Record], is: &dyn Fn(&Record) -> bool) -> Option<usize> {
    use crate::profile::{is_read, prefix_parts};
    let mut per: std::collections::HashMap<((&str, &str), bool), (Vec<i64>, Vec<i64>)> =
        Default::default();
    for r in records {
        let e = per.entry((prefix_parts(r), is_read(r))).or_default();
        e.0.push(start_us(r));
        if is(r) {
            e.1.push(start_us(r));
        }
    }
    let mut rates = Vec::new();
    for (mut times, throttles) in per.into_values() {
        if throttles.is_empty() {
            continue;
        }
        times.sort_unstable();
        rates.extend(throttles.iter().map(|t| started_in_second(&times, *t)));
    }
    throttled_rate(&mut rates)
}

/// A multiple of a load as it is said and kept alike: two places under 1
/// (`0.04`), one under 10 (`1.6`), whole from 10 (`42`).
fn scale_round(v: f64) -> f64 {
    if v >= 10.0 {
        v.round()
    } else if v >= 1.0 {
        (v * 10.0).round() / 10.0
    } else {
        (v * 100.0).round() / 100.0
    }
}

/// A multiple of a load ([`scale_round`]): `0.04`, `1.6`, `42`, `3,500`.
fn fmt_scale(v: f64) -> String {
    let v = scale_round(v);
    if v >= 100.0 {
        sonde_fmt::count(v as u64)
    } else if v >= 10.0 {
        format!("{v:.0}")
    } else if v >= 1.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// Whether a prefix's headroom is near enough to say in a summary: it was
/// throttled, or a burst ten times its busiest second would be.
pub fn near(h: &Headroom) -> bool {
    h.throttled > 0 || h.scale.low < 10.0
}

// --- who sent what ---

/// The requests each place in the program's code sent (an imported log's
/// requester: `requesters`), with what they cost: requests, bytes each way,
/// their part of the waiting (attributed: a moment with eight in flight is
/// an eighth each's), failures, money, and the findings that name it among
/// their callers. The busiest [`crate::profile::CALLERS`], most waiting
/// first; `cut` when there were more.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ledger {
    pub callers: Vec<LedgerRow>,
    pub cut: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub requesters: bool,
    pub basis: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRow {
    pub place: String,
    pub requests: usize,
    pub bytes_up: u64,
    pub bytes_down: u64,
    /// Attributed ([`DERIVED`]).
    pub waited_ms: f64,
    pub errors: usize,
    pub cost: f64,
    pub findings: usize,
}

/// The run's ledger by caller ([`Ledger`]); none when no request names one.
pub fn ledger(
    profile: &Profile,
    findings: &[crate::episode::Observation],
    requesters: bool,
) -> Option<Ledger> {
    if profile.callers.is_empty() {
        return None;
    }
    let callers = profile
        .callers
        .iter()
        .map(|c| LedgerRow {
            place: c.place.clone(),
            requests: c.requests,
            bytes_up: c.bytes_up,
            bytes_down: c.bytes_down,
            waited_ms: (c.waited_ms * 10.0).round() / 10.0,
            errors: c.errors,
            cost: c.cost,
            findings: findings
                .iter()
                .filter(|o| o.callers.iter().any(|x| x.place == c.place))
                .count(),
        })
        .collect();
    Some(Ledger {
        callers,
        cut: profile.callers_cut,
        requesters,
        // counts and bytes are measured; the time is each request's attributed part
        basis: DERIVED,
    })
}

// --- a prediction against what was measured ---

/// How the time the findings a later run fixed were predicted to save
/// compares with what the run's time moved by: their attributed time and
/// modelled ranges added up, against the change measured (the earlier
/// run's time less the later's), within the program's run-to-run noise.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calibration {
    /// The findings fixed that were predicted to save time.
    pub findings: usize,
    /// Their attributed time ([`DERIVED`]) and modelled range, added up.
    pub predicted_ms: f64,
    pub predicted: Range,
    /// The run's time moved by, earlier less later ([`MEASURED`]): below 0, slower.
    pub measured_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise_ms: Option<f64>,
    /// Judged against the room of one run before, the program's noise not
    /// known yet (its second run): an answer to read again on the next run.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub provisional: bool,
    /// `within` the range (and its noise), `under` it (saved less than
    /// predicted), `over` it, `noise` (the change is within the runs'
    /// noise: not told apart). 36.0: never `unknown`; with no noise band
    /// known it is judged against the room of one run before, `provisional`.
    pub verdict: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// The calibration of a change ([`Calibration`]): none unless both runs are
/// of one program with the same command and workload, neither failed, and
/// a finding fixed was predicted to save time.
pub fn calibrate(
    c: &crate::profile::RunChange,
    findings: &[crate::fixloop::FindingChange],
) -> Option<Calibration> {
    use crate::fixloop::State;
    if !c.same_program
        || c.failed.is_some()
        || c.command_changed.is_some()
        || c.workload_changed.is_some()
        || c.requests.0 == 0
        || c.requests.1 == 0
    {
        return None;
    }
    let fixed: Vec<&crate::fixloop::Saving> = findings
        .iter()
        .filter(|f| f.state == State::Fixed && f.predicted.ms > 0.0)
        .map(|f| &f.predicted)
        .collect();
    if fixed.is_empty() {
        return None;
    }
    let ms: f64 = fixed.iter().map(|s| s.ms).sum();
    // (a finding kept before 34.9.0, or one whose chains could not be told,
    // has no range: its attributed time is both ends; a modelled 0–0 is none)
    let low: f64 = fixed
        .iter()
        .map(|s| {
            if s.modelled || s.high > 0.0 {
                s.low
            } else {
                s.ms
            }
        })
        .sum();
    let high: f64 = fixed
        .iter()
        .map(|s| {
            if s.modelled || s.high > 0.0 {
                s.high
            } else {
                s.ms
            }
        })
        .sum();
    let predicted = Range::ms(low, high);
    let measured = c.wall_ms.0 - c.wall_ms.1;
    // no band known (a program's second run): judged against the room
    // `check` allows one run's timing ([`crate::fixloop::band_ms`]), and
    // said to be provisional
    let provisional = c.noise_ms.is_none();
    let noise = crate::fixloop::band_ms(c);
    let verdict = if c.within_noise {
        "noise"
    } else if measured < predicted.low - noise {
        "under"
    } else if measured > predicted.high + noise {
        "over"
    } else {
        "within"
    };
    let time = sonde_fmt::duration;
    let n = fixed.len();
    let mut phrases = vec![p(
        if measured >= 0.0 {
            "calib.less"
        } else {
            "calib.more"
        },
        &[
            ("n", n.to_string()),
            ("s", plural(n)),
            ("low", time(predicted.low)),
            ("high", time(predicted.high)),
            ("ms", time(ms)),
            ("measured", time(measured.abs())),
        ],
    )];
    phrases.push(p(
        match verdict {
            "noise" => "calib.noise",
            "under" => "calib.under",
            "over" => "calib.over",
            // within it give or take the noise, said which (38.0: 188 ms
            // measured of 155 at most read "within the prediction")
            _ if measured > predicted.high => "calib.overNoise",
            _ if measured < predicted.low => "calib.underNoise",
            _ => "calib.within",
        },
        &[],
    ));
    if provisional {
        phrases.push(p("calib.provisional", &[]));
    }
    Some(Calibration {
        findings: n,
        predicted_ms: (ms * 10.0).round() / 10.0,
        predicted,
        measured_ms: (measured * 10.0).round() / 10.0,
        noise_ms: c.noise_ms,
        provisional,
        verdict,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn rec(id: u64, at_ms: i64, ms: f64, first: Option<f64>) -> Record {
        let mut r = Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(format!("in/k{id}").into()),
            status: Some(200),
            latency_ms: ms,
            response_bytes: Some(1000).into(),
            ..Default::default()
        };
        r.first_byte_ms = first.into();
        r
    }

    fn header() -> crate::run::RunHeader {
        let mut h =
            crate::run::RunHeader::new("e", "https://e", "r", Some("python3 etl.py".into()));
        h.program_ms = None;
        h
    }

    #[test]
    fn a_replay_times_each_chain_again_without_the_requests_that_go() {
        let replayed = |records: &[Record], part: &dyn Fn(usize) -> f64| {
            Chains::of(records, &Orders::of(records)).replayed(records, part)
        };
        // one after another, 10 ms of the program's own between: without the
        // second, the run's last answer comes its 100 ms earlier
        let one = vec![
            rec(1, 0, 100.0, None),
            rec(2, 110, 100.0, None),
            rec(3, 220, 100.0, None),
        ];
        assert_eq!(
            replayed(&one, &|i| (i == 1) as u8 as f64),
            Some((100.0, 100.0))
        );
        // its round trip alone (a third of it)
        let (low, _) = replayed(&one, &|i| if i == 1 { 1.0 / 3.0 } else { 0.0 }).unwrap();
        assert!((low - 100.0 / 3.0).abs() < 1e-3, "{low}");
        // two at once from the start: neither waited for the other, the run
        // ends with the one that stays
        let two = vec![rec(1, 0, 200.0, None), rec(2, 100, 200.0, None)];
        assert_eq!(replayed(&two, &|i| (i == 0) as u8 as f64), Some((0.0, 0.0)));
        assert_eq!(
            replayed(&two, &|i| (i == 1) as u8 as f64),
            Some((100.0, 100.0))
        );
        // out of order, the same
        let swapped = vec![two[1].clone(), two[0].clone()];
        assert_eq!(
            replayed(&swapped, &|i| (i == 0) as u8 as f64),
            Some((100.0, 100.0))
        );
        // two workers opened after a first request: they follow it
        let fork = vec![
            rec(1, 0, 100.0, None),
            rec(2, 101, 50.0, None),
            rec(3, 102, 50.0, None),
        ];
        assert_eq!(
            replayed(&fork, &|i| (i == 0) as u8 as f64),
            Some((100.0, 100.0))
        );
        // an SDK's retry follows its first attempt, whichever was answered last
        let mut retry = vec![
            rec(1, 0, 10.0, None),
            rec(2, 0, 30.0, None),
            rec(3, 40, 10.0, None),
        ];
        for i in [0, 2] {
            retry[i]
                .lists_mut()
                .request_headers
                .push(reqlog::Header::new("amz-sdk-invocation-id", "a"));
        }
        // without the first attempt, its retry comes 10 ms earlier, still after the 30 ms one
        assert_eq!(
            replayed(&retry, &|i| (i == 0) as u8 as f64),
            Some((0.0, 0.0))
        );
        // a request that took no time is timed as none
        let zero = vec![rec(1, 0, 0.0, None), rec(2, 0, 10.0, None)];
        assert_eq!(replayed(&zero, &|_| 1.0), Some((10.0, 10.0)));
    }

    fn profile_of(records: &[Record]) -> Profile {
        crate::profile::profile(records, &crate::profile::RequestPrices::default())
    }

    fn limit_of(records: &[Record], program_ms: Option<f64>) -> Limit {
        let mut h = header();
        h.program_ms = program_ms;
        let prof = profile_of(records);
        let s = crate::summary::summarize_run(records, &h);
        let waits = crate::profile::waits_ms(records);
        let o = Orders::of(records);
        limit(records, &waits, Some(&o), &prof, &s, &h).unwrap()
    }

    #[test]
    fn a_run_of_requests_one_after_another_is_limited_by_its_round_trips() {
        // 30 requests, one at a time, each 20 ms, its first byte at 18 ms
        let records: Vec<Record> = (0..30)
            .map(|i| rec(i + 1, i as i64 * 21, 20.0, Some(18.0)))
            .collect();
        let l = limit_of(&records, None);
        assert_eq!(l.kind, "roundTrips");
        assert!(l.share > 0.8, "{l:?}");
        assert!(l.text.contains("30 requests"), "{}", l.text);
        assert_eq!(l.basis, DERIVED);
        // the program's own time, when most of it is
        let l = limit_of(&records, Some(10_000.0));
        assert_eq!(l.kind, "program");
        assert!(l.share > 0.9);
    }

    #[test]
    fn bodies_moving_are_a_limit_of_transfer() {
        let records: Vec<Record> = (0..30)
            .map(|i| rec(i + 1, i as i64 * 101, 100.0, Some(5.0)))
            .collect();
        let l = limit_of(&records, None);
        assert_eq!(l.kind, "transfer");
        assert!(l.parts.transfer_ms > l.parts.first_byte_ms);
    }

    #[test]
    fn a_full_pool_is_the_clients_concurrency() {
        // eight at once, always, in waves: the pool never empties
        let records: Vec<Record> = (0..80)
            .map(|i| rec(i + 1, (i / 8) as i64 * 50, 50.0, Some(45.0)))
            .collect();
        let l = limit_of(&records, None);
        assert_eq!(l.kind, "concurrency", "{l:?}");
        assert!(l.text.contains("8 requests at once"), "{}", l.text);
        // queued for its pool: each SDK's larger one (38.0); eight at once
        // throughout, too little change to tell what more would buy
        let a = l.at_once.as_ref().unwrap();
        assert_eq!((a.reading, a.from), ("narrow", Some(8.0)));
        assert!(l.text.contains("about 8 at once throughout"), "{}", l.text);
        assert_eq!(l.fixes.len(), 5, "{l:?}");
        assert!(
            l.fixes
                .iter()
                .any(|f| f.code.contains("max_pool_connections=16"))
        );
        // not queued: neither
        let one: Vec<Record> = (0..30)
            .map(|i| rec(i + 1, i as i64 * 21, 20.0, Some(18.0)))
            .collect();
        let one = limit_of(&one, None);
        assert!(one.at_once.is_none() && one.fixes.is_empty(), "{one:?}");
    }

    /// 43.0: one object downloaded in 8 parts, all sent at once, was told to
    /// enlarge its pool: none of them had waited for a place in it.
    #[test]
    fn a_few_sent_all_at_once_queued_for_no_pool() {
        let burst = |n: u64| -> Vec<Record> {
            (0..n)
                .map(|i| {
                    rec(
                        i + 1,
                        (i / 8) as i64 * 50 + (i % 8) as i64,
                        48.0,
                        Some(45.0),
                    )
                })
                .collect()
        };
        for n in [8, 10] {
            let l = limit_of(&burst(n), None);
            assert_eq!(l.kind, "firstByte", "{n}: {}", l.text);
            assert!(l.fixes.is_empty() && l.queued_at.is_none(), "{n}: {l:?}");
        }
        // as many again took the places the first ones left: queued
        assert_eq!(limit_of(&burst(16), None).queued_at, Some(8));
    }

    /// Sixteen at once, each at the store for 5 ms after its body took 35 to
    /// come: the program's time, not the store's (52.0: 51.1 said "limited by
    /// waiting for the store's first byte: 100%"), and more at once no help.
    #[test]
    fn requests_that_wait_for_their_bodies_are_the_programs_time() {
        let mut records: Vec<Record> = (0..160)
            .map(|i| rec(i + 1, (i / 16) as i64 * 40, 40.0, Some(40.0)))
            .collect();
        let before = limit_of(&records, None);
        assert_ne!(before.kind, "program", "{}", before.text);
        for r in &mut records {
            r.waited.sending = 35.0;
        }
        let l = limit_of(&records, None);
        assert_eq!((l.kind, l.share), ("program", 0.875), "{}", l.text);
        assert_eq!((l.parts.program_ms, l.parts.program_in_ms), (350.0, 350.0));
        assert_eq!((l.parts.first_byte_ms, l.queued_at), (50.0, None));
        let keys: Vec<_> = l.phrases.iter().map(|p| p.key).collect();
        assert_eq!(keys, ["limit.program.in", "limit.atOnce.program"]);
        assert!(l.fixes.is_empty());
        // a quarter of it: the store is the limit still, and a larger pool is not offered
        for r in &mut records {
            r.waited.sending = 12.0;
        }
        let l = limit_of(&records, None);
        assert_eq!(l.kind, "firstByte", "{}", l.text);
        assert_eq!(l.phrases[1].key, "limit.atOnce.program");
        assert!(l.fixes.is_empty() && l.queued_at.is_none());
    }

    /// Waves of 4, 8 and 16 at once, each slower as more are in flight:
    /// the client at its most, and more at once got no more done.
    fn flat_waves() -> Vec<Record> {
        let (mut out, mut at, mut id) = (Vec::new(), 0i64, 0u64);
        for (k, waves) in [(4u64, 20), (8, 20), (16, 60)] {
            let ms = 12.5 * k as f64;
            for _ in 0..waves {
                for _ in 0..k {
                    id += 1;
                    out.push(rec(id, at, ms, Some(ms * 0.9)));
                }
                at += ms as i64;
            }
        }
        out
    }

    /// eval40 G6: "limited by the client's concurrency … requests queue for
    /// the client's pool · … a larger pool will not help (the store or the
    /// network is the limit)": two verdicts in one line. More at once that
    /// got no more done is the store's limit, as `obs.pool` reads it (none
    /// offered), and what the pool was is kept for the next run.
    #[test]
    fn a_full_pool_that_more_at_once_did_not_help_is_the_stores_limit() {
        let l = limit_of(&flat_waves(), None);
        assert_eq!(l.kind, "firstByte", "{}", l.text);
        assert_eq!(l.phrases[0].key, "limit.firstByte", "{}", l.text);
        assert!(!l.text.contains("client's concurrency"), "{}", l.text);
        assert!(l.text.contains("a larger pool will not help"), "{}", l.text);
        assert_eq!(l.at_once.as_ref().map(|a| a.reading), Some("flat"));
        assert!(l.fixes.is_empty(), "{l:?}");
        let tried = crate::pool::tried(Some(&l), &[]).expect("kept for the next run");
        assert_eq!((tried.at_once, tried.offered), (16, false));
        // the 8 at once of a run before said not to help: held, the store's
        let records: Vec<Record> = (0..80)
            .map(|i| rec(i + 1, (i / 8) as i64 * 50, 50.0, Some(45.0)))
            .collect();
        let mut h = header();
        h.pool_before = Some(crate::pool::Tried {
            at_once: 8,
            ms: 600.0,
            offered: false,
            requests: 0,
        });
        let prof = profile_of(&records);
        let s = crate::summary::summarize_run(&records, &h);
        let waits = crate::profile::waits_ms(&records);
        let o = Orders::of(&records);
        let l = limit(&records, &waits, Some(&o), &prof, &s, &h).unwrap();
        assert_eq!(l.kind, "firstByte", "{}", l.text);
        assert!(!l.text.contains("client's concurrency"), "{}", l.text);
        assert_eq!(l.phrases[1].key, "limit.atOnce.held", "{}", l.text);
        assert!(l.fixes.is_empty(), "{l:?}");
        let tried = crate::pool::tried(Some(&l), &[]).expect("held for the next run");
        assert_eq!((tried.at_once, tried.offered), (8, false));
    }

    #[test]
    fn throttles_and_failures_are_their_own_limits_and_a_close_second_is_named() {
        let mut records: Vec<Record> = (0..30)
            .map(|i| rec(i + 1, i as i64 * 21, 20.0, Some(18.0)))
            .collect();
        for r in records.iter_mut().take(14) {
            r.status = Some(503);
        }
        let l = limit_of(&records, None);
        assert_eq!(l.kind, "roundTrips");
        assert_eq!(l.second, Some("throttled"), "{l:?}");
        assert_eq!(l.phrases[1].key, "limit.and.throttled");
        for r in records.iter_mut().take(20) {
            r.status = Some(503);
        }
        assert_eq!(limit_of(&records, None).kind, "throttled");
    }

    /// eval41 A3: an SDK backing off 500 ms after each 503 SlowDown read
    /// "limited by your program's own work: 100%".
    #[test]
    fn an_sdks_backoff_between_attempts_is_the_throttles_not_the_programs() {
        let mut records = Vec::new();
        for call in 0..5u64 {
            let at = call as i64 * 520;
            let mut first = rec(call * 2 + 1, at, 5.0, Some(5.0));
            first.key = Some(format!("in/k{call}").into());
            first.status = Some(503);
            let mut again = rec(call * 2 + 2, at + 505, 10.0, Some(5.0));
            again.key = first.key.clone();
            records.push(first);
            records.push(again);
        }
        let l = limit_of(&records, Some(2600.0));
        assert_eq!(l.kind, "throttled", "{}", l.text);
        assert!(l.parts.throttled_ms > 2400.0, "{:?}", l.parts);
        assert!(l.parts.program_ms < 200.0, "{:?}", l.parts);
        // a 500 retried: the failure's
        for r in records.iter_mut().filter(|r| r.status == Some(503)) {
            r.status = Some(500);
        }
        let l = limit_of(&records, Some(2600.0));
        assert_eq!(l.kind, "failed", "{}", l.text);
        // with no retry, the time between is the program's own
        let alone: Vec<Record> = records
            .iter()
            .step_by(2)
            .cloned()
            .map(|mut r| {
                r.status = Some(200);
                r
            })
            .collect();
        assert_eq!(limit_of(&alone, Some(2600.0)).kind, "program");
    }

    #[test]
    fn an_untimed_run_says_it_cannot_tell() {
        let records = vec![rec(1, 0, 10.0, None)];
        let mut h = header();
        h.whole_seconds = true;
        let prof = profile_of(&records);
        let s = crate::summary::summarize_run(&records, &h);
        let l = limit(&records, &[10.0], None, &prof, &s, &h).unwrap();
        assert_eq!((l.kind, l.why), ("unknown", Some("untimed")));
        assert!(limit(&[], &[], None, &prof, &s, &h).is_none());
    }

    #[test]
    fn the_tail_says_where_its_time_went() {
        let mut records: Vec<Record> = (0..100)
            .map(|i| rec(i + 1, i as i64 * 21, 20.0, Some(10.0)))
            .collect();
        // the five slowest: four waited long for a first byte, one failed
        for (j, r) in records.iter_mut().take(5).enumerate() {
            r.latency_ms = 500.0;
            r.first_byte_ms = Some(450.0).into();
            if j == 0 {
                r.status = Some(500);
            }
        }
        let t = tail(&records, &profile_of(&records), true).unwrap();
        assert_eq!(t.requests, 5);
        assert_eq!(t.threshold_ms, 500.0);
        assert_eq!(t.failed_ms, 500.0);
        assert_eq!(t.first_byte_ms, 1800.0);
        assert_eq!(t.transfer_ms, 200.0);
        assert_eq!(t.new_connections, None);
        assert!(t.text.contains("72%"), "{}", t.text);
        assert!(tail(&records[..40], &profile_of(&records[..40]), true).is_none());
        assert!(tail(&records, &profile_of(&records), false).is_none());
    }

    #[test]
    fn a_prefix_is_weighed_against_s3s_documented_rate_and_what_throttled_it() {
        // 100 reads over 10 seconds, 25 in the busiest
        let mut records: Vec<Record> = (0..100)
            .map(|i| {
                let at = if i < 25 {
                    i * 10
                } else {
                    1000 + (i - 25) * 120
                };
                rec(i as u64 + 1, at, 5.0, None)
            })
            .collect();
        let h = headroom(&records, true);
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].prefix.as_str(), h[0].of), ("b/in/", "reads"));
        assert_eq!(h[0].peak_per_second, 25);
        assert_eq!(h[0].scale.low, 440.0);
        assert!(h[0].scale.high > h[0].scale.low);
        assert_eq!(h[0].scale.basis, MODELLED);
        assert!(!near(&h[0]));
        // throttled once: too few to say a rate, the documented one stands
        records[19].status = Some(503);
        let h = headroom(&records, true);
        assert_eq!((h[0].throttled, h[0].reference), (1, 11000.0));
        assert_eq!(h[0].scale.low, 440.0);
        assert!(near(&h[0]));
        assert!(h[0].text.contains("too few times"), "{}", h[0].text);
        // three times in its busiest second, at 20, 23 and 25 a second: the median
        records[22].status = Some(503);
        records[24].status = Some(503);
        let h = headroom(&records, true);
        assert_eq!(h[0].throttled, 3);
        assert_eq!(h[0].reference, 23.0);
        assert_eq!((h[0].scale.low, h[0].scale.high), (0.92, 1.0));
        assert!(
            h[0].text.contains("about 23 requests a second: ×0.92"),
            "{}",
            h[0].text
        );
        assert!(headroom(&records, false).is_empty());
    }

    #[test]
    fn the_ledger_says_what_each_caller_sent_and_which_findings_name_it() {
        let mut records: Vec<Record> = (0..6)
            .map(|i| rec(i + 1, i as i64 * 100, 50.0, Some(10.0)))
            .collect();
        for (i, r) in records.iter_mut().enumerate() {
            let place = if i < 4 {
                "etl/load.py:12 read"
            } else {
                "etl/load.py:30 put"
            };
            r.lists_mut().request_headers.push(reqlog::Header::new(
                sonde_proxy::callers::CALLER_HEADER,
                place,
            ));
            if i >= 4 {
                r.method = "PUT".into();
                r.kind = "PutObject".into();
                r.request_bytes = Some(300).into();
                r.response_bytes = None.into();
            }
        }
        records[5].status = Some(500);
        let prof = profile_of(&records);
        let mut o = crate::detect::said("warn", p("limit.untimed", &[]), vec![]);
        o.callers = vec![sonde_proxy::callers::Caller::at(
            "etl/load.py:12 read".into(),
            4,
        )];
        let l = ledger(&prof, &[o], false).unwrap();
        assert_eq!((l.cut, l.requesters, l.basis), (false, false, DERIVED));
        let read = &l.callers[0];
        assert_eq!(read.place, "etl/load.py:12 read");
        assert_eq!(
            (read.requests, read.bytes_down, read.bytes_up),
            (4, 4000, 0)
        );
        assert_eq!((read.waited_ms, read.errors, read.findings), (200.0, 0, 1));
        let put = &l.callers[1];
        assert_eq!(
            (put.requests, put.bytes_up, put.errors, put.findings),
            (2, 600, 1, 0)
        );
        assert!(ledger(&profile_of(&records[..0]), &[], false).is_none());
    }
}
