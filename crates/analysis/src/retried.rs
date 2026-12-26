//! What a run's retries cost it: the time that went to attempts that failed
//! and to waiting to send them again, the bytes sent twice, and what the
//! store billed for them, by the operation and the line they are of.
//!
//! An attempt and its retry are told by [`crate::signals::retry_links`]. The
//! time lost is the run's own: that in which nothing was in flight but
//! attempts that were to fail and be sent again, or nothing at all but the
//! wait before one ([`Retried::lost_ms`]). A retry beside other work costs
//! the run none of it, however long it took ([`Retried::failed_ms`],
//! [`Retried::wait_ms`] say that).

use std::collections::{BTreeMap, HashMap};

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};
use crate::why::Kind;

/// The groups said, and the calls drawn, attempt by attempt.
const GROUPS: usize = 12;
const CHAINS: usize = 40;

/// The run's calls that were sent more than once.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retried {
    /// The calls sent again, the attempts beyond their first, and the calls
    /// that failed all the same.
    pub calls: usize,
    pub again: usize,
    pub gave_up: usize,
    /// The run's time with nothing in flight but what was retried.
    pub lost_ms: f64,
    /// In attempts that failed, and waiting before the next, summed.
    pub failed_ms: f64,
    pub wait_ms: f64,
    /// Bytes sent, or read, by attempts that failed.
    pub bytes: u64,
    /// What the store bills for them (none for a 5xx on S3).
    pub cost: f64,
    pub groups: Vec<Group>,
    /// The calls that took the longest from their first attempt to their
    /// last answer, in the order they began; `more` that are not here.
    pub chains: Vec<Chain>,
    #[serde(skip_serializing_if = "crate::retried::none")]
    pub more: usize,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

pub(crate) fn none(n: &usize) -> bool {
    *n == 0
}

/// Those of one operation, sent from one line, that failed alike.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub kind: String,
    pub on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// How its attempts failed the most: `503 SlowDown`, `500`, `no answer`.
    pub failed: String,
    pub calls: usize,
    pub again: usize,
    pub gave_up: usize,
    pub lost_ms: f64,
    pub failed_ms: f64,
    pub wait_ms: f64,
    pub cost: f64,
}

/// One call, from its first attempt to its last.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chain {
    /// Its place in `groups` (-1: none shown).
    pub group: i32,
    pub name: String,
    pub gave_up: bool,
    pub attempts: Vec<Attempt>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub id: u64,
    /// From the run's first request.
    pub at_ms: f64,
    pub ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
}

fn ms(us: i64) -> f64 {
    (us as f64 / 100.0).round() / 10.0
}

pub(crate) fn failed_as(r: &Record) -> String {
    let code = r.rare().error_body.as_deref().and_then(|b| {
        let at = b.find("<Code>")? + 6;
        Some(&b[at..at + b[at..].find("</Code>")?])
    });
    match (r.status, code) {
        (Some(s), Some(c)) => format!("{s} {c}"),
        (Some(s), None) => s.to_string(),
        (None, _) => "no answer".into(),
    }
}

/// The attempts of each call that was sent again, in order, by index.
pub(crate) fn chains(records: &[Record]) -> Vec<Vec<usize>> {
    let links = crate::signals::retry_links(records);
    let next: HashMap<usize, usize> = links.iter().copied().collect();
    let retry: std::collections::HashSet<usize> = links.iter().map(|l| l.1).collect();
    let mut firsts: Vec<usize> = links.iter().map(|l| l.0).collect();
    firsts.retain(|f| !retry.contains(f));
    firsts.sort_by_key(|&i| (start_us(&records[i]), records[i].id));
    firsts
        .into_iter()
        .map(|f| std::iter::successors(Some(f), |i| next.get(i).copied()).collect())
        .collect()
}

/// The time nothing was in flight but attempts to be sent again, or the
/// waits before one, by the call (its place in `chains`): shared evenly
/// where several were at once.
fn lost(records: &[Record], chains: &[Vec<usize>]) -> Vec<f64> {
    let mut out = vec![0.0; chains.len()];
    let mut of: HashMap<usize, usize> = HashMap::new();
    for (c, chain) in chains.iter().enumerate() {
        // (all but its last: that is the request the program needed)
        for &i in &chain[..chain.len() - 1] {
            of.insert(i, c);
        }
    }
    // (when, what else is in flight, a call held up from here, or to here)
    let mut events: Vec<(i64, i32, i32)> = Vec::new();
    for (i, r) in records.iter().enumerate() {
        if !of.contains_key(&i) && end_us(r) > start_us(r) {
            events.push((start_us(r), 1, 0));
            events.push((end_us(r), -1, 0));
        }
    }
    for (c, chain) in chains.iter().enumerate() {
        let from = start_us(&records[chain[0]]);
        let to = start_us(&records[chain[chain.len() - 1]]);
        if to > from {
            events.push((from, 0, c as i32 + 1));
            events.push((to, 0, -(c as i32) - 1));
        }
    }
    events.sort_unstable();
    let (mut other, mut held, mut last) = (0, std::collections::BTreeSet::new(), 0);
    for (t, flying, call) in events {
        if other == 0 && !held.is_empty() && t > last {
            let each = (t - last) as f64 / held.len() as f64;
            for c in &held {
                out[*c as usize - 1] += each;
            }
        }
        last = t;
        other += flying;
        match call {
            0 => {}
            c if c > 0 => {
                held.insert(c);
            }
            c => {
                held.remove(&-c);
            }
        }
    }
    out
}

/// What the retries of a run cost it: none where nothing was sent again.
/// `kind_of` is each record's operation (its place in `kinds`, -1 none).
pub(crate) fn retried(
    records: &[Record],
    kinds: &[Kind],
    kind_of: &[i32],
    prices: &crate::profile::RequestPrices,
    wall_ms: f64,
) -> Option<Retried> {
    let chains = chains(records);
    let start = records.iter().map(start_us).min()?;
    if chains.is_empty() {
        return None;
    }
    let lost = lost(records, &chains);
    #[derive(Default)]
    struct Of {
        calls: usize,
        again: usize,
        gave_up: usize,
        lost: f64,
        failed: i64,
        wait: i64,
        cost: f64,
        how: BTreeMap<String, usize>,
    }
    let mut all = Of::default();
    let mut bytes = 0;
    let mut groups: BTreeMap<(String, String, Option<String>), (Of, Vec<usize>)> = BTreeMap::new();
    let gave_up = |c: &[usize]| crate::summary::is_failure(&records[c[c.len() - 1]]);
    for (c, chain) in chains.iter().enumerate() {
        let first = &records[chain[0]];
        let kind = kind_of.get(chain[0]).and_then(|k| kinds.get(*k as usize));
        let key = (
            kind.map_or_else(|| first.kind.to_string(), |k| k.kind.clone()),
            kind.map_or_else(
                || first.bucket.as_deref().unwrap_or_default().to_string(),
                |k| k.on.clone(),
            ),
            sonde_proxy::callers::caller(first),
        );
        let (g, mine) = groups.entry(key).or_default();
        mine.push(c);
        let mut one = Of {
            calls: 1,
            again: chain.len() - 1,
            gave_up: usize::from(gave_up(chain)),
            lost: lost[c],
            ..Default::default()
        };
        for w in chain.windows(2) {
            let (f, r) = (&records[w[0]], &records[w[1]]);
            one.failed += (end_us(f) - start_us(f)).max(0);
            one.wait += (start_us(r) - end_us(f)).max(0);
            one.cost += crate::profile::price(f, prices);
            bytes += f.request_bytes.get().unwrap_or(0) + f.response_bytes.get().unwrap_or(0);
            *g.how.entry(failed_as(f)).or_default() += 1;
        }
        for x in [&mut all, g] {
            x.calls += 1;
            x.again += one.again;
            x.gave_up += one.gave_up;
            x.lost += one.lost;
            x.failed += one.failed;
            x.wait += one.wait;
            x.cost += one.cost;
        }
    }
    let us = |v: f64| ms(v.round() as i64);
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by(|a, b| {
        let of = |g: &Of| (g.lost, (g.failed + g.wait) as f64);
        let ((la, ta), (lb, tb)) = (of(&a.1.0), of(&b.1.0));
        lb.total_cmp(&la).then(tb.total_cmp(&ta))
    });
    let mut in_group = vec![-1; chains.len()];
    let groups: Vec<Group> = groups
        .into_iter()
        .take(GROUPS)
        .enumerate()
        .map(|(i, ((kind, on, place), (g, mine)))| {
            mine.iter().for_each(|c| in_group[*c] = i as i32);
            Group {
                kind,
                on,
                place,
                failed: g
                    .how
                    .into_iter()
                    .rev()
                    .max_by_key(|(_, n)| *n)
                    .map_or_else(String::new, |(h, _)| h),
                calls: g.calls,
                again: g.again,
                gave_up: g.gave_up,
                lost_ms: us(g.lost),
                failed_ms: ms(g.failed),
                wait_ms: ms(g.wait),
                cost: g.cost,
            }
        })
        .collect();
    // the longest, then as they began
    let took = |c: &[usize]| end_us(&records[c[c.len() - 1]]) - start_us(&records[c[0]]);
    let mut shown: Vec<usize> = (0..chains.len()).collect();
    shown.sort_by_key(|&c| std::cmp::Reverse(took(&chains[c])));
    shown.truncate(CHAINS);
    shown.sort_unstable();
    let more = chains.len() - shown.len();
    let shown = shown
        .into_iter()
        .map(|c| Chain {
            group: in_group[c],
            name: {
                let r = &records[chains[c][0]];
                match r.key.as_deref().or(r.bucket.as_deref()) {
                    Some(on) => format!("{} {on}", r.kind),
                    None => r.kind.to_string(),
                }
            },
            gave_up: gave_up(&chains[c]),
            attempts: chains[c]
                .iter()
                .map(|&i| &records[i])
                .map(|r| Attempt {
                    id: r.id,
                    at_ms: ms(start_us(r) - start),
                    ms: ms(end_us(r) - start_us(r)),
                    status: r.status,
                })
                .collect(),
        })
        .collect();
    let lost_ms = us(all.lost);
    let mut phrases = vec![p(
        "retried.calls",
        &[
            ("n", sonde_fmt::count(all.calls as u64)),
            ("s", plural(all.calls)),
            ("again", sonde_fmt::count(all.again as u64)),
            ("times", plural(all.again)),
        ],
    )];
    // (under a hundredth of the run, or a millisecond, it cost it nothing to speak of)
    phrases.push(match lost_ms >= 1.0 && lost_ms >= wall_ms * 0.01 {
        true => p(
            "retried.lost",
            &[
                ("time", sonde_fmt::duration(lost_ms)),
                (
                    "pct",
                    format!("{:.0}", lost_ms * 100.0 / wall_ms.max(lost_ms)),
                ),
            ],
        ),
        false => p("retried.beside", &[]),
    });
    if let Some(g) = groups.first().filter(|_| groups.len() > 1)
        && let Some(place) = &g.place
    {
        phrases.push(p("retried.most", &[("place", place.clone())]));
    }
    if all.gave_up > 0 {
        phrases.push(p(
            "retried.gaveUp",
            &[("n", sonde_fmt::count(all.gave_up as u64))],
        ));
    }
    Some(Retried {
        calls: all.calls,
        again: all.again,
        gave_up: all.gave_up,
        lost_ms,
        failed_ms: ms(all.failed),
        wait_ms: ms(all.wait),
        bytes,
        cost: all.cost,
        groups,
        chains: shown,
        more,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(id: u64, key: &str, status: u16, at: i64, ms: f64) -> Record {
        Record {
            id,
            kind: "PutObject".into(),
            method: "PUT".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(status),
            latency_ms: ms,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            request_bytes: Some(10).into(),
            ..Default::default()
        }
    }

    fn of(records: &[Record]) -> Option<Retried> {
        retried(records, &[], &[], &Default::default(), 1000.0)
    }

    #[test]
    fn a_call_sent_three_times_costs_its_failures_and_its_waits() {
        // 0–10 fails, 110–120 fails, 320–330 goes through
        let rs = [
            put(1, "a", 503, 0, 10.0),
            put(2, "a", 503, 110, 10.0),
            put(3, "a", 200, 320, 10.0),
        ];
        let r = of(&rs).unwrap();
        assert_eq!((r.calls, r.again, r.gave_up), (1, 2, 0));
        assert_eq!((r.lost_ms, r.failed_ms, r.wait_ms), (320.0, 20.0, 300.0));
        assert_eq!((r.bytes, r.chains[0].attempts.len()), (20, 3));
        assert_eq!(r.groups[0].failed, "503");
        assert!(r.text.contains("320 ms"), "{}", r.text);
    }

    #[test]
    fn a_retry_beside_other_work_costs_the_run_none_of_it() {
        let rs = [
            put(1, "a", 503, 0, 10.0),
            put(2, "big", 200, 0, 500.0),
            put(3, "a", 200, 110, 10.0),
        ];
        let r = of(&rs).unwrap();
        assert_eq!((r.lost_ms, r.wait_ms), (0.0, 100.0));
        assert_eq!(r.phrases[1].key, "retried.beside");
    }

    #[test]
    fn two_held_up_at_once_share_the_time_they_lost() {
        let rs = [
            put(1, "a", 503, 0, 10.0),
            put(2, "b", 503, 0, 10.0),
            put(3, "a", 200, 100, 10.0),
            put(4, "b", 200, 100, 10.0),
        ];
        let r = of(&rs).unwrap();
        assert_eq!((r.calls, r.lost_ms), (2, 100.0));
        assert_eq!(r.groups.iter().map(|g| g.lost_ms).sum::<f64>(), 100.0);
    }

    #[test]
    fn a_call_that_failed_to_its_end_was_given_up_and_a_run_without_retries_says_nothing() {
        let r = of(&[put(1, "a", 503, 0, 10.0), put(2, "a", 503, 110, 10.0)]).unwrap();
        assert_eq!((r.gave_up, r.chains[0].gave_up), (1, true));
        assert_eq!(of(&[put(1, "a", 200, 0, 10.0)]), None);
    }
}
