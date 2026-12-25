//! The order a program's requests had to be in, and the order they were in:
//! of requests sent one after another, which could have gone at once and
//! which had to wait, and for what. What the advice to send them at once
//! rests on ([`crate::profile::Chain`]): a request waits for the write of
//! the key it reads or writes, for the page before it, for what named it.

use std::collections::HashMap;

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, plural};
use crate::profile::{CHAIN_CONCURRENCY, Chain, Wait};

/// The loops said, and the rounds of each; the rest together.
const LOOPS: usize = 8;
const ROUNDS: usize = 24;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    /// The requests sent one after another, of how many the run sent.
    pub requests: usize,
    pub of: usize,
    /// What they took, and what they take each sent as soon as what it
    /// waits for is answered, `concurrency` at once: modelled.
    pub now_ms: f64,
    pub at_once_ms: f64,
    pub concurrency: usize,
    /// Of `requests`, those that wait for one before them.
    pub waiting: usize,
    /// One line's requests of one kind and shape of key, the longest first.
    pub loops: Vec<Loop>,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Loop {
    pub kind: String,
    /// The shape of what they ask (`b/in/{n}.json`).
    pub on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub requests: usize,
    pub now_ms: f64,
    pub at_once_ms: f64,
    /// Round after round: each one's requests go at once, after the round
    /// before.
    pub rounds: Vec<Round>,
    /// The rounds past those in `rounds`.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_rounds: usize,
    /// What its requests wait for, the most first.
    pub waits: Vec<For>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub requests: usize,
    pub ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct For {
    /// `write`, `read`, `page`, `list`, `answer`, `source`, `upload`.
    #[serde(rename = "for")]
    pub what: Wait,
    pub requests: usize,
}

fn tenth(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

/// None where nothing went one after another.
pub(crate) fn order(
    records: &[Record],
    chains: &[Chain],
    by_id: &crate::episode::RecordsById,
) -> Option<Order> {
    #[derive(Default)]
    struct Of {
        requests: usize,
        now: f64,
        rounds: Vec<(usize, f64)>,
        waits: HashMap<Wait, usize>,
    }
    type Known = (Option<String>, String, String);
    let mut loops: HashMap<Known, Of> = HashMap::new();
    let mut in_time: Vec<&Chain> = chains.iter().collect();
    in_time.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
    for c in in_time {
        // (each request by its place in the chain: a million in one are 8 MB)
        let mut here: HashMap<Known, Vec<(u32, f32)>> = HashMap::new();
        for (i, id) in c.ids.iter().enumerate() {
            let Some(r) = by_id.get(id) else { continue };
            let known = (
                sonde_proxy::callers::edit_place(r),
                r.kind.to_string(),
                crate::detect::serial::shape(r),
            );
            let ms = r.latency_us().max(0) as f32 / 1000.0;
            here.entry(known).or_default().push((i as u32, ms));
        }
        for (known, mut of) in here {
            let l = loops.entry(known).or_default();
            l.requests += of.len();
            for &(i, ms) in &of {
                l.now += f64::from(ms);
                match c.waits[i as usize] {
                    Wait::Nothing => {}
                    wait => *l.waits.entry(wait).or_default() += 1,
                }
            }
            // (levels others' requests alone made are no rounds of this loop)
            let first = c.levels[of[0].0 as usize];
            let one = of.iter().any(|&(i, _)| c.levels[i as usize] != first)
                && crate::profile::waits_on_others(of.iter().filter_map(|&(i, _)| {
                    Some((by_id.get(&c.ids[i as usize])?, c.waits[i as usize]))
                }));
            let level = |i: u32| if one { 0 } else { c.levels[i as usize] };
            of.sort_unstable_by(|a, b| level(a.0).cmp(&level(b.0)).then(b.1.total_cmp(&a.1)));
            for round in of.chunk_by(|a, b| level(a.0) == level(b.0)) {
                let waves = round.iter().step_by(CHAIN_CONCURRENCY);
                l.rounds
                    .push((round.len(), waves.map(|x| f64::from(x.1)).sum()));
            }
        }
    }
    let requests: usize = loops.values().map(|l| l.requests).sum();
    if requests == 0 {
        return None;
    }
    let waiting: usize = loops.values().flat_map(|l| l.waits.values()).sum();
    let now: f64 = loops.values().map(|l| l.now).sum();
    let mut waits: HashMap<Wait, usize> = HashMap::new();
    for (w, n) in loops.values().flat_map(|l| &l.waits) {
        *waits.entry(*w).or_default() += n;
    }
    let fast: f64 = chains.iter().map(|c| c.at_once_ms).sum();
    let most = |waits: HashMap<Wait, usize>| -> Vec<For> {
        let mut out: Vec<For> = waits
            .into_iter()
            .map(|(what, requests)| For { what, requests })
            .collect();
        out.sort_by_key(|f| (std::cmp::Reverse(f.requests), f.what));
        out
    };
    let mut all: Vec<(Known, Of)> = loops.into_iter().collect();
    all.sort_by(|a, b| b.1.now.total_cmp(&a.1.now).then_with(|| a.0.cmp(&b.0)));
    let loops = all
        .into_iter()
        .take(LOOPS)
        .map(|((place, kind, on), l)| Loop {
            kind,
            on,
            place,
            requests: l.requests,
            now_ms: tenth(l.now),
            at_once_ms: tenth(l.rounds.iter().map(|x| x.1).sum()),
            more_rounds: l.rounds.len().saturating_sub(ROUNDS),
            rounds: l
                .rounds
                .into_iter()
                .take(ROUNDS)
                .map(|(requests, ms)| Round {
                    requests,
                    ms: tenth(ms),
                })
                .collect(),
            waits: most(l.waits),
        })
        .collect();
    let mut phrases = vec![p(
        "order.said",
        &[
            ("n", sonde_fmt::count(requests as u64)),
            ("of", sonde_fmt::count(records.len() as u64)),
            ("s", plural(records.len())),
            ("time", sonde_fmt::duration(tenth(now))),
            ("k", CHAIN_CONCURRENCY.to_string()),
            ("fast", sonde_fmt::duration(tenth(fast))),
        ],
    )];
    if waiting > 0 {
        let waits = most(waits);
        let n = sonde_fmt::count(waiting as u64);
        let key = match (waiting, waits.len()) {
            (1, _) => "order.waits.one",
            (_, 1) => "order.waits.all",
            _ => "order.waits",
        };
        phrases.push(p(key, &[("n", n)]));
        if let Some(f) = waits.first() {
            phrases.push(p(f.what.said(), &[]));
        }
    } else {
        phrases.push(p("order.free", &[]));
    }
    Some(Order {
        requests,
        of: records.len(),
        now_ms: tenth(now),
        at_once_ms: tenth(fast),
        concurrency: CHAIN_CONCURRENCY,
        waiting,
        loops,
        basis: crate::depth::MODELLED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(id: u64, key: &str) -> Record {
        Record {
            id,
            kind: "PutObject".into(),
            method: "PUT".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: 10.0,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 11)
                .unwrap(),
            ..Default::default()
        }
    }

    fn of(rs: &[Record]) -> Order {
        let by_id = crate::episode::RecordsById::of(rs);
        order(rs, &crate::profile::chains(rs), &by_id).unwrap()
    }

    #[test]
    fn a_key_written_again_waits_and_the_others_do_not() {
        // four keys, three times round
        let rs: Vec<Record> = (0..12).map(|i| put(i, &format!("s/{}", i % 4))).collect();
        let o = of(&rs);
        assert_eq!((o.requests, o.waiting, o.loops.len()), (12, 8, 1));
        let l = &o.loops[0];
        assert_eq!((l.now_ms, l.at_once_ms), (120.0, 30.0));
        assert_eq!(
            l.rounds.iter().map(|r| r.requests).collect::<Vec<_>>(),
            [4; 3]
        );
        assert_eq!((l.waits[0].what, l.waits[0].requests), (Wait::Write, 8));
    }

    #[test]
    fn keys_of_their_own_are_one_round() {
        let rs: Vec<Record> = (0..12).map(|i| put(i, &format!("s/{i}"))).collect();
        let o = of(&rs);
        assert_eq!((o.waiting, o.loops[0].rounds.len()), (0, 1));
        assert_eq!(o.loops[0].at_once_ms, 20.0);
    }
}
