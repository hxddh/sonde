//! Two logs compared by who sent what where (56.0): each sender's requests
//! of one kind to one folder, in both, and those that changed: gone, new,
//! refused, slower, many times as many.

use std::collections::BTreeMap;

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p};

/// Who, the bucket and its first folder, and the kind of request.
type Of = (String, String, String);

/// The requests of one sender, folder and kind in one log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sent {
    requests: usize,
    failed: usize,
    /// The median of those answered, by size (by fours), and how many.
    took: BTreeMap<u32, (f64, usize)>,
}

/// A log's requests by who sent them where, and how long it spans.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Senders {
    of: BTreeMap<Of, Sent>,
    ms: f64,
}

/// One sender, folder and kind in two logs, as it changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SenderChange {
    pub who: String,
    /// The bucket and its first folder.
    pub place: String,
    pub kind: String,
    /// `stopped`, `started`, `failing`, `recovered`, `slower`, `faster`,
    /// `more` or `fewer`.
    pub what: &'static str,
    pub requests: (usize, usize),
    pub failed: (usize, usize),
    /// The medians, of requests of one size: when both are known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_ms: Option<(f64, f64)>,
    pub text: String,
    pub phrases: Vec<Phrase>,
}

/// The requests it takes to speak of a change, the slower or faster, and
/// the many times as many.
const LEAST: usize = 30;
const SLOWER: f64 = 1.5;
const MANY: f64 = 3.0;
/// The changes said at most.
const MOST: usize = 12;

impl Senders {
    /// Those of an import's records; none of a program's run, whose callers
    /// are its lines.
    pub fn of(header: &crate::run::RunHeader, records: &[Record], ms: f64) -> Option<Senders> {
        if !crate::program::is_import(header.command.as_deref()) {
            return None;
        }
        let mut times: BTreeMap<Of, BTreeMap<u32, Vec<f64>>> = BTreeMap::new();
        let mut of: BTreeMap<Of, Sent> = BTreeMap::new();
        for r in records {
            let (Some(who), Some(b)) = (sonde_proxy::callers::caller(r), r.bucket.as_deref())
            else {
                continue;
            };
            let k = r
                .key
                .as_deref()
                .or_else(|| crate::episode::query(r, "prefix"));
            let k = k.unwrap_or("");
            let folder = k.find('/').map_or("", |at| &k[..=at]);
            let key = (who, format!("{b}/{folder}"), r.kind.to_string());
            let one = of.entry(key.clone()).or_default();
            one.requests += 1;
            if r.is_error() && !crate::summary::is_miss(r) && r.status != Some(412) {
                one.failed += 1;
            } else if matches!(r.status, Some(200..=299)) && r.latency_ms > 0.0 {
                let n = r.response_bytes.get().max(r.request_bytes.get());
                let size = n.map_or(0, |n| n.max(1).ilog2() / 2 + 1);
                let took = times.entry(key).or_default().entry(size).or_default();
                took.push(crate::signals::took_ms(r));
            }
        }
        for (key, sizes) in times {
            let took = sizes.into_iter().map(|(size, mut v)| {
                let (n, at) = (v.len(), v.len() / 2);
                (size, (*v.select_nth_unstable_by(at, f64::total_cmp).1, n))
            });
            if let Some(one) = of.get_mut(&key) {
                one.took = took.collect();
            }
        }
        Some(Senders { of, ms })
    }

    /// What changed from this log to the `later` one, the largest first.
    /// Counts are held against each log's length: half a day has half the
    /// requests.
    pub fn against(&self, later: &Senders) -> Vec<SenderChange> {
        let long = match self.ms > 0.0 && later.ms > 0.0 {
            true => later.ms / self.ms,
            false => 1.0,
        };
        // (two logs of different places have nothing to compare)
        if !self.of.keys().any(|k| later.of.contains_key(k)) {
            return Vec::new();
        }
        let none = Sent::default();
        let keys: std::collections::BTreeSet<&Of> = self.of.keys().chain(later.of.keys()).collect();
        let mut out: Vec<(usize, f64, SenderChange)> = Vec::new();
        for key in keys {
            let (a, b) = (
                self.of.get(key).unwrap_or(&none),
                later.of.get(key).unwrap_or(&none),
            );
            if a.requests.max(b.requests) < LEAST {
                continue;
            }
            // what the earlier log's would be over the later's length
            let due = a.requests as f64 * long;
            let share = |s: &Sent| s.failed as f64 / s.requests.max(1) as f64;
            // the size both have the most of
            let took = (a.took.iter())
                .filter_map(|(size, x)| Some((x.1.min(b.took.get(size)?.1), x.0, b.took[size].0)))
                .max_by_key(|x| x.0)
                .filter(|x| x.0 >= LEAST / 3);
            let times = took.map_or(1.0, |(_, x, y)| y.max(0.5) / x.max(0.5));
            let (x, y) = (share(a), share(b));
            let (rank, weight, what) = if b.requests == 0 && due >= LEAST as f64 {
                (0, due, "stopped")
            } else if b.failed >= LEAST / 3 && y >= 0.05 && y >= 3.0 * x {
                (0, b.failed as f64, "failing")
            } else if times >= SLOWER {
                (1, b.requests as f64, "slower")
            } else if a.requests > 0 && b.requests as f64 >= MANY * due.max(1.0) {
                (2, b.requests as f64 - due, "more")
            } else if due >= MANY * (b.requests as f64).max(1.0) {
                (2, due - b.requests as f64, "fewer")
            } else if a.requests == 0 {
                (3, b.requests as f64, "started")
            } else if a.failed >= LEAST / 3 && x >= 0.05 && x >= 3.0 * y {
                (4, a.failed as f64, "recovered")
            } else if times <= 1.0 / SLOWER {
                (4, b.requests as f64, "faster")
            } else {
                continue;
            };
            let median_ms = took.map(|(_, x, y)| (x, y));
            let n = |v: usize| sonde_fmt::count(v as u64);
            let mut args = vec![
                ("who", sonde_proxy::callers::named(&key.0).to_string()),
                ("kind", key.2.clone()),
                ("place", key.1.clone()),
                ("a", n(a.requests)),
                ("b", n(b.requests)),
            ];
            match what {
                "failing" | "recovered" => {
                    args.push(("fa", n(a.failed)));
                    args.push(("fb", n(b.failed)));
                }
                "slower" | "faster" => {
                    let (x, y) = median_ms.unwrap_or_default();
                    args.push(("was", sonde_fmt::duration(x)));
                    args.push(("now", sonde_fmt::duration(y)));
                }
                _ => {}
            }
            let phrase = p(
                match what {
                    "stopped" => "sender.stopped",
                    "started" => "sender.started",
                    "failing" | "recovered" => "sender.failed",
                    "slower" | "faster" => "sender.took",
                    _ => "sender.count",
                },
                &args,
            );
            let phrases = vec![phrase];
            out.push((
                rank,
                weight,
                SenderChange {
                    who: key.0.clone(),
                    place: key.1.clone(),
                    kind: key.2.clone(),
                    what,
                    requests: (a.requests, b.requests),
                    failed: (a.failed, b.failed),
                    median_ms,
                    text: crate::phrase::en(&phrases),
                    phrases,
                },
            ));
        }
        out.sort_by(|x, y| x.0.cmp(&y.0).then(y.1.total_cmp(&x.1)));
        out.into_iter().take(MOST).map(|x| x.2).collect()
    }
}
