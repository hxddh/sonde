use std::collections::BTreeMap;

use super::said::{At, at, done, place, shared};
use super::*;
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;
use sonde_proxy::callers;

// data a run lost without a word, read from what came of its requests (50.0):
// a data set's part written over by the next part; a file of a format that is
// never empty, stored empty; names that came after the look a job went by,
// swept with those it had read; a log read on from where the one before it
// ended; an upload that another aborted under who sent it; a storage class
// that a move did not take along. Each is said of what happened.

pub(super) fn found(
    ctx: &Ctx,
    out: &mut Vec<Observation>,
    key: &'static str,
    args: &[(&'static str, String)],
    ids: &BTreeSet<u64>,
    keys: &[At],
) {
    let buckets: BTreeSet<&str> = keys.iter().map(|(b, _)| *b).collect();
    let mut args = args.to_vec();
    args.push(("n", keys.len().to_string()));
    args.push(("s", plural(keys.len())));
    args.push(("key", keys.first().map(|k| place(*k)).unwrap_or_default()));
    args.push(("prefix", shared(keys.iter().copied())));
    out.push(
        warn(p(key, &args), ctx.of_records(&mut ids.iter().copied()))
            .weigh(ids.len(), 0, ctx.total)
            .across(buckets),
    );
}

pub(super) fn function(r: &Record) -> Option<String> {
    Some(callers::path(r).first()?.rsplit_once(' ')?.1.to_string())
}

fn extension(key: &str) -> Option<String> {
    let name = &key[folder_of(key).len()..];
    Some(name.rsplit_once('.')?.1.to_ascii_lowercase())
}

pub(super) fn sent<'a>(records: &'a [Record], of: &dyn Fn(&Record) -> bool) -> Vec<&'a Record> {
    let mut all: Vec<&Record> = records.iter().filter(|r| of(r)).collect();
    all.sort_unstable_by_key(|r| (start_us(r), r.id));
    all
}

/// A part of a data set that the run itself wrote over with another, nothing
/// having read the first (`obs.partlost`): a writer that names its files
/// from 0 at every call, called once a batch. Not of one that only grows
/// (the day so far, written whole each time).
pub(super) fn part_lost(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let part = |r: &Record| {
        writes_object(r)
            && r.kind != "CopyObject"
            && r.key.as_deref().is_some_and(|k| {
                matches!(extension(k).as_deref(), Some("parquet" | "orc" | "avro"))
                    && k[folder_of(k).len()..].bytes().any(|c| c.is_ascii_digit())
            })
    };
    let mut twice: HashMap<At, u32> = HashMap::new();
    for k in ctx.records.iter().filter(|r| part(r)).filter_map(at) {
        *twice.entry(k).or_default() += 1;
    }
    // (written twice, a set may be built anew, as large or less; again and
    // again with nobody to read it, it is a batch's)
    let least = ctx.at(3, 2) as u32;
    twice.retain(|_, n| *n >= least);
    if twice.is_empty() {
        return;
    }
    let gone: BTreeSet<(i64, &str, &str)> = crate::publish::deleted(ctx.records, ctx.batches())
        .into_iter()
        .map(|(i, b, k)| (start_us(&ctx.records[i]), b, k))
        .collect();
    // (an upload's bytes are its parts')
    let mut sizes: HashMap<u64, u64> = HashMap::new();
    for (_, bytes, _, ids) in super::small::uploads(ctx) {
        sizes.extend(ids.into_iter().map(|id| (id, bytes)));
    }
    let size = |r: &Record| match r.kind.as_str() {
        "PutObject" => r.request_bytes.get(),
        _ => sizes.get(&r.id).copied(),
    };
    let copied: HashSet<(String, String)> = (ctx.records.iter())
        .filter(|r| writes_object(r))
        .filter_map(crate::stored::copy_source)
        .collect();
    let mut stands: HashMap<At, &Record> = HashMap::new();
    let mut lost: BTreeMap<At, (BTreeSet<u64>, bool)> = BTreeMap::new();
    let of = |r: &Record| at(r).is_some_and(|k| twice.contains_key(&k));
    for r in sent(ctx.records, &of) {
        let Some(k) = at(r) else { continue };
        if r.kind == "GetObject" && !r.is_error() {
            stands.remove(&k);
        } else if part(r) {
            let Some(was) = stands.insert(k, r) else {
                continue;
            };
            let deleted = gone
                .range((end_us(was), "", "")..(start_us(r), "", ""))
                .any(|(_, b, x)| (*b, *x) == k);
            let one = callers::pid(was) == callers::pid(r);
            let (Some(a), Some(b)) = (size(was), size(r)) else {
                continue;
            };
            if one && !deleted && a != b {
                let e = lost.entry(k).or_default();
                e.0.extend([was.id, r.id]);
                e.1 |= b < a;
            }
        }
    }
    lost.retain(|(b, k), _| !copied.contains(&(b.to_string(), k.to_string())));
    if lost.len() < ctx.at(2, 1) || !lost.values().any(|(_, less)| *less) {
        return;
    }
    let ids: BTreeSet<u64> = lost.values().flat_map(|(ids, _)| ids).copied().collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.partlost", &[], &ids, &keys);
}

/// Files of a format that is never empty, stored with no bytes and left so
/// (`obs.emptied`): a stream read to its end once already, a file not yet
/// closed.
pub(super) fn emptied(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let never = |k: &str| {
        extension(k).is_some_and(|x| {
            matches!(
                &*x,
                "gz" | "tgz"
                    | "bz2"
                    | "xz"
                    | "zst"
                    | "zip"
                    | "tar"
                    | "7z"
                    | "parquet"
                    | "orc"
                    | "avro"
                    | "arrow"
                    | "feather"
                    | "npy"
                    | "npz"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "webp"
                    | "tif"
                    | "tiff"
                    | "pdf"
                    | "xlsx"
                    | "docx"
                    | "pptx"
                    | "mp4"
                    | "mov"
                    | "wav"
                    | "sqlite"
            )
        })
    };
    let mut empty: BTreeMap<At, u64> = BTreeMap::new();
    let nothing = |r: &Record| {
        r.kind == "PutObject"
            && done(r)
            && r.request_bytes.get() == Some(0)
            && r.key.as_deref().is_some_and(never)
    };
    if !ctx.records.iter().any(nothing) {
        return;
    }
    for r in sent(ctx.records, &|r| writes_object(r)) {
        let Some(k) = at(r) else { continue };
        if nothing(r) {
            empty.insert(k, r.id);
        } else {
            empty.remove(&k);
        }
    }
    for (_, b, k) in crate::publish::deleted(ctx.records, ctx.batches()) {
        empty.remove(&(b, k));
    }
    // (looked into since: whether it is empty is what the program asks)
    for r in ctx.records.iter().filter(|r| r.kind == "GetObject") {
        if at(r).is_some_and(|k| empty.contains_key(&k)) {
            empty.remove(&at(r).unwrap_or_default());
        }
    }
    if empty.is_empty() {
        return;
    }
    let ids = empty.values().copied().collect();
    let keys: Vec<At> = empty.into_keys().collect();
    found(ctx, out, "obs.emptied", &[], &ids, &keys);
}

/// A listing, and which of the run's it is by its start.
type Look<'a> = (usize, &'a Record);

/// Listings by their start, with the earliest end up to each, and from each
/// on: whether one ended before a time, or began and ended between two, is a
/// search.
struct Looks<'a> {
    all: Vec<Look<'a>>,
    first_end: Vec<i64>,
    later_end: Vec<i64>,
}

impl<'a> Looks<'a> {
    fn of(all: Vec<Look<'a>>) -> Self {
        let mut first_end: Vec<i64> = all.iter().map(|(_, l)| end_us(l)).collect();
        let mut later_end = first_end.clone();
        for n in 1..all.len() {
            first_end[n] = first_end[n].min(first_end[n - 1]);
            let m = all.len() - 1 - n;
            later_end[m] = later_end[m].min(later_end[m + 1]);
        }
        Looks {
            all,
            first_end,
            later_end,
        }
    }
}

/// Objects that came after the listing a job read by, and that a later look
/// deleted with those it had read (`obs.sweptunread`): nothing in the run
/// ever read them. Said where more of the same kind were read than not.
pub(super) fn swept_unread(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let gone = crate::publish::deleted(records, ctx.batches());
    if gone.is_empty() {
        return;
    }
    let mut read: HashMap<At, i64> = HashMap::new();
    for r in records.iter().filter(|r| r.kind == "GetObject" && done(r)) {
        if let Some(k) = at(r) {
            let end = read.entry(k).or_insert(i64::MAX);
            *end = (*end).min(end_us(r));
        }
    }
    if !gone.iter().any(|(_, b, k)| read.contains_key(&(*b, *k))) {
        return;
    }
    let reads_there: HashSet<Option<String>> = (records.iter())
        .filter(|r| r.kind == "GetObject" && done(r))
        .map(callers::thread_of)
        .collect();
    let copied: HashSet<(String, String)> = (records.iter())
        .filter(|r| writes_object(r))
        .filter_map(crate::stored::copy_source)
        .collect();
    let looks: Vec<&Record> = sent(records, &|r| reqlog::is_listing(&r.kind) && done(r));
    // when each deleted name was there: stored in the run, else first listed
    let of: HashSet<At> = gone.iter().map(|(_, b, k)| (*b, *k)).collect();
    let mut came: HashMap<(&str, String), (i64, u64)> = HashMap::new();
    for l in &looks {
        let Some((b, said)) = l.bucket.as_deref().zip(l.header(reqlog::LISTED_HEADER)) else {
            continue;
        };
        for (k, ..) in reqlog::named(said) {
            if of.contains(&(b, &*k)) {
                came.entry((b, k.into_owned()))
                    .or_insert((start_us(l), l.id));
            }
        }
    }
    let mut kept: HashMap<At, &Record> = HashMap::new();
    for r in records.iter().filter(|r| writes_object(r)) {
        if let Some(k) = at(r).filter(|k| of.contains(k)) {
            came.insert((k.0, k.1.to_string()), (end_us(r), r.id));
            kept.insert(k, r);
        }
    }
    // (taken back by the thread that had put it there, not a job's sweep)
    let taken_back = |i: usize, k: &At| {
        kept.get(k)
            .is_some_and(|w| callers::together(w, &records[i]))
            && !reads_there.contains(&callers::thread_of(&records[i]))
    };
    // each folder's deletes by one line, of one kind of name
    type Kind<'a> = (&'a str, &'a str, Option<String>, Option<String>);
    let mut kinds: BTreeMap<Kind, Vec<(usize, At)>> = BTreeMap::new();
    for (i, b, k) in &gone {
        let kind = (*b, folder_of(k), extension(k), function(&records[*i]));
        kinds.entry(kind).or_default().push((*i, (*b, *k)));
    }
    let mut by_prefix: BTreeMap<(&str, String), Vec<Look>> = BTreeMap::new();
    for (n, l) in looks.iter().enumerate() {
        if let Some((b, p)) = l.bucket.as_deref().zip(query(l, "prefix")) {
            let of = by_prefix.entry((b, p.to_string())).or_default();
            of.push((n, *l));
        }
    }
    let mut whole_of: HashMap<(&str, Vec<&str>), Looks> = HashMap::new();
    let mut lost: BTreeMap<At, [u64; 2]> = BTreeMap::new();
    for ((b, folder, ..), all) in &kinds {
        let was = |i: usize, k: &At| read.get(k).is_some_and(|t| *t <= start_us(&records[i]));
        let mut after: Vec<i64> = (all.iter())
            .filter(|(i, k)| was(*i, k))
            .map(|(_, k)| read[k])
            .collect();
        if after.is_empty() {
            continue;
        }
        after.sort_unstable();
        // the looks at the whole folder, answered by a search and shared
        // with the folders beside it; those at some names of it, one by one
        // (each delete asking each of the run's listings was a third of a
        // million requests' time)
        let above: Vec<&str> = (0..=folder.len())
            .filter_map(|n| folder.get(..n))
            .filter(|p| by_prefix.contains_key(&(*b, p.to_string())))
            .collect();
        let shared = whole_of
            .entry((*b, above))
            .or_insert_with_key(|(b, above)| {
                let mut all: Vec<Look> = (above.iter())
                    .flat_map(|p| by_prefix[&(*b, p.to_string())].iter().copied())
                    .collect();
                all.sort_unstable_by_key(|(n, _)| *n);
                Looks::of(all)
            });
        let Looks {
            all: whole,
            first_end,
            later_end,
        } = &*shared;
        let mut some: Vec<(usize, &str, &Record)> = (by_prefix)
            .range((*b, folder.to_string())..)
            .take_while(|((of, p), _)| of == b && p.starts_with(folder))
            .filter(|((_, p), _)| p != folder)
            .flat_map(|((_, p), all)| all.iter().map(|(n, l)| (*n, p.as_str(), *l)))
            .collect();
        some.sort_unstable_by_key(|(n, ..)| *n);
        let mut unread: Vec<(At, [u64; 2])> = Vec::new();
        for (i, k) in all {
            if read.contains_key(k)
                || copied.contains(&(k.0.to_string(), k.1.to_string()))
                || taken_back(*i, k)
            {
                continue;
            }
            let Some((t, by)) = came.get(&(k.0, k.1.to_string())) else {
                continue;
            };
            let delete = start_us(&records[*i]);
            // a look before it came, what that look named read, and it
            // deleted by one after
            let some = || some.iter().filter(|(_, p, _)| k.1.starts_with(p));
            let before = (whole.get(first_end.partition_point(|e| e > t)).copied())
                .into_iter()
                .chain(some().map(|(n, _, l)| (*n, *l)).find(|l| end_us(l.1) <= *t))
                .min_by_key(|(n, _)| *n);
            let Some(before) = before.map(|(_, l)| end_us(l)) else {
                continue;
            };
            let from = whole.partition_point(|(_, l)| start_us(l) < *t);
            let seen = later_end.get(from).is_some_and(|e| *e <= delete)
                || some().any(|(_, _, l)| start_us(l) >= *t && end_us(l) <= delete);
            let next = after.partition_point(|r| *r < before);
            if seen && after.get(next).is_some_and(|r| *r <= delete) {
                unread.push((*k, [*by, records[*i].id]));
            }
        }
        if unread.len() <= after.len() {
            lost.extend(unread);
        }
    }
    if lost.len() < ctx.at(2, 1) {
        return;
    }
    let ids = lost.values().flatten().copied().collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.sweptunread", &[], &ids, &keys);
}

/// A file read on from an offset past its end (416), as it had been begun
/// anew since, and not read from its start after (`obs.offsetlost`): what
/// the new one begins with is never read.
pub(super) fn offset_lost(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let from = |r: &Record| -> Option<u64> {
        let range = header(r, "range")?.strip_prefix("bytes=")?;
        range.split('-').next()?.parse().ok()
    };
    let past = |r: &Record| {
        r.kind == "GetObject" && r.status == Some(416) && from(r).is_some_and(|n| n > 0)
    };
    let of: HashSet<At> = records.iter().filter(|r| past(r)).filter_map(at).collect();
    if of.is_empty() {
        return;
    }
    let mut size: HashMap<At, (u64, u64)> = HashMap::new();
    let mut knew: HashSet<At> = HashSet::new();
    let mut lost: BTreeMap<At, (Vec<u64>, u64)> = BTreeMap::new();
    for r in sent(records, &|r| at(r).is_some_and(|k| of.contains(&k))) {
        let Some(k) = at(r) else { continue };
        if writes_object(r) {
            match r.request_bytes.get().filter(|_| r.kind == "PutObject") {
                Some(n) => size.insert(k, (n, r.id)),
                None => size.remove(&k),
            };
        } else if past(r) {
            let n = from(r).unwrap_or(0);
            let said = (r.rare().error_body.as_deref()).and_then(|b| {
                b.split_once("<ActualObjectSize>")?
                    .1
                    .split('<')
                    .next()?
                    .parse()
                    .ok()
            });
            let has = said.or(size.get(&k).map(|s| s.0));
            if knew.contains(&k) && has.is_some_and(|has| has < n) && !lost.contains_key(&k) {
                let mut ids = vec![r.id];
                ids.extend(size.get(&k).map(|s| s.1));
                lost.insert(k, (ids, n));
            }
        } else if r.kind == "GetObject" && !r.is_error() {
            knew.insert(k);
            if from(r).unwrap_or(0) == 0 {
                lost.remove(&k);
            }
        }
    }
    let Some((_, (_, n))) = lost.first_key_value() else {
        return;
    };
    let offset = human(*n);
    let ids = lost.values().flat_map(|(ids, _)| ids).copied().collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.offsetlost", &[("size", offset)], &ids, &keys);
}

/// Uploads aborted by who found them in a listing of the unfinished, while
/// their sender still sent (`obs.abortedinuse`): its next part, or the
/// completion, was answered that there is no such upload.
pub(super) fn aborted_in_use(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let aborts = |r: &Record| r.kind == "AbortMultipartUpload" && done(r);
    if !(records.iter()).any(|r| r.kind == "ListMultipartUploads") || !records.iter().any(aborts) {
        return;
    }
    let mut listed: Vec<(Option<u32>, Option<String>, i64)> = Vec::new();
    let mut aborted: HashMap<&str, &Record> = HashMap::new();
    let mut lost: BTreeMap<At, [u64; 2]> = BTreeMap::new();
    for r in sent(records, &|_| true) {
        match r.kind.as_str() {
            "ListMultipartUploads" => listed.push((callers::pid(r), function(r), end_us(r))),
            "AbortMultipartUpload" if done(r) => {
                let by = (callers::pid(r), function(r));
                if let Some(id) = query(r, "uploadId")
                    && listed
                        .iter()
                        .any(|l| (l.0, &l.1) == (by.0, &by.1) && l.2 <= start_us(r))
                {
                    aborted.entry(id).or_insert(r);
                }
            }
            "UploadPart" | "CompleteMultipartUpload" if r.status == Some(404) => {
                if let Some(a) = query(r, "uploadId").and_then(|id| aborted.get(id))
                    && start_us(r) >= end_us(a)
                    && !sondes_fault(r)
                    && let Some(k) = at(r)
                {
                    lost.entry(k).or_insert([a.id, r.id]);
                }
            }
            _ => {}
        }
    }
    if lost.is_empty() {
        return;
    }
    let ids = lost.values().flatten().copied().collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.abortedinuse", &[], &ids, &keys);
}

/// Objects of a colder class moved by a copy that names none, and so stored
/// in STANDARD (`obs.classlost`): a copy takes the metadata along, not the
/// class. Of a copy whose source stays, nothing: a copy to work with.
pub(super) fn class_lost(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    const CLASS: &str = "x-amz-storage-class";
    let records = ctx.records;
    let plain = |r: &Record| r.kind == "CopyObject" && done(r) && header(r, CLASS).is_none();
    if !records.iter().any(plain) {
        return;
    }
    let gone: HashSet<At> = crate::publish::deleted(records, ctx.batches())
        .into_iter()
        .map(|(_, b, k)| (b, k))
        .collect();
    let mut class: HashMap<At, (&str, u64)> = HashMap::new();
    let mut lost: BTreeMap<At, ([u64; 2], &str)> = BTreeMap::new();
    let asked = |r: &Record| {
        done(r)
            && (writes_object(r)
                || matches!(
                    r.kind.as_str(),
                    "CreateMultipartUpload" | "HeadObject" | "GetObject"
                ))
    };
    for r in sent(records, &asked) {
        let Some(k) = at(r) else { continue };
        match r.kind.as_str() {
            "CompleteMultipartUpload" => {}
            "HeadObject" | "GetObject" => {
                if let Some(c) = crate::episode::response_header(r, CLASS) {
                    class.insert(k, (c, r.id));
                }
            }
            "CopyObject" if header(r, CLASS).is_none() => {
                let from = crate::stored::copy_source(r);
                let had = from.as_ref().and_then(|(b, s)| class.get(&(&**b, &**s)));
                if let (Some((b, s)), Some((c, by))) = (&from, had.copied())
                    && !c.eq_ignore_ascii_case("STANDARD")
                    && (gone.contains(&(&**b, &**s)) || (&**b, &**s) == k)
                {
                    lost.insert(k, ([by, r.id], c));
                }
                class.remove(&k);
            }
            _ => match header(r, CLASS) {
                Some(c) => {
                    class.insert(k, (c, r.id));
                }
                None => {
                    class.remove(&k);
                }
            },
        }
    }
    if lost.len() < ctx.at(2, 1) {
        return;
    }
    let what = lost
        .values()
        .next()
        .map(|(_, c)| c.to_string())
        .unwrap_or_default();
    let ids = lost.values().flat_map(|(ids, _)| *ids).collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.classlost", &[("what", what)], &ids, &keys);
}
