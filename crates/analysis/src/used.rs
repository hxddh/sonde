//! What became of the bytes a run moved: read for the first time or read
//! again as they were, left before their end, read to be written as they
//! were; written new, as the key held them already, or over by the run
//! itself later. And the way they went: the folder read, the line of the
//! program, the folder written.
//!
//! Told by the requests and their answers alone. What the program did with
//! bytes it read once is not known, and not said: `first` is not "useful".

use std::collections::{BTreeMap, HashMap, HashSet};

use reqlog::Record;
use serde::Serialize;

use crate::moved::{Was, left_of};
use crate::phrase::{Phrase, p};
use crate::profile::{end_us, start_us};

/// The folders and the lines a way is said of; the rest together.
const NAMED: usize = 7;

/// What became of a request's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum As {
    /// Read for the first time since the object was written.
    First,
    /// Read before, nothing written to the object between.
    Again,
    /// Read whole and written as it was to another key; and the write of it.
    Copied,
    /// Sent of an answer the program left before its end.
    Left,
    New,
    /// What the key held already.
    Same,
    /// Written over, in this very run, with something else.
    Replaced,
    /// Of a request that failed.
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bytes {
    pub bytes: u64,
    pub requests: usize,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    #[serde(rename = "as")]
    pub became: As,
    pub bytes: u64,
    pub requests: usize,
}

/// Bytes one line of the program read from a folder, or wrote to one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Way {
    /// `read` or `write`.
    pub op: &'static str,
    /// None: the folders past those named, together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// None: the lines past those named, or not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(rename = "as")]
    pub became: As,
    pub bytes: u64,
    pub requests: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Used {
    pub read: Bytes,
    pub written: Bytes,
    /// Of all of it, what changed nothing: read again, left, copied through
    /// the program, written as it was.
    pub idle_bytes: u64,
    pub ways: Vec<Way>,
    pub phrases: Vec<Phrase>,
    pub text: String,
}

/// How much of `[a, b)` is in `held` already (its spans apart, in order),
/// which holds it from then on.
fn hold(held: &mut Vec<(u64, u64)>, a: u64, b: u64) -> u64 {
    if b <= a {
        return 0;
    }
    let from = held.partition_point(|s| s.1 < a);
    let to = held.partition_point(|s| s.0 <= b);
    let (mut lo, mut hi, mut had) = (a, b, 0);
    for s in &held[from..to] {
        had += s.1.min(b).saturating_sub(s.0.max(a));
        lo = lo.min(s.0);
        hi = hi.max(s.1);
    }
    held.splice(from..to, [(lo, hi)]);
    had
}

/// None where no byte was read or written.
pub(crate) fn used(records: &[Record]) -> Option<Used> {
    // the requests that move an object's bytes, each object's together, in
    // the order they were sent
    let moves = |r: &Record| -> bool {
        r.key.is_some()
            && matches!(
                r.kind.as_str(),
                "GetObject" | "PutObject" | "UploadPart" | "PostObject"
            )
    };
    let changes = |r: &Record| -> bool {
        r.key.is_some() && !crate::profile::is_read(r) && !r.kind.starts_with("UploadPart")
    };
    let was: HashMap<usize, Was> = crate::moved::writes(records).into_iter().collect();
    // (half of each hash, and the names where two are alike: of a million
    // requests, 8 MB where the whole of it takes 16)
    let mut order: Vec<(u32, u32)> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| moves(r) || changes(r))
        .map(|(i, r)| (crate::profile::object_of(r) as u32, i as u32))
        .collect();
    let name = |i: u32| {
        let r = &records[i as usize];
        (r.bucket.as_deref(), r.key.as_deref())
    };
    order.sort_unstable_by(|a, b| {
        let at = |i: u32| (start_us(&records[i as usize]), records[i as usize].id);
        a.0.cmp(&b.0)
            .then_with(|| name(a.1).cmp(&name(b.1)))
            .then_with(|| at(a.1).cmp(&at(b.1)))
    });
    let sources: HashSet<u64> = was
        .values()
        .filter_map(|w| match w {
            Was::Copy(id) => Some(*id),
            Was::Same(_) => None,
        })
        .collect();
    let mut ways: BTreeMap<(bool, u32, u32, As), (u64, usize)> = BTreeMap::new();
    let mut folders: HashMap<String, u32> = HashMap::new();
    let mut places: HashMap<Option<String>, u32> = HashMap::new();
    let mut add = |r: &Record, became: As, bytes: u64, request: bool| {
        if bytes == 0 && !request {
            return;
        }
        let name = crate::profile::prefix_of(r);
        let n = folders.len() as u32;
        let folder = *folders.entry(name).or_insert(n);
        let n = places.len() as u32;
        let place = *places
            .entry(sonde_proxy::callers::edit_place(r))
            .or_insert(n);
        let w = ways
            .entry((!crate::profile::is_read(r), folder, place, became))
            .or_default();
        w.0 += bytes;
        w.1 += request as usize;
    };
    for object in order.chunk_by(|a, b| a.0 == b.0 && name(a.1) == name(b.1)) {
        let mut held: Vec<(u64, u64)> = Vec::new();
        let mut content: Option<&str> = None;
        for (n, &(_, i)) in object.iter().enumerate() {
            let r = &records[i as usize];
            if r.kind == "GetObject" {
                let bytes = r.response_bytes.get().unwrap_or(0);
                if r.is_error() {
                    add(r, As::Failed, bytes, true);
                    continue;
                }
                // (someone else wrote it between: nothing of it was read)
                let now = crate::run::content_of(r);
                if now.is_some() && content.is_some() && now != content {
                    held.clear();
                }
                content = now.or(content);
                let from = crate::request::placed(r).map_or(0, |(a, _, _)| a);
                let had = hold(&mut held, from, from.saturating_add(bytes)).min(bytes);
                if left_of(r).is_some() {
                    add(r, As::Left, bytes, true);
                } else if sources.contains(&r.id) {
                    add(r, As::Copied, bytes, true);
                } else {
                    // (counted once, as what most of it was)
                    let again = had * 2 > bytes;
                    add(r, As::Again, had, again);
                    add(r, As::First, bytes - had, !again);
                }
                continue;
            }
            if changes(r) && !r.is_error() {
                held.clear();
                content = None;
            }
            if !moves(r) {
                continue;
            }
            let bytes = r.request_bytes.get().unwrap_or(0);
            let became = if r.is_error() {
                As::Failed
            } else {
                match was.get(&(i as usize)) {
                    Some(Was::Same(_)) => As::Same,
                    Some(Was::Copy(_)) => As::Copied,
                    None => {
                        // (by a write after it was answered, of something
                        // else: one that wrote the same kept it)
                        let over = r.kind != "UploadPart"
                            && object[n + 1..].iter().any(|&(_, j)| {
                                let w = &records[j as usize];
                                matches!(
                                    w.kind.as_str(),
                                    "PutObject" | "CompleteMultipartUpload" | "CopyObject"
                                ) && !w.is_error()
                                    && start_us(w) >= end_us(r)
                                    && !matches!(was.get(&(j as usize)), Some(Was::Same(_)))
                            });
                        if over { As::Replaced } else { As::New }
                    }
                }
            };
            add(r, became, bytes, true);
        }
    }
    let sum = |write: bool| -> Bytes {
        let mut parts: BTreeMap<As, (u64, usize)> = BTreeMap::new();
        for ((w, _, _, became), (bytes, n)) in &ways {
            if *w == write {
                let x = parts.entry(*became).or_default();
                x.0 += bytes;
                x.1 += n;
            }
        }
        Bytes {
            bytes: parts.values().map(|x| x.0).sum(),
            requests: parts.values().map(|x| x.1).sum(),
            parts: parts
                .into_iter()
                .map(|(became, (bytes, requests))| Part {
                    became,
                    bytes,
                    requests,
                })
                .collect(),
        }
    };
    let (read, written) = (sum(false), sum(true));
    if read.bytes + written.bytes == 0 {
        return None;
    }
    // the folders of each side and the lines that moved the most
    let most = |of: &dyn Fn(&(bool, u32, u32, As)) -> Option<u32>| -> HashSet<u32> {
        let mut by: HashMap<u32, u64> = HashMap::new();
        for (k, (bytes, _)) in &ways {
            if let Some(x) = of(k) {
                *by.entry(x).or_default() += bytes;
            }
        }
        let mut by: Vec<(u32, u64)> = by.into_iter().collect();
        by.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        by.into_iter().take(NAMED).map(|x| x.0).collect()
    };
    let from = most(&|k| (!k.0).then_some(k.1));
    let to = most(&|k| k.0.then_some(k.1));
    let at = most(&|k| Some(k.2));
    let folder_names: HashMap<u32, &String> = folders.iter().map(|(n, i)| (*i, n)).collect();
    let place_names: HashMap<u32, &Option<String>> = places.iter().map(|(n, i)| (*i, n)).collect();
    type Named = (bool, Option<String>, Option<String>, As);
    let mut told: BTreeMap<Named, (u64, usize)> = BTreeMap::new();
    for ((write, folder, place, became), (bytes, n)) in &ways {
        let side = if *write { &to } else { &from };
        let folder = side.contains(folder).then(|| folder_names[folder].clone());
        let place = at
            .contains(place)
            .then(|| place_names[place].clone())
            .flatten();
        let x = told.entry((*write, folder, place, *became)).or_default();
        x.0 += bytes;
        x.1 += n;
    }
    let mut ways: Vec<Way> = told
        .into_iter()
        .map(|((write, folder, place, became), (bytes, requests))| Way {
            op: if write { "write" } else { "read" },
            folder,
            place,
            became,
            bytes,
            requests,
        })
        .collect();
    ways.sort_by(|a, b| {
        a.op.cmp(b.op)
            .then(b.bytes.cmp(&a.bytes))
            .then_with(|| (&a.folder, &a.place, a.became).cmp(&(&b.folder, &b.place, b.became)))
    });
    let of = |side: &Bytes, became: As| {
        side.parts
            .iter()
            .find(|x| x.became == became)
            .map_or(0, |x| x.bytes)
    };
    let copied = of(&read, As::Copied) + of(&written, As::Copied);
    let idle = [
        ("data.again", of(&read, As::Again)),
        ("data.copied", copied),
        ("data.left", of(&read, As::Left)),
        ("data.same", of(&written, As::Same)),
    ];
    let idle_bytes: u64 = idle.iter().map(|x| x.1).sum();
    let size = |n: u64| sonde_fmt::bytes(n);
    let mut phrases = vec![p(
        "data.moved",
        &[("read", size(read.bytes)), ("written", size(written.bytes))],
    )];
    let all = read.bytes + written.bytes;
    if idle_bytes * 100 >= all {
        let pct = sonde_fmt::percent(idle_bytes as f64 / all as f64);
        phrases.push(p("data.idle", &[("size", size(idle_bytes)), ("pct", pct)]));
        for (n, (key, bytes)) in idle.iter().filter(|x| x.1 * 100 >= all).enumerate() {
            if n > 0 {
                phrases.push(p("split.and", &[]));
            }
            phrases.push(p(key, &[("size", size(*bytes))]));
        }
    }
    let over = of(&written, As::Replaced);
    if over * 100 >= all {
        phrases.push(p("data.replaced", &[("size", size(over))]));
    }
    Some(Used {
        read,
        written,
        idle_bytes,
        ways,
        text: crate::phrase::en(&phrases),
        phrases,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64, kind: &str, key: &str, etag: &str, bytes: u64) -> Record {
        let read = kind == "GetObject";
        let mut r = Record {
            id,
            kind: kind.into(),
            method: if read { "GET" } else { "PUT" }.into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: 5.0,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10)
                .unwrap(),
            ..Default::default()
        };
        if read {
            r.response_bytes = Some(bytes).into();
        } else {
            r.request_bytes = Some(bytes).into();
        }
        r.lists_mut().response_headers = vec![reqlog::Header::new("ETag", etag)];
        r
    }

    fn parts(b: &Bytes) -> Vec<(As, u64, usize)> {
        b.parts
            .iter()
            .map(|x| (x.became, x.bytes, x.requests))
            .collect()
    }

    #[test]
    fn spans_held_count_what_is_read_again_once() {
        let mut held = Vec::new();
        assert_eq!(hold(&mut held, 0, 10), 0);
        assert_eq!(hold(&mut held, 20, 30), 0);
        assert_eq!(hold(&mut held, 5, 25), 10);
        assert_eq!(held, [(0, 30)]);
        assert_eq!(hold(&mut held, 30, 40), 0);
        assert_eq!(held, [(0, 40)]);
        assert_eq!(hold(&mut held, 0, 40), 40);
    }

    #[test]
    fn each_byte_moved_is_one_thing_and_they_add_up() {
        let rs = [
            rec(1, "PutObject", "s/a", "x", 100),
            // over by the next: replaced
            rec(2, "PutObject", "s/a", "y", 100),
            rec(3, "PutObject", "s/a", "y", 100),
            rec(4, "GetObject", "s/a", "y", 100),
            rec(5, "GetObject", "s/a", "y", 100),
            rec(6, "GetObject", "in/b", "z", 50),
            rec(7, "PutObject", "out/b", "z", 50),
        ];
        let u = used(&rs).unwrap();
        assert_eq!(
            parts(&u.read),
            [
                (As::First, 100, 1),
                (As::Again, 100, 1),
                (As::Copied, 50, 1)
            ]
        );
        assert_eq!(
            parts(&u.written),
            [
                (As::Copied, 50, 1),
                (As::New, 100, 1),
                (As::Same, 100, 1),
                (As::Replaced, 100, 1)
            ]
        );
        assert_eq!(
            (u.read.bytes, u.written.bytes, u.idle_bytes),
            (250, 350, 300)
        );
        assert_eq!(
            u.ways.iter().map(|w| w.bytes).sum::<u64>(),
            u.read.bytes + u.written.bytes
        );
    }

    #[test]
    fn what_was_read_before_a_write_is_read_for_the_first_time_after_it() {
        let rs = [
            rec(1, "GetObject", "s", "x", 10),
            rec(2, "PutObject", "s", "y", 10),
            rec(3, "GetObject", "s", "y", 10),
        ];
        assert_eq!(parts(&used(&rs).unwrap().read), [(As::First, 20, 2)]);
        // and by someone else's
        let rs = [
            rec(1, "GetObject", "s", "x", 10),
            rec(2, "GetObject", "s", "y", 10),
        ];
        assert_eq!(parts(&used(&rs).unwrap().read), [(As::First, 20, 2)]);
    }
}
