//! A run's requests split by one dimension (`sonde show --by`, the
//! app's Group by): the operations table's figures for each prefix, size,
//! caller, SDK, status or kind, and one sentence saying where the slow
//! and the costly requests concentrate.

use std::collections::{BTreeMap, HashMap};

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p};
use crate::profile::{RequestPrices, folder_of, percentile, prefix_for, prefix_groups, price};
use crate::summary::is_miss;

/// What the requests are split by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Dimension {
    Kind,
    Prefix,
    Size,
    Caller,
    Sdk,
    Status,
    /// The object: its bucket and key (hot keys).
    Key,
}

impl Dimension {
    pub const ALL: [Dimension; 7] = [
        Dimension::Kind,
        Dimension::Prefix,
        Dimension::Size,
        Dimension::Caller,
        Dimension::Sdk,
        Dimension::Status,
        Dimension::Key,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Dimension::Kind => "kind",
            Dimension::Prefix => "prefix",
            Dimension::Size => "size",
            Dimension::Caller => "caller",
            Dimension::Sdk => "sdk",
            Dimension::Status => "status",
            Dimension::Key => "key",
        }
    }

    pub fn parse(text: &str) -> Option<Dimension> {
        Dimension::ALL
            .into_iter()
            .find(|d| d.name().eq_ignore_ascii_case(text.trim()))
    }
}

/// One group of requests: the operations table's figures for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// The prefix, size band, caller, SDK, status or kind.
    pub key: String,
    /// The groups past the table's rows, folded into one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub other: bool,
    pub requests: usize,
    /// Failed requests (a lookup that found nothing is no failure).
    pub errors: usize,
    pub error_share: f64,
    /// Null when the run's requests are not timed (a CloudTrail file's):
    /// not 0 ms (39.0).
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    /// The program's waiting that was theirs ([`crate::profile::Group::waited_ms`]).
    pub waited_ms: f64,
    /// What they waited for the program ([`crate::profile::Group::program_ms`]).
    pub program_ms: f64,
    /// `waited_ms` over the run's waiting (the rows add up to 1).
    pub share: f64,
    pub cost: f64,
    pub cost_share: f64,
    /// Of them, slow requests (the run's slowest tenth).
    pub slow: usize,
    /// The bytes they sent and read: which prefix or caller moves the data.
    pub bytes_up: u64,
    pub bytes_down: u64,
}

/// A run split by one dimension.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Split {
    pub by: Dimension,
    /// The SDK that sent most requests (`boto3 1.44`), from their user agent.
    pub sdk: Option<String>,
    /// A request this slow or slower is slow: the run's p90 (0 when
    /// there are too few to say).
    pub slow_ms: f64,
    pub slow: usize,
    pub cost: f64,
    pub currency: String,
    /// Most waiting first; the rest folded into one `other` row last.
    pub rows: Vec<Row>,
    /// Where the slow and the costly requests concentrate, in a sentence
    /// (empty when nothing can be said).
    pub text: String,
    pub phrases: Vec<Phrase>,
}

/// Rows shown at most; past them the rest is one `other` row.
pub const ROWS: usize = 12;

/// Fewer slow requests than this, and where they are is not said.
const FEW_SLOW: usize = 3;

/// The size band of a request: the larger of what it sent and received.
const BANDS: [(u64, &str); 5] = [
    (0, "0 B"),
    (64 << 10, "< 64 KiB"),
    (1 << 20, "64 KiB-1 MiB"),
    (8 << 20, "1-8 MiB"),
    (u64::MAX, "8 MiB+"),
];

fn band(r: &Record) -> usize {
    let n = r
        .request_bytes
        .get()
        .unwrap_or(0)
        .max(r.response_bytes.get().unwrap_or(0));
    if n == 0 {
        return 0;
    }
    BANDS
        .iter()
        .skip(1)
        .position(|(hi, _)| n < *hi)
        .unwrap_or(3)
        + 1
}

/// Keys of one dimension for each request.
struct Keyer {
    by: Dimension,
    prefixes: Vec<(String, usize)>,
}

impl Keyer {
    fn new(by: Dimension, records: &[Record]) -> Keyer {
        let prefixes = if by == Dimension::Prefix {
            let folders: Vec<String> = records.iter().map(folder_of).collect();
            prefix_groups(folders.iter().map(String::as_str), ROWS)
        } else {
            Vec::new()
        };
        Keyer { by, prefixes }
    }

    fn key(&self, r: &Record) -> String {
        match self.by {
            Dimension::Kind => r.kind.to_string(),
            Dimension::Prefix => {
                let f = folder_of(r);
                prefix_for(&self.prefixes, &f).unwrap_or(&f).to_string()
            }
            Dimension::Size => BANDS[band(r)].1.to_string(),
            Dimension::Caller => {
                // (a program of its own that no line of this one's asked: which)
                sonde_proxy::callers::caller(r).unwrap_or_else(|| {
                    let alone = sonde_proxy::callers::runtime_of(r).is_some();
                    match sonde_proxy::callers::sdk(r).filter(|_| alone) {
                        Some(client) => format!("(not named: {client})"),
                        None => "(not named)".into(),
                    }
                })
            }
            Dimension::Sdk => sonde_proxy::callers::sdk(r).unwrap_or_else(|| "(unknown)".into()),
            Dimension::Status => r
                .status
                .map(|s| s.to_string())
                .unwrap_or_else(|| "no answer".into()),
            Dimension::Key => match (r.bucket.as_deref(), r.key.as_deref()) {
                (Some(b), Some(k)) => format!("{b}/{k}"),
                // a listing is of its prefix, not of the whole bucket
                (Some(b), None) => {
                    let prefix = r
                        .query()
                        .iter()
                        .find(|(k, _)| k.as_ref() == "prefix")
                        .map_or("", |(_, v)| v.as_ref());
                    format!("{b}/{prefix}")
                }
                (None, Some(k)) => k.to_string(),
                (None, None) => "(no key)".into(),
            },
        }
    }
}

/// The SDK most of `records` were sent by (one answer for every view).
pub use sonde_proxy::callers::sdk_of;

/// The requests at or over the run's p90: the slowest tenth (none with
/// fewer than [`FEW_SLOW`] of them, or no times).
fn slow_ms(records: &[Record]) -> f64 {
    let mut lat: Vec<f64> = records.iter().map(crate::signals::took_ms).collect();
    lat.sort_by(f64::total_cmp);
    let at = percentile(&lat, 0.9);
    let n = lat.iter().filter(|l| **l >= at).count();
    if at <= 0.0 || n < FEW_SLOW { 0.0 } else { at }
}

/// `records` split by `by`.
pub fn split(records: &[Record], by: Dimension, prices: &RequestPrices) -> Split {
    let keyer = Keyer::new(by, records);
    let keys: Vec<String> = records.iter().map(|r| keyer.key(r)).collect();
    let slow_at = slow_ms(records);
    let is_slow = |r: &Record| slow_at > 0.0 && crate::signals::took_ms(r) >= slow_at;
    // (as the run's profile tells it: no request took any time)
    let timed = records.iter().any(|r| r.latency_ms > 0.0);

    // the groups, the largest (by time taken, then requests) first; past
    // ROWS - 1 of them the rest is one
    let mut by_key: HashMap<&str, Vec<&Record>> = HashMap::new();
    for (r, k) in records.iter().zip(&keys) {
        by_key.entry(k.as_str()).or_default().push(r);
    }
    let mut ranked: Vec<(&str, Vec<&Record>)> = by_key.into_iter().collect();
    let took = |rs: &[&Record]| rs.iter().map(|r| crate::signals::took_ms(r)).sum::<f64>();
    ranked.sort_by(|a, b| {
        took(&b.1)
            .total_cmp(&took(&a.1))
            .then(b.1.len().cmp(&a.1.len()))
            .then(a.0.cmp(b.0))
    });
    // (whether it is the rest folded, and its name)
    let fold = ranked.len() > ROWS;
    let mut groups: BTreeMap<(bool, String), Vec<&Record>> = BTreeMap::new();
    for (i, (k, rs)) in ranked.into_iter().enumerate() {
        let folded = fold && i >= ROWS - 1;
        let name = if folded {
            "other".to_string()
        } else {
            k.to_string()
        };
        groups.entry((folded, name)).or_default().extend(rs);
    }
    let waited = crate::profile::waited_us(&groups);
    let busy_us: f64 = waited.values().map(|w| w.0).sum();
    let total_cost: f64 = records.iter().map(|r| price(r, prices)).sum();
    let mut rows: Vec<Row> = groups
        .iter()
        .map(|((other, key), rs)| {
            let mut lat: Vec<f64> = rs.iter().map(|r| crate::signals::took_ms(r)).collect();
            lat.sort_by(f64::total_cmp);
            let errors = rs.iter().filter(|r| r.is_error() && !is_miss(r)).count();
            let (w, program) = waited
                .get(&(*other, key.clone()))
                .copied()
                .unwrap_or_default();
            let cost: f64 = rs.iter().map(|r| price(r, prices)).sum();
            Row {
                key: key.clone(),
                other: *other,
                requests: rs.len(),
                errors,
                error_share: errors as f64 / rs.len().max(1) as f64,
                p50_ms: timed.then(|| percentile(&lat, 0.5)),
                p95_ms: timed.then(|| percentile(&lat, 0.95)),
                p99_ms: timed.then(|| percentile(&lat, 0.99)),
                waited_ms: w / 1000.0,
                program_ms: program / 1000.0,
                share: if busy_us > 0.0 { w / busy_us } else { 0.0 },
                cost,
                cost_share: if total_cost > 0.0 {
                    cost / total_cost
                } else {
                    0.0
                },
                slow: rs.iter().filter(|r| is_slow(r)).count(),
                bytes_up: rs
                    .iter()
                    .map(|r| r.request_bytes.get().unwrap_or(0))
                    .fold(0u64, u64::saturating_add),
                // an error's body is no data read: as the summary counts
                bytes_down: rs
                    .iter()
                    .filter(|r| !r.is_error())
                    .map(|r| r.response_bytes.get().unwrap_or(0))
                    .fold(0u64, u64::saturating_add),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        a.other
            .cmp(&b.other)
            .then(b.waited_ms.total_cmp(&a.waited_ms))
            .then(b.requests.cmp(&a.requests))
            .then(a.key.cmp(&b.key))
    });
    let slow = records.iter().filter(|r| is_slow(r)).count();
    let phrases = sentence(records, &keys, &rows, by, slow_at, total_cost);
    Split {
        by,
        sdk: sdk_of(records),
        slow_ms: slow_at,
        slow,
        cost: total_cost,
        currency: prices.currency.clone(),
        rows,
        text: crate::phrase::en(&phrases),
        phrases,
    }
}

/// A group named as a sentence says it: `under b/wal/`, `over 8 MiB`,
/// `from etl.py:19 load`.
fn place(by: Dimension, key: &str) -> Phrase {
    let v = |k: &'static str| p(k, &[("v", key.to_string())]);
    match by {
        Dimension::Kind => v("split.kind"),
        Dimension::Prefix => v("split.prefix"),
        Dimension::Caller => v("split.caller"),
        Dimension::Sdk => v("split.sdk"),
        Dimension::Key => v("split.key"),
        Dimension::Status if key == "no answer" => p("split.status.none", &[]),
        Dimension::Status => v("split.status"),
        Dimension::Size => match BANDS.iter().position(|(_, n)| *n == key) {
            Some(0) => p("split.size.none", &[]),
            Some(1) => p("split.size.under", &[("hi", "64 KiB".into())]),
            Some(2) => p(
                "split.size.between",
                &[("lo", "64 KiB".into()), ("hi", "1 MiB".into())],
            ),
            Some(3) => p(
                "split.size.between",
                &[("lo", "1 MiB".into()), ("hi", "8 MiB".into())],
            ),
            _ => p("split.size.over", &[("lo", "8 MiB".into())]),
        },
    }
}

fn pct(n: f64) -> String {
    format!("{:.0}", (n * 100.0).floor())
}

/// Where the slow requests concentrate (in the group of `by` that holds
/// most of them, and, within it, a second dimension's group when one holds
/// most of those) and where the cost does; nothing when they do not.
fn sentence(
    records: &[Record],
    keys: &[String],
    rows: &[Row],
    by: Dimension,
    slow_at: f64,
    total_cost: f64,
) -> Vec<Phrase> {
    let named: Vec<&Row> = rows.iter().filter(|r| !r.other).collect();
    let mut out = Vec::new();
    let total = records.len().max(1) as f64;
    let slow_total: usize = rows.iter().map(|r| r.slow).sum();
    if slow_at > 0.0 && slow_total >= FEW_SLOW && rows.len() >= 2 {
        let top = named
            .iter()
            .max_by(|a, b| a.slow.cmp(&b.slow).then(b.key.cmp(&a.key)))
            .copied();
        let share = |t: &Row| t.slow as f64 / slow_total as f64;
        let concentrated =
            top.filter(|t| share(t) >= 0.5 && share(t) >= t.requests as f64 / total * 1.5);
        // half or more of them where most requests are: not more there than
        // anywhere, but said where, and that the requests are there too
        let with_most = top.filter(|t| concentrated.is_none() && share(t) >= 0.5);
        match (concentrated, with_most) {
            (None, Some(t)) => {
                out.push(p(
                    "split.slow.most",
                    &[
                        ("pct", pct(share(t))),
                        ("ms", sonde_fmt::duration(slow_at)),
                        ("all", pct(t.requests as f64 / total)),
                    ],
                ));
                out.push(place(by, &t.key));
            }
            (Some(t), _) => {
                let in_top = |i: usize| keys[i] == t.key;
                let slow_in_top: Vec<usize> = (0..records.len())
                    .filter(|&i| in_top(i) && crate::signals::took_ms(&records[i]) >= slow_at)
                    .collect();
                let mut said = vec![place(by, &t.key)];
                let mut n = slow_in_top.len();
                // a second dimension that narrows them further
                let mut best: Option<(usize, Phrase)> = None;
                for d in [Dimension::Prefix, Dimension::Size, Dimension::Kind] {
                    if d == by {
                        continue;
                    }
                    let k2 = Keyer::new(d, records);
                    let mut slow_n: HashMap<String, usize> = HashMap::new();
                    for &i in &slow_in_top {
                        *slow_n.entry(k2.key(&records[i])).or_default() += 1;
                    }
                    let Some((v, m)) = slow_n
                        .into_iter()
                        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
                    else {
                        continue;
                    };
                    // most of them, and not merely all of the group's requests
                    let of_group = (0..records.len())
                        .filter(|&i| in_top(i) && k2.key(&records[i]) == v)
                        .count() as f64
                        / t.requests.max(1) as f64;
                    let narrows = m as f64 / n.max(1) as f64 >= 0.6
                        && m as f64 / slow_total as f64 >= 0.5
                        && of_group < 0.9;
                    if narrows && best.as_ref().is_none_or(|(b, _)| m > *b) {
                        best = Some((m, place(d, &v)));
                    }
                }
                if let Some((m, phrase)) = best {
                    said.push(p("split.and", &[]));
                    said.push(phrase);
                    n = m;
                }
                out.push(p(
                    "split.slow",
                    &[
                        ("pct", pct(n as f64 / slow_total as f64)),
                        ("ms", sonde_fmt::duration(slow_at)),
                    ],
                ));
                out.extend(said);
            }
            (None, None) => out.push(p("split.spread", &[])),
        }
    }
    if total_cost > 0.0 && rows.len() >= 2 {
        let top = named
            .iter()
            .max_by(|a, b| a.cost.total_cmp(&b.cost).then(b.key.cmp(&a.key)))
            .copied();
        // more of the cost than of the requests: else it says only that most requests are there
        if let Some(t) =
            top.filter(|t| t.cost_share >= 0.5 && t.cost_share >= t.requests as f64 / total * 1.5)
        {
            out.push(p(
                if out.is_empty() {
                    "split.cost.first"
                } else {
                    "split.cost"
                },
                &[("pct", pct(t.cost_share))],
            ));
            out.push(place(by, &t.key));
        }
    }
    if !out.is_empty() {
        out.push(p("split.end", &[]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use reqlog::Header;

    fn rec(id: u64, op: &str, key: &str, ms: f64, bytes: u64) -> Record {
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 1000).unwrap(),
            method: if op.starts_with("Put") { "PUT" } else { "GET" }.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: ms,
            response_bytes: Some(bytes).into(),
            lists: reqlog::Lists {
                request_headers: vec![Header {
                    name: "user-agent".into(),
                    value: "Boto3/1.44.2 md/Botocore#1.44.2 Python/3.12".into(),
                }],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        }
    }

    /// 40 small fast reads under data/, 10 large slow writes under wal/.
    fn run() -> Vec<Record> {
        let mut out = Vec::new();
        for i in 0..40 {
            out.push(rec(i, "GetObject", &format!("data/{i}"), 5.0, 1000));
        }
        for i in 40..50 {
            out.push(rec(i, "GetObject", &format!("wal/{i}"), 300.0, 20 << 20));
        }
        out
    }

    #[test]
    fn the_sentence_names_where_the_slow_requests_are_and_narrows_them() {
        let s = split(&run(), Dimension::Prefix, &RequestPrices::default());
        assert_eq!(s.sdk.as_deref(), Some("boto3 1.44"));
        assert_eq!(s.rows[0].key, "b/wal/");
        assert_eq!(s.rows[0].slow, 10);
        assert!((s.rows.iter().map(|r| r.share).sum::<f64>() - 1.0).abs() < 1e-9);
        assert_eq!(
            s.text,
            "100% of the slow requests (over 300 ms) are under b/wal/."
        );
        // by kind: one kind, nothing to tell apart
        let s = split(&run(), Dimension::Kind, &RequestPrices::default());
        assert_eq!(s.rows.len(), 1);
        assert_eq!(s.text, "");
        // by size, and narrowed by prefix: all of the slow requests are both
        let mut recs = run();
        // 10 more large reads under data/, fast
        for i in 50..60 {
            recs.push(rec(i, "GetObject", &format!("data/{i}"), 5.0, 20 << 20));
        }
        let s = split(&recs, Dimension::Size, &RequestPrices::default());
        assert_eq!(s.rows[0].key, "8 MiB+");
        assert_eq!(
            s.text,
            "100% of the slow requests (over 300 ms) are over 8 MiB, under b/wal/."
        );
    }

    /// 34.6.0 counted an error's body among a row's bytes read, which the
    /// summary does not: the two said different totals.
    #[test]
    fn a_rows_bytes_read_are_the_summarys() {
        let mut failed = rec(2, "GetObject", "k", 5.0, 300);
        failed.status = Some(503);
        let recs = [rec(1, "GetObject", "k", 5.0, 1000), failed];
        let s = split(&recs, Dimension::Kind, &RequestPrices::default());
        let sum = crate::summary::summarize(&recs);
        assert_eq!(s.rows[0].bytes_down, 1000);
        assert_eq!(
            s.rows.iter().map(|r| r.bytes_down).sum::<u64>(),
            sum.bytes_down
        );
    }

    #[test]
    fn by_key_the_hot_key_is_a_group_of_its_own() {
        // one key read 30 times, slowly; 20 others once each
        let mut recs: Vec<Record> = (0..30)
            .map(|i| rec(i, "GetObject", "conf/settings.json", 400.0, 10))
            .collect();
        recs.extend((30..50).map(|i| rec(i, "GetObject", &format!("data/{i}"), 5.0, 10)));
        let s = split(&recs, Dimension::Key, &RequestPrices::default());
        assert_eq!(s.rows[0].key, "b/conf/settings.json");
        assert_eq!(s.rows[0].requests, 30);
        // past the rows a table holds, the rest is one group
        assert!(s.rows.last().is_some_and(|r| r.other));
        assert!(s.text.contains("at b/conf/settings.json"), "{}", s.text);
    }

    /// 28.0 put every LIST under its bucket (`b/`), whatever prefix it listed.
    #[test]
    fn by_key_a_listing_is_under_its_prefix() {
        let mut list = rec(1, "ListObjectsV2", "", 5.0, 10);
        list.key = None;
        list.lists = reqlog::Lists {
            query: vec![
                ("list-type".into(), "2".into()),
                ("prefix".into(), "t/_versions/".into()),
            ],
            ..Default::default()
        }
        .into();
        let s = split(&[list], Dimension::Key, &RequestPrices::default());
        assert_eq!(s.rows[0].key, "b/t/_versions/");
    }

    #[test]
    fn the_cost_is_said_where_it_concentrates_and_spread_slowness_is_said_too() {
        let mut recs: Vec<Record> = (0..20)
            .map(|i| rec(i, "GetObject", &format!("in/{i}"), 10.0 + i as f64, 10))
            .collect();
        for i in 20..30 {
            recs.push(rec(
                i,
                "PutObject",
                &format!("out/{i}"),
                10.0 + i as f64,
                10,
            ));
        }
        let s = split(&recs, Dimension::Kind, &RequestPrices::default());
        // writes cost 12.5 times reads: 10 PUTs are 86% of the cost
        assert!(
            s.text.ends_with("86% of the cost is PutObject."),
            "{}",
            s.text
        );
        let even: Vec<Record> = (0..40)
            .map(|i| {
                rec(
                    i,
                    "GetObject",
                    &format!("{}/{i}", ["a", "b", "c", "d"][i as usize % 4]),
                    1.0 + i as f64,
                    10,
                )
            })
            .collect();
        let s = split(&even, Dimension::Prefix, &RequestPrices::default());
        assert!(
            s.text.starts_with("the slow requests are spread"),
            "{}",
            s.text
        );
    }

    #[test]
    fn slow_requests_where_nearly_all_requests_are_are_said_to_be_there() {
        // 96 of 100 requests under data/, and every slow one
        let mut recs: Vec<Record> = (0..96)
            .map(|i| rec(i, "GetObject", &format!("data/{i}"), 1.0 + i as f64, 10))
            .collect();
        for i in 96..100 {
            recs.push(rec(i, "GetObject", &format!("wal/{i}"), 1.0, 10));
        }
        let s = split(&recs, Dimension::Prefix, &RequestPrices::default());
        assert!(
            s.text.contains("% of the slow requests (over ")
                && s.text
                    .contains("), and 96% of all requests, are under b/data/"),
            "{}",
            s.text
        );
    }

    #[test]
    fn past_the_rows_the_rest_is_one_group_and_errors_are_counted() {
        let mut recs: Vec<Record> = (0..30)
            .map(|i| rec(i, "GetObject", &format!("p{i}/k"), 5.0, 10))
            .collect();
        recs[0].status = Some(503);
        recs[1].status = Some(404);
        let s = split(&recs, Dimension::Prefix, &RequestPrices::default());
        assert!(s.rows.len() <= ROWS);
        assert_eq!(s.rows.iter().map(|r| r.requests).sum::<usize>(), 30);
        let s = split(&recs, Dimension::Status, &RequestPrices::default());
        let row = |k: &str| s.rows.iter().find(|r| r.key == k).unwrap();
        assert_eq!((row("503").errors, row("404").errors), (1, 0));
        assert_eq!(Dimension::parse("SDK"), Some(Dimension::Sdk));
        assert_eq!(Dimension::parse("bucket"), None);
    }
}
