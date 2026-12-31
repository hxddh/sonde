//! What decided how long a run took: from its end back to its start, each
//! request that the one after it waited for, and the program's own time
//! between them. A request that is not on this path can be made as fast as
//! one likes, and the run takes as long.
//!
//! What a request waited for is read from the times: the request answered
//! last before it was sent. So it is inferred, not seen ([`DERIVED`]): two
//! workers that never waited for each other are read as if one had. Its
//! parts add up to the whole run.

use std::collections::HashMap;

use reqlog::Record;
use serde::Serialize;

use crate::depth::DERIVED;
use crate::phrase::{Phrase, p, plural};
use crate::profile::{at_store_us, end_us, start_us};
use crate::why::Kind;

const GROUPS: usize = 8;
/// The slices its strip has: [`crate::why::Timeline`]'s.
const SLICES: usize = crate::why::SLICES;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Critical {
    /// The requests on it, of how many the run sent.
    pub requests: usize,
    pub of: usize,
    /// The run's time in those requests, and in the program: between them,
    /// and while one waited for it.
    pub request_ms: f64,
    pub own_ms: f64,
    /// Waiting before sending one again that had failed.
    pub retry_ms: f64,
    /// From the run's first request, as [`crate::why::Timeline`]: the
    /// first slice's start, and a slice's length.
    pub from_ms: f64,
    pub slice_ms: f64,
    /// Slice by slice, what most of it was: a place in `groups`, -1 the
    /// program itself, -2 a request of no group said, -3 waiting to send
    /// one again.
    pub strip: Vec<i32>,
    /// Its requests by operation and line, the ones that took most first.
    pub groups: Vec<Group>,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub kind: String,
    pub on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub requests: usize,
    pub ms: f64,
    /// Its part of the run.
    pub share: f64,
    /// The program's own time before them, each after what it waited for.
    pub own_ms: f64,
}

/// The requests on the path, by index, the first first.
fn path(records: &[Record]) -> Vec<u32> {
    // by when each was answered; a request is after another that was
    // answered no later than it was sent
    let of = |i: u32| &records[i as usize];
    let mut by_end: Vec<u32> = (0..records.len() as u32).collect();
    // (nearly in order already: no key a request is kept beside)
    by_end.sort_by_key(|&i| (end_us(of(i)), start_us(of(i))));
    // (kept at the list's own end, past what is still looked at: of a
    // million requests, no second list)
    let mut at = by_end.len();
    let mut kept = at;
    while at > 0 {
        let i = by_end[at - 1];
        kept -= 1;
        by_end[kept] = i;
        let sent = start_us(of(i));
        // (one of no length sent as another was answered comes before it once)
        at = by_end[..at - 1].partition_point(|&j| end_us(of(j)) <= sent);
    }
    by_end.drain(..kept);
    by_end
}

fn ms(us: i64) -> f64 {
    (us as f64 / 100.0).round() / 10.0
}

/// The path of a run between `from` and `to` (µs of the epoch), whose first
/// request was sent at `start`. None with fewer than two requests.
pub(crate) fn critical(
    records: &[Record],
    kinds: &[Kind],
    kind_of: &[i32],
    (from, start, to): (i64, i64, i64),
) -> Option<Critical> {
    if records.len() < 2 || to <= from {
        return None;
    }
    let path = path(records);
    let failed: HashMap<usize, usize> = crate::signals::retry_links(records)
        .iter()
        .map(|&(failure, retry)| (retry, failure))
        .collect();
    let mut waited = 0;
    #[derive(Default)]
    struct Of {
        requests: usize,
        us: i64,
        own: i64,
    }
    let mut names: HashMap<(i32, String, Option<String>), usize> = HashMap::new();
    let mut of: Vec<((i32, String, Option<String>), Of)> = Vec::new();
    // slice by slice, the time of each part
    let slice = (to - from) as f64 / SLICES as f64;
    #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    enum Part {
        Own,
        Wait,
        Of(usize),
    }
    let mut slices: Vec<HashMap<Part, f64>> = vec![HashMap::new(); SLICES];
    let mut part = |a: i64, b: i64, g: Part| {
        if b <= a {
            return;
        }
        let place = |us: i64| (us - from) as f64 / slice;
        let (a, b) = (place(a), place(b));
        let of = a as usize..(b.ceil() as usize).min(SLICES);
        for (s, slice) in slices.iter_mut().enumerate().take(of.end).skip(of.start) {
            *slice.entry(g).or_default() += b.min(s as f64 + 1.0) - a.max(s as f64);
        }
    };
    let mut t = from;
    for &i in &path {
        let r = &records[i as usize];
        let kind = kind_of.get(i as usize).copied().unwrap_or(-1);
        let key = (
            kind,
            match kind {
                -1 => r.kind.to_string(),
                _ => String::new(),
            },
            sonde_proxy::callers::caller(r),
        );
        let g = *names.entry(key.clone()).or_insert_with(|| {
            of.push((key, Of::default()));
            of.len() - 1
        });
        let (s, e) = (start_us(r).max(t), end_us(r).max(t).min(to));
        // (a retry waited since its failure was answered, not since then)
        let since = failed
            .get(&(i as usize))
            .map_or(s, |f| end_us(&records[*f]).clamp(t, s));
        part(t, since, Part::Own);
        part(since, s, Part::Wait);
        // (what of it waited for the program is the program's)
        let (a, b) = at_store_us(r);
        let (a, b) = (a.clamp(s, e), b.clamp(s, e));
        part(s, a, Part::Own);
        part(a, b, Part::Of(g));
        part(b, e, Part::Own);
        waited += s - since;
        let x = &mut of[g].1;
        x.requests += 1;
        x.us += b - a;
        x.own += since - t + (a - s) + (e - b);
        t = e;
    }
    part(t, to, Part::Own);
    let mut order: Vec<usize> = (0..of.len()).collect();
    order.sort_by_key(|&g| std::cmp::Reverse(of[g].1.us));
    let shown: HashMap<usize, i32> = order
        .iter()
        .take(GROUPS)
        .enumerate()
        .map(|(i, g)| (*g, i as i32))
        .collect();
    let strip = slices
        .into_iter()
        .map(|s| {
            s.into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
                .map_or(-1, |(g, _)| match g {
                    Part::Own => -1,
                    Part::Wait => -3,
                    Part::Of(g) => shown.get(&g).copied().unwrap_or(-2),
                })
        })
        .collect();
    let in_requests: i64 = of.iter().map(|g| g.1.us).sum();
    let all = (to - from) as f64;
    let groups: Vec<Group> = order
        .iter()
        .take(GROUPS)
        .map(|&g| {
            let ((kind, name, place), x) = &of[g];
            let k = kinds.get(*kind as usize);
            Group {
                kind: k.map_or_else(|| name.clone(), |k| k.kind.clone()),
                on: k.map_or_else(String::new, |k| k.on.clone()),
                place: place.clone(),
                requests: x.requests,
                ms: ms(x.us),
                share: (x.us as f64 / all * 1000.0).round() / 1000.0,
                own_ms: ms(x.own),
            }
        })
        .collect();
    let mut phrases = vec![p(
        "critical.requests",
        &[
            ("n", sonde_fmt::count(path.len() as u64)),
            ("of", sonde_fmt::count(records.len() as u64)),
            ("s", plural(records.len())),
            ("time", sonde_fmt::duration(ms(in_requests))),
            (
                "own",
                sonde_fmt::duration(ms(to - from - in_requests - waited)),
            ),
        ],
    )];
    if waited as f64 >= all * 0.01 {
        let time = sonde_fmt::duration(ms(waited));
        phrases.push(p("critical.waited", &[("time", time)]));
    }
    if let Some(g) = groups.first().filter(|g| g.share >= 0.1) {
        phrases.push(p(
            "critical.most",
            &[
                (
                    "what",
                    match g.on.is_empty() {
                        true => g.kind.clone(),
                        false => format!("{} {}", g.kind, g.on),
                    },
                ),
                ("pct", format!("{:.0}", g.share * 100.0)),
            ],
        ));
        phrases.extend(
            g.place
                .iter()
                .map(|x| p("critical.at", &[("place", x.clone())])),
        );
    }
    Some(Critical {
        requests: path.len(),
        of: records.len(),
        request_ms: ms(in_requests),
        own_ms: ms(to - from - in_requests - waited),
        retry_ms: ms(waited),
        from_ms: ms(from - start),
        slice_ms: slice / 1000.0,
        strip,
        groups,
        basis: DERIVED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(id: u64, at: i64, ms: f64) -> Record {
        Record {
            id,
            kind: "GetObject".into(),
            status: Some(200),
            latency_ms: ms,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            ..Default::default()
        }
    }

    fn of(rs: &[Record], from: i64, to: i64) -> Critical {
        let base = 1_700_000_000_000_000;
        let at = |ms: i64| base + ms * 1000;
        critical(rs, &[], &[], (at(from), at(0), at(to))).unwrap()
    }

    #[test]
    fn of_requests_at_once_only_the_slowest_decides_how_long_it_took() {
        // three at once, the second the slowest; then one more
        let rs = [
            get(1, 0, 10.0),
            get(2, 0, 100.0),
            get(3, 0, 50.0),
            get(4, 120, 30.0),
        ];
        let ids: Vec<u64> = path(&rs).iter().map(|&i| rs[i as usize].id).collect();
        assert_eq!(ids, [2, 4]);
        let c = of(&rs, -20, 160);
        assert_eq!((c.requests, c.of), (2, 4));
        // 20 before the first, 20 between, 10 after the last
        assert_eq!((c.request_ms, c.own_ms), (130.0, 50.0));
        assert_eq!((c.from_ms, c.strip.len()), (-20.0, SLICES));
        assert_eq!((c.strip[0], c.strip[40]), (-1, 0));
    }

    #[test]
    fn requests_in_turn_are_all_on_it_and_its_parts_are_the_whole_run() {
        let rs: Vec<Record> = (0..50).map(|i| get(i as u64, i * 10, 8.0)).collect();
        let c = of(&rs, 0, 500);
        assert_eq!((c.requests, c.request_ms, c.own_ms), (50, 400.0, 100.0));
    }

    #[test]
    fn the_wait_before_a_retry_is_not_the_programs_own_time() {
        let mut rs = [get(1, 0, 10.0), get(2, 110, 10.0), get(3, 150, 10.0)];
        rs[0].status = Some(503);
        let c = of(&rs, 0, 160);
        assert_eq!((c.request_ms, c.retry_ms, c.own_ms), (30.0, 100.0, 30.0));
        assert_eq!(c.strip[40], -3);
    }

    #[test]
    fn requests_of_no_length_at_one_instant_end() {
        let rs = [get(1, 0, 0.0), get(2, 0, 0.0), get(3, 0, 0.0)];
        assert_eq!(path(&rs).len(), 3);
    }
}
