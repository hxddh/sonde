use std::collections::BTreeMap;

use super::*;
use crate::profile::start_us;

// what changed in a log (56.0): requests of a folder that took longer from
// a moment on, or for a time

/// A log's time is looked at in this many stretches, of ten minutes at the
/// least.
const STRETCHES: i64 = 96;
const STRETCH_US: i64 = 600_000_000;
/// The requests a stretch needs to have a median, the least stretches of a
/// slow time and of the time before it, and the requests of both.
const OF_ONE: usize = 5;
const SLOW: usize = 3;
const LEAST: usize = 30;
/// How many times as long is slower.
const TIMES: f64 = 1.8;

fn median(v: &mut [f64]) -> f64 {
    let at = v.len() / 2;
    *v.select_nth_unstable_by(at, f64::total_cmp).1
}

/// The folder a request is of: its bucket and its key's first folder.
fn top(r: &Record) -> Option<(&str, &str)> {
    let (b, k) = (r.bucket.as_deref()?, r.key.as_deref()?);
    Some((b, k.find('/').map_or("", |at| &k[..=at])))
}

/// What a request's time is held against: who sent it, and its size (by
/// fours: of 1 to 4 KiB, 4 to 16...).
fn like(r: &Record) -> (Option<&str>, u32) {
    let n = r.response_bytes.get().max(r.request_bytes.get());
    (
        r.requester().map(sonde_proxy::callers::role_of),
        n.map_or(0, |n| (n.max(1)).ilog2() / 2 + 1),
    )
}

/// Requests of one kind in one folder that took longer from a moment on, by
/// a log's times: each against others of its size and sender, so that larger
/// objects at night, or another job's turn, is no slower store
/// (`obs.slower`).
pub(super) fn slower(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    if records.first().is_none_or(|r| r.requester().is_none()) {
        return;
    }
    let span = |f: fn(i64, i64) -> i64| records.iter().map(start_us).reduce(f).unwrap_or(0);
    let (start, end) = (span(i64::min), span(i64::max));
    let stretch = ((end - start) / STRETCHES).max(STRETCH_US);
    let mut groups: BTreeMap<(&str, &str, &str), Vec<u32>> = BTreeMap::new();
    for (i, r) in records.iter().enumerate() {
        if matches!(r.status, Some(200..=299)) && r.latency_ms > 0.0 {
            if let Some((b, folder)) = top(r) {
                let of = groups.entry((b, folder, r.kind.as_str())).or_default();
                of.push(i as u32);
            }
        }
    }
    let mut found: Vec<(usize, Observation)> = Vec::new();
    for ((b, folder, kind), ids) in groups {
        if ids.len() < 2 * LEAST {
            continue;
        }
        // each as a multiple of what those like it took, all along
        let ms = |i: u32| crate::signals::took_ms(&records[i as usize]);
        let mut alike: HashMap<_, Vec<f64>> = HashMap::new();
        for i in &ids {
            (alike.entry(like(&records[*i as usize])).or_default()).push(ms(*i));
        }
        let alike: HashMap<_, f64> = (alike.into_iter())
            .filter(|(_, v)| v.len() >= OF_ONE)
            .map(|(k, mut v)| (k, median(&mut v).max(0.5)))
            .collect();
        let mut at: Vec<(i64, f64, u32)> = (ids.iter())
            .filter_map(|i| {
                let r = &records[*i as usize];
                Some((start_us(r), ms(*i) / alike.get(&like(r))?, *i))
            })
            .collect();
        at.sort_unstable_by_key(|x| (x.0, x.2));
        let mut medians: Vec<(usize, usize, f64)> = Vec::new();
        let mut from = 0;
        for of in at.chunk_by(|x, y| (x.0 - start) / stretch == (y.0 - start) / stretch) {
            if of.len() >= OF_ONE {
                let mut v: Vec<f64> = of.iter().map(|x| x.1).collect();
                medians.push((from, from + of.len(), median(&mut v)));
            }
            from += of.len();
        }
        if medians.len() < 2 * SLOW {
            continue;
        }
        // as it is most of its faster half of the time
        let mut all: Vec<f64> = medians.iter().map(|m| m.2).collect();
        all.sort_unstable_by(f64::total_cmp);
        let usual = all[all.len() / 4].max(1e-6);
        let slow: Vec<bool> = medians.iter().map(|m| m.2 >= TIMES * usual).collect();
        let Some((a, z)) = longest(&slow) else {
            continue;
        };
        // one time of it, nothing like it elsewhere, and a time before
        let elsewhere = (slow.iter().enumerate())
            .filter(|(i, s)| **s && !(a..=z).contains(i))
            .count();
        if a < SLOW || z + 1 - a < SLOW || elsewhere * 10 > medians.len() {
            continue;
        }
        // (to the request: where those before are fast and those after slow)
        let lo = medians[a - 1].0;
        let edge = |up: bool, lo: usize, hi: usize| -> usize {
            let high = |i: usize| (at[i].1 >= TIMES.sqrt() * usual) == up;
            let mut best = (0i64, lo);
            let mut sum = 0i64;
            for i in lo..hi {
                sum += if high(i) { -1 } else { 1 };
                if sum > best.0 {
                    best = (sum, i + 1);
                }
            }
            best.1
        };
        let first = edge(true, lo, medians[a].1).min(at.len() - 1);
        let over = medians.get(z + 1).map(|next| {
            let at = edge(false, medians[z].0, next.1);
            at.min(next.1)
        });
        let last = over.unwrap_or(at.len());
        if last <= first || last - first < LEAST || first < LEAST {
            continue;
        }
        // said of the sizes most of them have: the same before and while
        let during = &at[first..last];
        let mut sizes: HashMap<_, usize> = HashMap::new();
        for x in during {
            *sizes.entry(like(&records[x.2 as usize])).or_default() += 1;
        }
        let Some((most, _)) = sizes.into_iter().max_by_key(|(k, n)| (*n, *k)) else {
            continue;
        };
        let of = |part: &[(i64, f64, u32)]| -> Option<f64> {
            let mut v: Vec<f64> = (part.iter())
                .filter(|x| like(&records[x.2 as usize]) == most)
                .map(|x| ms(x.2))
                .collect();
            (v.len() >= OF_ONE).then(|| median(&mut v))
        };
        let (Some(was), Some(is)) = (of(&at[..first]), of(during)) else {
            continue;
        };
        if is < TIMES * was || is - was < 5.0 {
            continue;
        }
        let clock = super::when::clock;
        let mut o = warn(
            p(
                "obs.slower",
                &[
                    ("n", during.len().to_string()),
                    ("kind", kind.to_string()),
                    ("prefix", format!("{b}/{folder}")),
                    ("was", sonde_fmt::duration(was)),
                    ("is", sonde_fmt::duration(is)),
                    ("times", format!("{:.1}", is / was)),
                    ("from", clock(during[0].0)),
                    ("ops", kind.to_string()),
                ],
            ),
            ctx.of_records(&mut during.iter().map(|x| records[x.2 as usize].id)),
        )
        .weigh(during.len(), 0, ctx.total);
        o.phrases.push(match over {
            Some(_) => p(
                "obs.slower.until",
                &[("to", clock(during[during.len() - 1].0))],
            ),
            None => p("obs.slower.still", &[]),
        });
        o.text = crate::phrase::en(&o.phrases);
        found.push((during.len(), o));
    }
    found.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    out.extend(found.into_iter().take(ctx.most()).map(|(_, o)| o));
}

/// A folder that got slower, as it is drawn: the median of its requests over
/// the log, and the time it was slower for.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slowed {
    /// The kind of request, and the bucket and folder.
    pub kind: String,
    pub place: String,
    /// From the log's first request, as every time of a profile.
    pub from_ms: f64,
    pub to_ms: f64,
    /// Whether it still was at the log's end.
    pub still: bool,
    pub points: Vec<SlowedPoint>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlowedPoint {
    pub t_ms: f64,
    pub p50_ms: f64,
    pub n: usize,
}

/// The folder each `obs.slower` among `found` names, drawn.
pub fn drawn(records: &[Record], found: &[Observation]) -> Vec<Slowed> {
    let Some(start) = records.iter().map(start_us).min() else {
        return Vec::new();
    };
    let end = records.iter().map(start_us).max().unwrap_or(start);
    let stretch = ((end - start) / STRETCHES).max(STRETCH_US);
    let ms = |us: i64| (us - start) as f64 / 1000.0;
    let mut out = Vec::new();
    for o in found {
        let Some(said) = o.phrases.iter().find(|p| p.key == "obs.slower") else {
            continue;
        };
        let (kind, place) = (&said.args["kind"], &said.args["prefix"]);
        let mut of: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
        for r in records.iter().filter(|r| r.kind.as_str() == kind.as_str()) {
            if matches!(r.status, Some(200..=299))
                && r.latency_ms > 0.0
                && top(r).is_some_and(|(b, f)| {
                    place.strip_prefix(b).and_then(|p| p.strip_prefix('/')) == Some(f)
                })
            {
                let took = of.entry((start_us(r) - start) / stretch).or_default();
                took.push(crate::signals::took_ms(r));
            }
        }
        let points = (of.into_iter())
            .filter(|(_, v)| v.len() >= OF_ONE)
            .map(|(i, mut v)| SlowedPoint {
                t_ms: (i * stretch + stretch / 2) as f64 / 1000.0,
                n: v.len(),
                p50_ms: median(&mut v),
            })
            .collect();
        // (by the minute, as it says them)
        let until = o.phrases.iter().find(|p| p.key == "obs.slower.until");
        let (Some(from), to) = (
            super::when::read(&said.args["from"]),
            until.and_then(|p| super::when::read(&p.args["to"])),
        ) else {
            continue;
        };
        out.push(Slowed {
            kind: kind.to_string(),
            place: place.to_string(),
            from_ms: ms(from).max(0.0),
            to_ms: ms(to.unwrap_or(end)),
            still: to.is_none(),
            points,
        });
    }
    out
}

/// The longest run of `true`, a `false` alone within it let by.
fn longest(slow: &[bool]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut run: Option<(usize, usize)> = None;
    for (i, s) in slow.iter().enumerate() {
        if !s {
            continue;
        }
        run = match run {
            Some((a, z)) if i - z <= 2 => Some((a, i)),
            _ => Some((i, i)),
        };
        if run.map(|(a, z)| z - a) >= best.map(|(a, z)| z - a) {
            best = run;
        }
    }
    best
}
