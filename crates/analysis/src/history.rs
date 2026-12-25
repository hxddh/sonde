//! What a few of a run's objects went through: each version of one, from
//! its write until the next replaced it (or a delete took it), and the
//! reads that saw it. The objects whose history tells something: written
//! more than once, or read as more than one version.

use std::collections::HashMap;

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, plural};
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;

/// The objects told, the versions of each and the reads of each version;
/// the rest are counted.
const OBJECTS: usize = 3;
const VERSIONS: usize = 6;
const READS: usize = 40;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub objects: Vec<Object>,
    /// Objects with a history past those in `objects`.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_objects: usize,
    pub basis: &'static str,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Object {
    /// `bucket/key`.
    pub key: String,
    /// All its versions the run wrote or read, its reads, and those that
    /// ended when their version was replaced or deleted already.
    pub versions: usize,
    pub reads: usize,
    pub outlived: usize,
    /// In the order they were there.
    pub lives: Vec<Life>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Life {
    /// Which version of the object, from 1.
    pub n: usize,
    /// When its write was answered; none of one there before the run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_ms: Option<f64>,
    /// When the next replaced it, or a delete took it; none of the last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_ms: Option<f64>,
    /// A delete ended it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// The line that wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// The reads that saw it, thinned.
    pub reads: Vec<Read>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more_reads: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Read {
    pub from_ms: f64,
    pub to_ms: f64,
    /// It ended when its version was replaced or deleted already.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub outlived: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn hash(r: &Record) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (r.bucket.as_deref(), r.key.as_deref()).hash(&mut h);
    h.finish()
}

fn read(r: &Record) -> bool {
    r.kind == "GetObject"
        && r.key.is_some()
        && r.status.is_some_and(|s| (200..300).contains(&s))
        && crate::episode::query(r, "versionId").is_none()
}

/// The objects written more than once, those most read first: what is held
/// of the others is a number a write.
fn chosen(records: &[Record]) -> (Vec<u64>, usize) {
    let mut writes: Vec<u64> = (records.iter())
        .filter(|r| writes_object(r))
        .map(hash)
        .collect();
    writes.sort_unstable();
    let mut of: HashMap<u64, (usize, usize)> = (writes.chunk_by(|a, b| a == b))
        .filter(|c| c.len() > 1)
        .map(|c| (c[0], (c.len(), 0)))
        .collect();
    drop(writes);
    for r in records.iter().filter(|r| read(r)) {
        if let Some(o) = of.get_mut(&hash(r)) {
            o.1 += 1;
        }
    }
    // (read and written both: a history; written alone, only the last few)
    let mut by: Vec<(u64, (usize, usize))> = of.into_iter().collect();
    by.sort_unstable_by_key(|(h, (w, r))| {
        (std::cmp::Reverse((w.min(r) + 1).min(64) * w.min(&64)), *h)
    });
    let n = by.len();
    (by.into_iter().take(OBJECTS).map(|(h, _)| h).collect(), n)
}

/// None where no object was written twice. `start` in µs: the first
/// request's.
pub fn history(records: &[Record], start: i64) -> Option<History> {
    let (keys, n) = chosen(records);
    if keys.is_empty() {
        return None;
    }
    let mut each: HashMap<u64, Vec<&Record>> = keys.iter().map(|h| (*h, Vec::new())).collect();
    for r in records.iter().filter(|r| r.key.is_some()) {
        let ends = r.kind == "DeleteObject" && crate::left::made(r);
        if (writes_object(r) || read(r) || ends)
            && let Some(of) = each.get_mut(&hash(r))
        {
            of.push(r);
        }
    }
    let ms = |us: i64| ((us - start) as f64 / 100.0).round() / 10.0;
    let objects: Vec<Object> = keys.iter().map(|h| object(&each[h], &ms)).collect();
    let first = &objects[0];
    let mut phrases = vec![p(
        "history.said",
        &[
            ("key", first.key.clone()),
            ("v", first.versions.to_string()),
            ("vs", plural(first.versions)),
            ("n", first.reads.to_string()),
            ("s", plural(first.reads)),
        ],
    )];
    if first.outlived > 0 {
        phrases.push(p(
            "history.outlived",
            &[
                ("n", first.outlived.to_string()),
                ("s", plural(first.outlived)),
            ],
        ));
    }
    Some(History {
        more_objects: n - objects.len(),
        objects,
        basis: crate::depth::MEASURED,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

fn object(records: &[&Record], ms: &impl Fn(i64) -> f64) -> Object {
    struct Version<'a> {
        by: Option<&'a Record>,
        /// By what its answers say it holds; none said in a lean reading.
        content: Option<&'a str>,
        to: Option<(i64, bool)>,
        reads: Vec<&'a Record>,
    }
    let content =
        |r: &'_ Record| crate::run::content_of(r).map(|c| c.trim_matches('"').to_string());
    let mut changes: Vec<&Record> = (records.iter().copied())
        .filter(|r| r.kind != "GetObject")
        .collect();
    changes.sort_by_key(|r| (end_us(r), r.id));
    let mut versions: Vec<Version> = Vec::new();
    for r in &changes {
        let at = end_us(r);
        if let Some(v) = versions.last_mut().filter(|v| v.to.is_none()) {
            v.to = Some((at, r.kind == "DeleteObject"));
        }
        if r.kind != "DeleteObject" {
            versions.push(Version {
                by: Some(r),
                content: crate::run::content_of(r).map(|c| c.trim_matches('"')),
                to: None,
                reads: Vec::new(),
            });
        }
    }
    let mut reads: Vec<&Record> = (records.iter().copied())
        .filter(|r| r.kind == "GetObject")
        .collect();
    reads.sort_by_key(|r| (start_us(r), r.id));
    let mut before: Vec<&Record> = Vec::new();
    for r in &reads {
        let said = content(r);
        let (sent, done) = (start_us(r), end_us(r));
        // of the versions there while it was on its way, the last whose
        // content it says; where contents are not said, or are the same,
        // the one there when it was sent
        let there = |v: &Version| {
            v.by.is_none_or(|w| start_us(w) <= done) && v.to.is_none_or(|(t, _)| t >= sent)
        };
        let same = |v: &Version| said.as_deref().is_some_and(|s| v.content == Some(s));
        let when = (versions.iter()).rposition(|v| v.by.is_some_and(|w| end_us(w) <= sent));
        let at = (when.filter(|i| there(&versions[*i]) && same(&versions[*i])))
            .or_else(|| {
                let last = |i: &usize| there(&versions[*i]) && same(&versions[*i]);
                (0..versions.len()).rev().find(last)
            })
            .or(when);
        match at {
            Some(i) => versions[i].reads.push(r),
            None => before.push(r),
        }
    }
    if !before.is_empty() {
        let first = changes.iter().map(|r| end_us(r)).min();
        versions.insert(
            0,
            Version {
                by: None,
                content: None,
                to: first.map(|t| (t, changes[0].kind == "DeleteObject")),
                reads: before,
            },
        );
    }
    let over = |v: &Version, r: &Record| v.to.is_some_and(|(t, _)| end_us(r) > t);
    let outlived = |v: &Version| v.reads.iter().filter(|r| over(v, r)).count();
    let all = versions.len();
    // those about the first whose reads outlived it, else the last ones
    let from = (versions.iter().position(|v| outlived(v) > 0))
        .map_or(all, |i| i.saturating_sub(1))
        .min(all.saturating_sub(VERSIONS));
    let lives = versions[from..]
        .iter()
        .take(VERSIONS)
        .enumerate()
        .map(|(i, v)| {
            // (thinned evenly, those that outlived it kept first)
            let mut shown: Vec<usize> = (0..v.reads.len())
                .filter(|i| over(v, v.reads[*i]))
                .collect();
            shown.truncate(READS / 2);
            let every = v.reads.len().div_ceil(READS / 2).max(1);
            shown.extend((0..v.reads.len()).step_by(every));
            shown.sort_unstable();
            shown.dedup();
            Life {
                n: from + i + 1,
                from_ms: v.by.map(|r| ms(end_us(r))),
                to_ms: v.to.map(|(t, _)| ms(t)),
                deleted: v.to.is_some_and(|(_, d)| d),
                bytes: (v.by)
                    .filter(|r| r.kind == "PutObject")
                    .and_then(|r| r.request_bytes.get()),
                place: v.by.and_then(sonde_proxy::callers::edit_place),
                more_reads: v.reads.len() - shown.len(),
                reads: (shown.into_iter())
                    .map(|i| Read {
                        from_ms: ms(start_us(v.reads[i])),
                        to_ms: ms(end_us(v.reads[i])),
                        outlived: over(v, v.reads[i]),
                    })
                    .collect(),
            }
        })
        .collect();
    let r = records[0];
    Object {
        key: format!(
            "{}/{}",
            r.bucket.as_deref().unwrap_or(""),
            r.key.as_deref().unwrap_or("")
        ),
        versions: all,
        reads: reads.len(),
        outlived: versions.iter().map(outlived).sum(),
        lives,
    }
}
