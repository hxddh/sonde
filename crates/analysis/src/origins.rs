//! Where the keys a program asks for come from: a listing, an object it
//! read before, a write of its own, or nothing the run shows. From it, what
//! had to wait (a key is not asked for before it is known) and what could
//! have gone at once.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasher, RandomState};

use reqlog::Record;
use serde::Serialize;

use crate::episode::{later_page, query};
use crate::left::made;
use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};
use crate::publish::{SPANS, Span, joined_in_order, writes_object};

/// The steps told; the rest are counted.
const STEPS: usize = 12;
/// A step of fewer is not said to be able to go faster.
const FEW: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Origins {
    /// How many answers one after another the furthest key took to know: 0
    /// is none.
    pub hops: usize,
    /// By how far they are, then in the order each began.
    pub steps: Vec<Step>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more_steps: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// How a key was known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    /// Nothing the run shows gave it.
    Given,
    /// An object read before holds it.
    Named,
    /// A listing before was of its folder.
    Listed,
    /// The page before said where the next begins.
    Page,
    /// The run wrote it.
    Written,
}

impl How {
    const ALL: [How; 5] = [How::Given, How::Named, How::Listed, How::Page, How::Written];
}

/// The requests of one kind to one folder's shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub kind: String,
    /// The shape of the folder (`b/data/day={v}/`).
    pub on: String,
    pub requests: usize,
    /// The line that sent the most of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// How most of its keys were known, and how many were so.
    pub how: How,
    pub known: usize,
    /// The step whose answers gave the most of them, by its place in
    /// `steps`: its own where each named the next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<usize>,
    /// The answers one after another that its keys took to know.
    pub hop: usize,
    /// The most in flight at once, and the most had each been sent as soon
    /// as its key was known: modelled; none of keys nothing gave.
    pub at_once: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub could: Option<usize>,
    pub spans: Vec<Span>,
}

/// The most of `of` (from, how long), in the order they start, that overlap.
fn overlap(of: impl Iterator<Item = (i64, i64)>) -> usize {
    let mut ends: BinaryHeap<Reverse<i64>> = BinaryHeap::new();
    let mut most = 0;
    for (from, long) in of {
        while ends.peek().is_some_and(|e| e.0 <= from) {
            ends.pop();
        }
        ends.push(Reverse(from + long.max(1)));
        most = most.max(ends.len());
    }
    most
}

fn writes(kind: &str) -> bool {
    matches!(
        kind,
        "PutObject" | "CompleteMultipartUpload" | "CopyObject" | "RenameObject"
    )
}

/// The last write of each key, by its place in the run: a table of places
/// alone, each key read from its record (a million keys are 8 MB, where a
/// map of them is 100, and of their hashes 20).
struct Written<'a> {
    records: &'a [Record],
    hash: RandomState,
    /// A place and one, at its key's hash or the next free one after; 0: free.
    at: Vec<u32>,
}

impl<'a> Written<'a> {
    fn new(records: &'a [Record]) -> Self {
        // (never more than half full: a free one ends each search)
        let most = records.iter().filter(|r| writes_object(r)).count();
        Written {
            records,
            hash: RandomState::new(),
            at: vec![0; (most * 2).next_power_of_two().max(2)],
        }
    }

    fn key(r: &Record) -> (&str, &str) {
        let (b, k) = (r.bucket.as_deref(), r.key.as_deref());
        (b.unwrap_or(""), k.unwrap_or(""))
    }

    /// Where the key's place is in the table, or would go.
    fn slot(&self, key: (&str, &str)) -> usize {
        let last = self.at.len() - 1;
        let mut i = self.hash.hash_one(key) as usize & last;
        while let Some(at) = (self.at[i] as usize).checked_sub(1)
            && Self::key(&self.records[at]) != key
        {
            i = (i + 1) & last;
        }
        i
    }

    fn get(&self, key: (&str, &str)) -> Option<u32> {
        self.at[self.slot(key)].checked_sub(1)
    }

    fn insert(&mut self, at: u32) {
        let i = self.slot(Self::key(&self.records[at as usize]));
        self.at[i] = at + 1;
    }
}

/// What was asked before, for the keys it gives.
struct Known<'a> {
    written: Written<'a>,
    /// The last listing of each prefix (delimited apart: it gives what is in
    /// the folder, no deeper), by its place.
    listed: HashMap<(&'a str, &'a str, bool), u32>,
    lengths: Vec<usize>,
}

impl<'a> Known<'a> {
    fn listing(r: &'a Record) -> Option<(&'a str, &'a str, bool)> {
        (r.kind.starts_with("ListObjects") || r.kind == "ListObjectVersions").then(|| {
            let prefix = query(r, "prefix").unwrap_or("");
            let delimited = query(r, "delimiter").is_some_and(|d| !d.is_empty());
            (r.bucket.as_deref().unwrap_or(""), prefix, delimited)
        })
    }

    /// The last listing answered by `at` that shows `key`, and is no
    /// listing of just that.
    fn shown(&self, records: &[Record], b: &str, key: &str, at: i64) -> Option<u32> {
        let whole = key.strip_suffix('/').unwrap_or(key);
        (self.lengths.iter())
            .take_while(|n| **n < key.len())
            .filter(|n| key.is_char_boundary(**n))
            .flat_map(|&n| {
                let deep = whole.get(n..).is_some_and(|rest| rest.contains('/'));
                let all = self.listed.get(&(b, &key[..n], false));
                let folder = self.listed.get(&(b, &key[..n], true)).filter(|_| !deep);
                all.into_iter().chain(folder)
            })
            .copied()
            .filter(|&i| end_us(&records[i as usize]) <= at)
            .max_by_key(|&i| end_us(&records[i as usize]))
    }
}

/// None where no request's key came of an answer before it: `start` in µs,
/// the first request's.
pub(crate) fn origins(records: &[Record], start: i64) -> Option<Origins> {
    let any = records
        .iter()
        .any(|r| Known::listing(r).is_some() || r.header(reqlog::NAMED_HEADER).is_some());
    if !any {
        return None;
    }
    let mut order: Vec<u32> = (0..records.len() as u32).collect();
    order.sort_unstable_by_key(|&i| (start_us(&records[i as usize]), i));
    let mut known = Known {
        written: Written::new(records),
        listed: HashMap::new(),
        lengths: Vec::new(),
    };
    // (the reads that named a key, by their id)
    let naming: HashMap<u64, u32> = {
        let ids: std::collections::HashSet<u64> = (records.iter())
            .filter_map(|r| r.header(reqlog::NAMED_HEADER)?.parse().ok())
            .collect();
        (records.iter().enumerate())
            .filter(|(_, r)| ids.contains(&r.id))
            .map(|(i, r)| (r.id, i as u32))
            .collect()
    };
    #[derive(Default)]
    struct Of {
        requests: usize,
        how: [usize; 5],
        places: HashMap<String, usize>,
    }
    let mut steps: Vec<((reqlog::Name, String), Of)> = Vec::new();
    let mut at_step: HashMap<(reqlog::Name, String), u32> = HashMap::new();
    let mut shapes: HashMap<String, String> = HashMap::new();
    // of each request, the step it is in, what gave its key (itself: none)
    // and how far its key was
    let mut in_step = vec![u32::MAX; records.len()];
    let mut gave = vec![0u32; records.len()];
    let mut hop = vec![0u8; records.len()];
    for &i in &order {
        let r = &records[i as usize];
        let at = start_us(r);
        let b = r.bucket.as_deref().unwrap_or("");
        let listing = Known::listing(r);
        let asks = listing.is_some()
            || matches!(
                r.kind.as_str(),
                "GetObject" | "HeadObject" | "DeleteObject" | "CopyObject"
            )
            || writes_object(r);
        let (Some(key), true) = (listing.map(|l| l.1).or(r.key.as_deref()), asks) else {
            continue;
        };
        let before = |j: &u32| end_us(&records[*j as usize]) <= at;
        let named = (r.header(reqlog::NAMED_HEADER))
            .and_then(|id| naming.get(&id.parse().ok()?).copied())
            .filter(before);
        let page = listing
            .filter(|_| later_page(r))
            .and_then(|l| known.listed.get(&l).copied())
            .filter(before);
        let wrote = || known.written.get((b, key)).filter(before);
        let shown = || known.shown(records, b, key, at);
        let source = match (named, page) {
            (Some(j), _) => Some((How::Named, j)),
            (_, Some(j)) => Some((How::Page, j)),
            // (a new object's name is the program's own)
            _ if writes_object(r) && r.kind != "CopyObject" => None,
            _ => match (wrote(), shown()) {
                (Some(w), Some(l))
                    if end_us(&records[l as usize]) < end_us(&records[w as usize]) =>
                {
                    Some((How::Written, w))
                }
                (_, Some(l)) => Some((How::Listed, l)),
                (w, None) => w.map(|w| (How::Written, w)),
            },
        };
        if let Some((how, j)) = source {
            // (what the run wrote it knew the name of)
            let on = u8::from(how != How::Written);
            hop[i as usize] = hop[j as usize].saturating_add(on);
        }
        let folder = match listing {
            Some((b, prefix, _)) => format!("{b}/{prefix}"),
            None => crate::profile::folder_of(r),
        };
        let shape = match shapes.get(&folder) {
            Some(s) => s.clone(),
            None => {
                let s = crate::profile::stable(&folder);
                if shapes.len() < 10_000 {
                    shapes.insert(folder, s.clone());
                }
                s
            }
        };
        let name = (r.kind, shape);
        let s = *at_step.entry(name).or_insert_with_key(|name| {
            steps.push((name.clone(), Of::default()));
            steps.len() as u32 - 1
        });
        in_step[i as usize] = s;
        let of = &mut steps[s as usize].1;
        of.requests += 1;
        let (how, from) = source.unwrap_or((How::Given, i));
        of.how[how as usize] += 1;
        gave[i as usize] = from;
        if let Some(place) = sonde_proxy::callers::edit_place(r) {
            *of.places.entry(place).or_default() += 1;
        }
        if !made(r) {
            continue;
        }
        if let Some(l) = listing {
            // (a listing that showed nothing gave no key)
            if r.header(reqlog::KEYS_HEADER) != Some("0") {
                known.listed.insert(l, i);
                if let Err(at) = known.lengths.binary_search(&l.1.len()) {
                    known.lengths.insert(at, l.1.len());
                }
            }
        } else if writes_object(r) {
            known.written.insert(i);
        }
    }
    drop((known, naming, shapes, at_step));
    let hops = hop.iter().copied().max().unwrap_or(0) as usize;
    if hops == 0 {
        return None;
    }
    let ms = |us: i64| ((us - start) as f64 / 100.0).round() / 10.0;
    // what its keys came of, by step, while the requests are held
    let mut told: Vec<(Option<u32>, Step, f64)> = Vec::new();
    // (each step's requests side by side)
    order.sort_unstable_by_key(|&i| (in_step[i as usize], i));
    let mut rest = &mut order[..];
    for ((kind, on), s) in steps {
        let (own, after) = rest.split_at_mut(s.requests);
        rest = after;
        let span = |i: u32| {
            let r = &records[i as usize];
            (start_us(r), end_us(r) - start_us(r))
        };
        let mut from: HashMap<u32, usize> = HashMap::new();
        let mut far: [usize; 256] = [0; 256];
        for &i in own.iter() {
            let j = gave[i as usize];
            far[hop[i as usize] as usize] += 1;
            if i != j {
                *from.entry(in_step[j as usize]).or_default() += 1;
            }
        }
        // (one nothing gave is as it was)
        let ready = |i: u32| match gave[i as usize] {
            j if i == j => span(i),
            j => (end_us(&records[j as usize]), span(i).1),
        };
        let most = |n: &[usize]| {
            (0..n.len())
                .max_by_key(|&i| (n[i], Reverse(i)))
                .unwrap_or(0)
        };
        let how = How::ALL[most(&s.how)];
        let from = (from.into_iter())
            .max_by_key(|&(s, n)| (n, Reverse(s)))
            .map(|x| x.0)
            .filter(|_| how != How::Given);
        // (the times put in order, not the requests by theirs: each was looked
        // up again at every comparison, which was most of this step's time)
        let mut times: Vec<(i64, i64)> = own.iter().map(|&i| ready(i)).collect();
        times.sort_unstable();
        let could = overlap(times.drain(..));
        times.extend(own.iter().map(|&i| span(i)));
        times.sort_unstable();
        let at_once = overlap(times.iter().copied());
        let ran = times.iter().map(|&(at, took)| (at, at + took));
        let spans = joined_in_order(ran, SPANS);
        let took: i64 = spans.iter().map(|s| s.1 - s.0).sum();
        let step = Step {
            kind: kind.to_string(),
            on,
            requests: s.requests,
            place: (s.places.into_iter())
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                .map(|(p, _)| p),
            how,
            known: s.how[how as usize],
            from: None,
            hop: most(&far),
            at_once,
            could: (how != How::Given).then(|| could.max(at_once)),
            spans: (spans.into_iter())
                .map(|(a, b)| Span {
                    from_ms: ms(a),
                    to_ms: ms(b),
                })
                .collect(),
        };
        told.push((from, step, took as f64 / 1000.0));
    }
    // a write whose key gave no other is no part of it: its name is
    // the program's own
    let gave: std::collections::HashSet<u32> = told.iter().filter_map(|t| t.0).collect();
    let mut rows: Vec<(u32, Option<u32>, Step, f64)> = (told.into_iter().enumerate())
        .map(|(i, (from, step, took))| (i as u32, from, step, took))
        .filter(|(i, from, step, _)| from.is_some() || gave.contains(i) || !writes(&step.kind))
        .collect();
    rows.sort_by(|a, b| b.3.total_cmp(&a.3).then(a.0.cmp(&b.0)));
    // what most of the time went to that could have gone faster
    let held = rows.iter().map(|r| &r.2).find(|s| {
        let could = s.could.unwrap_or(0);
        matches!(s.how, How::Listed | How::Named) && could >= FEW && s.at_once * 2 <= could
    });
    let mut phrases = vec![match hops {
        1 => p("origins.one", &[]),
        n => p("origins.hops", &[("n", n.to_string())]),
    }];
    if let Some(s) = held {
        phrases.push(p(
            "origins.held",
            &[
                ("kind", s.kind.clone()),
                ("n", s.requests.to_string()),
                ("on", s.on.clone()),
                ("could", s.could.unwrap_or(0).to_string()),
                ("now", s.at_once.to_string()),
                ("s", plural(s.at_once).to_string()),
            ],
        ));
    }
    let more_steps = rows.len().saturating_sub(STEPS);
    rows.truncate(STEPS);
    rows.sort_by(|a, b| {
        (a.2.hop.cmp(&b.2.hop))
            .then_with(|| a.2.spans[0].from_ms.total_cmp(&b.2.spans[0].from_ms))
            .then_with(|| a.2.on.cmp(&b.2.on))
    });
    let place: HashMap<u32, usize> = rows.iter().enumerate().map(|(i, r)| (r.0, i)).collect();
    let steps = (rows.into_iter())
        .map(|(_, from, mut step, _)| {
            step.from = from.and_then(|f| place.get(&f).copied());
            step
        })
        .collect();
    Some(Origins {
        hops,
        steps,
        more_steps,
        basis: crate::depth::DERIVED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: u64, kind: &str, key: &str, from: i64, long: f64) -> Record {
        Record {
            id,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + from).unwrap(),
            kind: kind.into(),
            method: if kind == "PutObject" { "PUT" } else { "GET" }.into(),
            bucket: Some("b".into()),
            key: Some(key).filter(|k| !k.is_empty()).map(Into::into),
            status: Some(200),
            latency_ms: long,
            ..Default::default()
        }
    }

    fn asked(r: &mut Record, q: &[(&str, &str)]) {
        r.lists_mut().query = q.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
    }

    /// A listing, the manifests it shows read one by one, and the data
    /// they name read one by one.
    #[test]
    fn what_gave_each_key_and_what_could_go_at_once() {
        let mut n = 0;
        let mut send = |kind: &str, key: &str, from: i64, long: f64| {
            n += 1;
            at(n, kind, key, from, long)
        };
        let mut all = vec![send("ListObjectsV2", "", 0, 10.0)];
        asked(&mut all[0], &[("prefix", "meta/")]);
        for i in 0..2 {
            all.push(send(
                "GetObject",
                &format!("meta/{i}.json"),
                10 + i * 10,
                10.0,
            ));
        }
        for i in 0..20 {
            let mut r = send("GetObject", &format!("data/{i}.bin"), 30 + i * 10, 10.0);
            let by = if i < 10 { "2" } else { "3" };
            r.lists_mut()
                .response_headers
                .push(reqlog::Header::new(reqlog::NAMED_HEADER, by));
            all.push(r);
        }
        all.push(send("PutObject", "out/a", 400, 10.0));
        let o = origins(&all, start_us(&all[0])).unwrap();
        assert_eq!(o.hops, 2);
        let said: Vec<_> = (o.steps.iter())
            .map(|s| (s.on.as_str(), s.how, s.from, s.hop, s.at_once, s.could))
            .collect();
        assert_eq!(
            said,
            [
                ("b/meta/", How::Given, None, 0, 1, None),
                ("b/meta/", How::Listed, Some(0), 1, 1, Some(2)),
                // (10 as each manifest came: the first's are done by then)
                ("b/data/", How::Named, Some(1), 2, 1, Some(10)),
            ]
        );
        assert!(o.text.contains("up to 10 of them"), "{}", o.text);
        // nothing gave the keys: nothing to say
        assert!(origins(&all[1..2], start_us(&all[1])).is_none());
    }

    /// A key written after the listing that showed it was the program's own;
    /// what a delimited listing does not show it did not give.
    #[test]
    fn the_last_that_gave_a_key_is_what_gave_it() {
        let mut list = at(1, "ListObjectsV2", "", 0, 10.0);
        asked(&mut list, &[("prefix", "in/"), ("delimiter", "/")]);
        let all = [
            list,
            at(2, "PutObject", "in/a", 20, 10.0),
            at(3, "GetObject", "in/a", 40, 10.0),
            at(4, "GetObject", "in/deep/b", 60, 10.0),
            at(5, "GetObject", "in/c", 80, 10.0),
        ];
        let o = origins(&all, start_us(&all[0])).unwrap();
        let gets = o.steps.iter().find(|s| s.kind == "GetObject").unwrap();
        assert_eq!((gets.on.as_str(), gets.requests, o.hops), ("b/in/", 2, 1));
        let deep = o.steps.iter().find(|s| s.on == "b/in/deep/").unwrap();
        assert_eq!((deep.how, deep.could), (How::Given, None));
    }
}
