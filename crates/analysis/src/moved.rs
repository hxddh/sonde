//! What became of the bytes a run moved, where the store's own answers
//! prove it: a write of what the key held already, a write of what was just
//! read from another key (the store could have copied it), an answer the
//! program left before its end.
//!
//! Proved by the ETag: two answers of one ETag are of one content (an
//! object stored under a KMS key, whose ETag is no digest, is never
//! matched; an upload in parts says its ETag in a body no record holds, and
//! is told by its parts'). A run read lean has no ETags left: the reading marks what they
//! proved ([`mark`]), and nothing else is held of them.

use std::collections::{HashMap, HashSet};

use reqlog::Record;

use crate::episode::response_header;
use crate::profile::{end_us, start_us};

/// The mark of a write a lean reading leaves: `same 12` or `copy 12`, the
/// request that wrote or read the same content before. Never in a run's file.
const WAS_HEADER: &str = "x-sonde-was";
/// … and of a read left before its end: how long its body was.
const LENGTH_HEADER: &str = "x-sonde-length";

/// … and of a write, or a HEAD's answer: what it said the object is kept
/// with ([`said`]), as words, never the values.
const SAID_HEADER: &str = "x-sonde-said";

/// What is kept with an object beside its bytes, a bit each: said by the
/// write that made it, or by a HEAD's answer.
pub(crate) mod said {
    pub const TYPE: u16 = 1;
    pub const ENCODING: u16 = 1 << 1;
    pub const DISPOSITION: u16 = 1 << 2;
    pub const LANGUAGE: u16 = 1 << 3;
    pub const CACHE: u16 = 1 << 4;
    /// Metadata of the program's (`x-amz-meta-*`).
    pub const META: u16 = 1 << 5;
    /// … none of it a tool's (a file's mode or time, a digest, a put's id).
    pub const OWN: u16 = 1 << 6;
    /// A page's file, asked for by its URL: an image, a script, a style.
    pub const PAGE: u16 = 1 << 7;
    /// A copy that takes none of what its source has.
    pub const REPLACE: u16 = 1 << 8;
    /// To be kept by a cache for a week or longer, unasked.
    pub const LONG: u16 = 1 << 9;
    pub(super) const WORDS: [&str; 10] = [
        "type",
        "encoding",
        "disposition",
        "language",
        "cache",
        "meta",
        "own",
        "page",
        "replace",
        "long",
    ];
}

/// Metadata a tool keeps of its own: no word of the program's on the object.
const TOOLS: [&str; 12] = [
    "mtime",
    "atime",
    "ctime",
    "mode",
    "uid",
    "gid",
    "attrs",
    "md5",
    "md5chksum",
    "sha256",
    "crc32c",
    "putid",
];

/// What a header says is kept with the object.
pub(crate) fn said_by(name: &str, value: &str) -> u16 {
    let first = name.as_bytes().first().map(u8::to_ascii_lowercase);
    if !matches!(first, Some(b'c' | b'x')) {
        return 0;
    }
    let is = |n: &str| name.eq_ignore_ascii_case(n);
    if is("content-type") {
        let t = value.trim().to_ascii_lowercase();
        // (what an SDK says unasked is nobody's word)
        if t.is_empty() || t.ends_with("/octet-stream") || t.ends_with("form-urlencoded") {
            return 0;
        }
        let page = [
            "image/",
            "font/",
            "video/",
            "audio/",
            "text/css",
            "text/html",
        ];
        let page = page.iter().any(|p| t.starts_with(p)) || t.contains("javascript");
        said::TYPE | if page { said::PAGE } else { 0 }
    } else if is("content-encoding") {
        let real = |e: &str| !matches!(e.trim(), "" | "aws-chunked" | "identity");
        u16::from(value.split(',').any(real)) * said::ENCODING
    } else if is("content-disposition") {
        said::DISPOSITION
    } else if is("content-language") {
        said::LANGUAGE
    } else if is("cache-control") {
        said::CACHE | if kept_long(value) { said::LONG } else { 0 }
    } else if is("x-amz-metadata-directive") {
        u16::from(value.trim().eq_ignore_ascii_case("replace")) * said::REPLACE
    } else if is_meta(name) {
        let name = name.to_ascii_lowercase();
        let tool = TOOLS.iter().any(|t| name.ends_with(t));
        said::META | if tool { 0 } else { said::OWN }
    } else {
        0
    }
}

/// Whether a `Cache-Control` tells a shared or a browser's cache to keep the
/// object for a week or longer without asking.
fn kept_long(value: &str) -> bool {
    let said = value.to_ascii_lowercase();
    let mut long = false;
    for d in said.split(',').map(str::trim) {
        if matches!(d, "no-cache" | "no-store") {
            return false;
        }
        let age = d.strip_prefix("max-age=").and_then(|n| n.parse().ok());
        long |= d == "immutable" || age.is_some_and(|n: u64| n >= 7 * 86_400);
    }
    long
}

/// Whether `name` is the program's own metadata of an object.
fn is_meta(name: &str) -> bool {
    const META: &str = "x-amz-meta-";
    (name.get(..META.len())).is_some_and(|n| n.eq_ignore_ascii_case(META))
}

/// Whether a request says what its object is kept with: in its own headers,
/// or (a HEAD) in its answer's.
fn says(r: &Record) -> Option<&[reqlog::Header]> {
    match r.kind.as_str() {
        "PutObject" | "CopyObject" | "CreateMultipartUpload" => Some(r.request_headers()),
        "HeadObject" => Some(r.response_headers()),
        _ => None,
    }
}

/// What a write said its object is kept with, or a HEAD's answer.
pub(crate) fn said_of(r: &Record) -> u16 {
    let Some(headers) = says(r) else { return 0 };
    let of = |h: &reqlog::Header| match h.name == SAID_HEADER {
        true => (h.value.split(','))
            .filter_map(|w| said::WORDS.iter().position(|x| *x == w))
            .fold(0, |all, i| all | 1 << i),
        false => said_by(&h.name, &h.value),
    };
    headers.iter().fold(0, |all, h| all | of(h))
}

/// Whether a HEAD's answer had metadata of the program's own.
pub(crate) fn says_meta(r: &Record) -> bool {
    r.kind == "HeadObject" && said_of(r) & said::META != 0
}

/// Marks a write or a HEAD with what it said its object is kept with.
pub(crate) fn mark_said(r: &mut Record, what: u16) {
    if what == 0 || says(r).is_none() {
        return;
    }
    let words: Vec<&str> = (said::WORDS.iter().enumerate())
        .filter(|(i, _)| what & 1 << i != 0)
        .map(|(_, w)| *w)
        .collect();
    let mark = reqlog::Header::new(SAID_HEADER, words.join(","));
    let head = r.kind == "HeadObject";
    let lists = r.lists_mut();
    match head {
        true => lists.response_headers.push(mark),
        false => lists.request_headers.push(mark),
    }
    r.share_lists();
}

/// What a write wrote, where an answer before it had said the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Was {
    /// What the key held already, by the answer to this request.
    Same(u64),
    /// What this request had read whole from another key.
    Copy(u64),
}

fn ok(r: &Record) -> bool {
    r.status.is_some_and(|s| (200..300).contains(&s)) && !r.is_error()
}

/// An ETag as a number (never 0: none said).
pub(crate) fn tag(etag: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    etag.trim().trim_matches('"').hash(&mut h);
    h.finish().max(1)
}

/// Whether an answer's ETag says what the key holds from then on.
pub(crate) fn says_content(r: &Record) -> bool {
    r.key.is_some()
        && ok(r)
        && (matches!(r.kind.as_str(), "GetObject" | "HeadObject")
            || (r.kind == "PutObject" && r.request_bytes.get() != Some(0)))
        && r.query().iter().all(|(k, _)| k != "versionId")
}

/// Whether a record's ETag is one of what a run reads or writes: of an
/// object, or of a part of one ([`uploaded`]).
pub(crate) fn says_tag(r: &Record) -> bool {
    says_content(r) || (r.kind == "UploadPart" && ok(r))
}

/// The content of each upload in parts completed, by the place of its
/// completion: a number made of its parts' own, in their order (its ETag is
/// in a body no record holds). The same parts again are the same object.
fn uploaded(records: &[Record], tag: impl Fn(usize) -> u64) -> HashMap<usize, u64> {
    use std::hash::{Hash, Hasher};
    let upload = |r: &Record| -> Option<u64> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        crate::episode::query(r, "uploadId")?.hash(&mut h);
        Some(h.finish())
    };
    let done: Vec<(usize, u64)> = (records.iter().enumerate())
        .filter(|(_, r)| r.kind == "CompleteMultipartUpload" && ok(r))
        .filter_map(|(i, r)| Some((i, upload(r)?)))
        .collect();
    if done.len() < 2 {
        return HashMap::new();
    }
    let mut parts: HashMap<u64, std::collections::BTreeMap<u32, u64>> =
        done.iter().map(|(_, u)| (*u, Default::default())).collect();
    for (i, r) in records.iter().enumerate() {
        if r.kind == "UploadPart"
            && ok(r)
            && let Some(of) = upload(r).and_then(|u| parts.get_mut(&u))
            && let Some(n) = crate::episode::query(r, "partNumber").and_then(|n| n.parse().ok())
        {
            of.insert(n, tag(i));
        }
    }
    done.into_iter()
        .filter_map(|(i, u)| {
            let of = &parts[&u];
            // (a part copied from elsewhere, or one whose answer said no
            // ETag: which content it is, is not known)
            let whole = of.keys().copied().eq(1..=of.len() as u32);
            if of.is_empty() || !whole || of.values().any(|t| *t == 0) {
                return None;
            }
            let mut h = std::collections::hash_map::DefaultHasher::new();
            of.hash(&mut h);
            Some((i, h.finish().max(1)))
        })
        .collect()
}

fn tag_of(r: &Record) -> u64 {
    match response_header(r, "etag") {
        Some(v) if says_tag(r) => tag(v),
        _ => 0,
    }
}

/// How long the body of a read was that the program left before its end:
/// `length` as the answer said it. None of one read to its end, cut by the
/// store or by a trial.
pub(crate) fn left(r: &Record, length: u64) -> Option<u64> {
    let read = r.response_bytes.get()?;
    (r.kind == "GetObject" && ok(r) && r.rare().injected.is_none() && read < length)
        .then_some(length)
}

/// [`left`], of a record as it was read.
pub fn left_of(r: &Record) -> Option<u64> {
    if let Some(v) = response_header(r, LENGTH_HEADER) {
        return v.parse().ok();
    }
    left(r, length_of(r)?)
}

fn object(r: &Record) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (r.bucket.as_deref(), r.key.as_deref()).hash(&mut h);
    h.finish()
}

/// The most keys of one content remembered.
const ALIKE: usize = 32;

/// Lets go of the reads of one content (key, id, end; in the order they were
/// sent) that no write sent from `now` on is told by: of those ended by then,
/// the last of each key stays, of the last [`ALIKE`] keys. Those on their way
/// stay too: each may be the one a program's next write is a copy of.
fn still_said(reads: &mut Vec<Read>, now: i64) {
    let mut kept: Vec<u64> = Vec::new();
    let mut at = reads.len();
    while at > 0 {
        at -= 1;
        let (key, _, ended, _) = reads[at];
        if ended > now {
            continue;
        }
        if kept.contains(&key) || kept.len() >= ALIKE {
            reads.remove(at);
        } else {
            kept.push(key);
        }
    }
}

/// A read of a content: its key, its id, its end, and its key's last name.
type Read = (u64, u64, i64, u64);

/// A key's last name, as a number.
fn name_of(r: &Record) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let key = r.key.as_deref().unwrap_or("");
    key.trim_end_matches('/').rsplit('/').next().hash(&mut h);
    h.finish()
}

/// A content this short is had by two objects by chance (a flag, a number).
const SHORT: u64 = 64;

/// Each write of a content an answer before it said, by its place in
/// `records` (in any order); `tag` says each one's [`tag`] by its place. What is held is of
/// contents said twice alone: of a run that writes a million objects once,
/// nothing.
fn matched(records: &[Record], tag: impl Fn(usize) -> u64) -> Vec<(usize, Was)> {
    let of_parts = uploaded(records, &tag);
    let tag = |i: usize| match records[i].kind.as_str() {
        "UploadPart" => 0,
        "CompleteMultipartUpload" => of_parts.get(&i).copied().unwrap_or(0),
        _ => tag(i),
    };
    let writes = |r: &Record| matches!(r.kind.as_str(), "PutObject" | "CompleteMultipartUpload");
    let mut sorted: Vec<u64> = (0..records.len()).map(&tag).filter(|t| *t != 0).collect();
    sorted.sort_unstable();
    let twice: HashSet<u64> = sorted
        .chunk_by(|a, b| a == b)
        .filter(|same| same.len() > 1)
        .map(|same| same[0])
        .collect();
    drop(sorted);
    if !(0..records.len()).any(|i| writes(&records[i]) && twice.contains(&tag(i))) {
        return Vec::new();
    }
    let mut order: Vec<u32> = (0..records.len() as u32).collect();
    let when = |i: &u32| {
        let r = &records[*i as usize];
        (start_us(r), r.id)
    };
    if !order.is_sorted_by_key(when) {
        order.sort_unstable_by_key(when);
    }
    // what each key holds, and where each content was last read whole:
    // both by answers in before the write was sent
    let mut holds: HashMap<u64, (u64, u64, i64)> = HashMap::new();
    let mut before: HashMap<u64, (u64, i64)> = HashMap::new();
    let mut read: HashMap<u64, Vec<Read>> = HashMap::new();
    let mut out = Vec::new();
    for i in order {
        let (r, t) = (&records[i as usize], tag(i as usize));
        let write = !crate::profile::is_read(r);
        // (an upload begun or on its way changes nothing yet)
        let on_its_way = matches!(
            r.kind.as_str(),
            "CreateMultipartUpload" | "UploadPart" | "UploadPartCopy" | "AbortMultipartUpload"
        );
        if r.key.is_none() || on_its_way || (write && !ok(r)) {
            continue;
        }
        let key = object(r);
        if !twice.contains(&t) {
            if write {
                holds.remove(&key);
            }
            continue;
        }
        let (sent, ended) = (start_us(r), end_us(r));
        if write {
            let same = (holds.get(&key).filter(|h| h.0 == t)).and_then(|h| {
                [Some((h.1, h.2)), before.get(&key).copied()]
                    .into_iter()
                    .flatten()
                    .find(|h| h.1 <= sent)
            });
            // (where many objects are alike, or the content is next to none,
            // that one was read and another written like it is no copy: one
            // under the same name is. 51.1 called every write of an `x` the
            // copy of the `x` read last)
            let copy = {
                let mut of = (read.get(&t).into_iter().flatten().rev())
                    .filter(|h| h.0 != key && h.2 <= sent);
                let last = of.next();
                let short = r.request_bytes.get().is_some_and(|n| n <= SHORT);
                match last {
                    Some(l) if short || of.clone().any(|h| h.0 != l.0) => {
                        let name = name_of(r);
                        std::iter::once(l).chain(of).find(|h| h.3 == name)
                    }
                    last => last,
                }
            };
            match (same, copy) {
                (Some(h), _) => out.push((i as usize, Was::Same(h.0))),
                (None, Some(h)) => out.push((i as usize, Was::Copy(h.1))),
                _ => {}
            }
        } else if r.kind == "GetObject"
            && crate::episode::header(r, "range").is_none()
            && crate::episode::query(r, "partNumber").is_none()
            && left_of(r).is_none()
        {
            let of = read.entry(t).or_default();
            still_said(of, sent);
            of.push((key, r.id, ended, name_of(r)));
        }
        // (a read on its way does not take the place of one that ended: the
        // one before it, of the same content, is kept beside it)
        let last = holds.insert(key, (t, r.id, ended));
        match last.filter(|h| !write && h.0 == t) {
            Some(h) => {
                let of = before.entry(key).or_insert((h.1, h.2));
                if h.2 <= sent || h.2 < of.1 {
                    *of = (h.1, h.2);
                }
            }
            None => {
                before.remove(&key);
            }
        }
    }
    out
}

/// Marks each write of `records` that wrote what an answer before had said:
/// for a reading that lets the ETags go. `tags`: each record's [`tag`], in
/// blocks, each at the place of its first (0, or no block: none).
pub(crate) fn mark(records: &mut [Record], tags: Vec<(usize, Vec<u64>)>) {
    let of = marks(records, tags);
    put(records, of);
}

/// What [`mark`] marks, told while the records are only looked at.
pub(crate) fn marks(records: &[Record], tags: Vec<(usize, Vec<u64>)>) -> Vec<(usize, Was)> {
    let tag = |i: usize| {
        let after = tags.partition_point(|(from, _)| *from <= i);
        let of = after.checked_sub(1).map(|b| &tags[b]);
        of.and_then(|(from, tags)| tags.get(i - from).copied())
            .unwrap_or(0)
    };
    matched(records, tag)
}

pub(crate) fn put(records: &mut [Record], marks: Vec<(usize, Was)>) {
    for (i, was) in marks {
        let v = match was {
            Was::Same(id) => format!("same {id}"),
            Was::Copy(id) => format!("copy {id}"),
        };
        let r = &mut records[i];
        r.lists_mut()
            .response_headers
            .push(reqlog::Header::new(WAS_HEADER, v));
    }
}

/// How long an answer said its body was.
pub(crate) fn length_of(r: &Record) -> Option<u64> {
    response_header(r, "content-length")?.parse().ok()
}

/// Marks a read left before its end, of `length`.
pub(crate) fn mark_left(r: &mut Record, length: u64) {
    if let Some(n) = left(r, length) {
        r.lists_mut()
            .response_headers
            .push(reqlog::Header::new(LENGTH_HEADER, n.to_string()));
    }
}

/// [`mark`] and [`mark_left`] of a run read whole, before its ETags go.
pub(crate) fn mark_of(records: &mut [Record]) {
    let tags: Vec<u64> = records.iter().map(tag_of).collect();
    mark(records, vec![(0, tags)]);
    for r in records {
        if let Some(n) = length_of(r) {
            mark_left(r, n);
        }
        mark_said(r, said_of(r));
    }
}

/// Each write of a content an answer before it said, by its place in
/// `records`: as a lean reading marked it, or by the ETags there are.
pub fn writes(records: &[Record]) -> Vec<(usize, Was)> {
    let marked: Vec<(usize, Was)> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r.kind.as_str(), "PutObject" | "CompleteMultipartUpload"))
        .filter_map(|(i, r)| {
            let (how, id) = response_header(r, WAS_HEADER)?.split_once(' ')?;
            let id = id.parse().ok()?;
            Some((
                i,
                match how {
                    "same" => Was::Same(id),
                    _ => Was::Copy(id),
                },
            ))
        })
        .collect();
    if !marked.is_empty() {
        return marked;
    }
    matched(records, |i| tag_of(&records[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64, kind: &str, key: &str, etag: &str) -> Record {
        let mut r = Record {
            id,
            kind: kind.into(),
            method: if kind == "GetObject" { "GET" } else { "PUT" }.into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: 5.0,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10)
                .unwrap(),
            request_bytes: Some(10).into(),
            response_bytes: Some(10).into(),
            ..Default::default()
        };
        r.lists_mut().response_headers = vec![
            reqlog::Header::new("ETag", etag),
            reqlog::Header::new("Content-Length", "10"),
        ];
        r
    }

    fn both(rs: &[Record]) -> Vec<(usize, Was)> {
        let whole = writes(rs);
        // (marked by a reading that lets the ETags go: the same)
        let mut lean = rs.to_vec();
        mark_of(&mut lean);
        for r in &mut lean {
            crate::run::lean(r);
            assert!(response_header(r, "etag").is_none());
        }
        assert_eq!(writes(&lean), whole);
        whole
    }

    #[test]
    fn a_write_of_what_another_key_answered_is_a_copy() {
        let rs = [
            rec(1, "GetObject", "in/a", "\"x\""),
            rec(2, "PutObject", "out/a", "\"x\""),
            rec(3, "GetObject", "in/b", "\"y\""),
            // (changed on its way: no copy)
            rec(4, "PutObject", "out/b", "\"z\""),
        ];
        assert_eq!(both(&rs), [(1, Was::Copy(1))]);
    }

    #[test]
    fn contents_alike_by_chance_are_no_copies() {
        // many objects hold the same: a write like them is a copy of the one
        // under its own name, not of the one read last
        let rs = [
            rec(1, "GetObject", "in/a", "\"x\""),
            rec(2, "GetObject", "in/b", "\"x\""),
            rec(3, "PutObject", "log/1", "\"x\""),
            rec(4, "PutObject", "out/a", "\"x\""),
        ];
        assert_eq!(both(&rs), [(3, Was::Copy(1))]);
        // next to nothing in it: only under its name
        let mut rs = [
            rec(1, "GetObject", "in/a", "\"x\""),
            rec(2, "PutObject", "done/1", "\"x\""),
            rec(3, "PutObject", "out/a", "\"x\""),
        ];
        for r in &mut rs[1..] {
            r.request_bytes = Some(2).into();
        }
        assert_eq!(both(&rs), [(2, Was::Copy(1))]);
    }

    #[test]
    fn a_key_written_again_the_same_is_said_until_something_else_is_written() {
        let rs = [
            rec(1, "PutObject", "s", "\"x\""),
            rec(2, "PutObject", "s", "\"x\""),
            rec(3, "PutObject", "s", "\"y\""),
            rec(4, "PutObject", "s", "\"x\""),
            // read, and written back as it was
            rec(5, "GetObject", "s", "\"x\""),
            rec(6, "PutObject", "s", "\"x\""),
        ];
        assert_eq!(both(&rs), [(1, Was::Same(1)), (5, Was::Same(5))]);
    }

    #[test]
    fn a_write_sent_before_the_read_was_answered_is_no_copy_of_it() {
        let mut rs = [
            rec(1, "GetObject", "in/a", "\"x\""),
            rec(2, "PutObject", "out/a", "\"x\""),
        ];
        rs[0].latency_ms = 50.0;
        assert_eq!(both(&rs), []);
    }

    #[test]
    fn an_answer_left_before_its_end_says_how_long_it_was() {
        let mut r = rec(1, "GetObject", "a", "\"x\"");
        assert_eq!(left_of(&r), None);
        r.response_bytes = Some(4).into();
        assert_eq!(left_of(&r), Some(10));
        let mut lean = [r];
        mark_of(&mut lean);
        crate::run::lean(&mut lean[0]);
        assert_eq!(left_of(&lean[0]), Some(10));
    }
}
