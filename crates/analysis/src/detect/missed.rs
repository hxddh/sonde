use std::collections::BTreeMap;

use super::lost::{found, function, sent};
use super::said::{At, at, done};
use super::*;
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;
use sonde_proxy::callers;

// what a run asked for and did not get, or got and did not see (50.0):
// metadata a copy was sent and let go; an object asked for again once its
// write was answered; copies that a mirror of another source took away; a
// count that ended at the first number missing; names asked for in a folder
// they are not in

/// Copies sent metadata of their own without `x-amz-metadata-directive:
/// REPLACE` (`obs.metaignored`): S3 keeps the source's and answers 200.
pub(super) fn meta_ignored(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    use crate::moved::{said, said_of};
    let sent_own = |r: &Record| {
        r.kind == "CopyObject" && done(r) && {
            let says = said_of(r);
            says & said::OWN != 0 && says & said::REPLACE == 0
        }
    };
    let mut lost: BTreeMap<At, u64> = BTreeMap::new();
    for r in ctx.records.iter().filter(|r| sent_own(r)) {
        lost.extend(at(r).map(|k| (k, r.id)));
    }
    if lost.is_empty() {
        return;
    }
    let ids = lost.values().copied().collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.metaignored", &[], &ids, &keys);
}

/// The fewest HEADs after a write that are a habit.
const WAITS: usize = 10;

/// A HEAD of each object just stored, by who stored it (`obs.storedasked`):
/// a waiter, or an `exists`, from when S3 was read a while after it was
/// written.
pub(super) fn stored_asked(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let least = ctx.at(WAITS, 1);
    let heads = |r: &Record| r.kind == "HeadObject" && done(r);
    if ctx.records.iter().filter(|r| heads(r)).count() < least {
        return;
    }
    // (another line of the function that wrote: a library's own look, both
    // of one line, is not the program's to leave out)
    let one = |head: &Record, write: &Record| {
        let (a, b) = (callers::path(head), callers::path(write));
        let name = |f: &String| f.rsplit_once(' ').map(|f| f.1.to_string());
        // (the write itself, or through a helper of its own)
        a.first() != b.first()
            && a.first()
                .and_then(name)
                .is_some_and(|f| b.iter().take(2).filter_map(name).any(|w| w == f))
    };
    // (each just after its own write: many written, then many asked for, is
    // a round of its own)
    let mut starts: Vec<i64> = (ctx.records.iter())
        .filter(|r| writes_object(r))
        .map(start_us)
        .collect();
    starts.sort_unstable();
    let between =
        |a: i64, b: i64| starts.partition_point(|t| *t < b) - starts.partition_point(|t| *t < a);
    let mut last: HashMap<At, &Record> = HashMap::new();
    let mut asked: BTreeMap<At, [u64; 2]> = BTreeMap::new();
    let mut all = 0;
    for r in sent(ctx.records, &|r| r.key.is_some()) {
        let Some(k) = at(r) else { continue };
        if heads(r)
            && let Some(w) = last.get(&k)
            && end_us(w) <= start_us(r)
            && start_us(r) - end_us(w) < 2_000_000
            && callers::pid(w) == callers::pid(r)
            && one(r, w)
            && !claims.table.contains(&r.id)
            // (one read right after: `obs.headget`'s)
            && !ctx.headget().paired.contains(&r.id)
        {
            all += 1;
            if between(end_us(w), start_us(r)) < WAITS / 2 {
                asked.insert(k, [w.id, r.id]);
            }
        } else if r.kind == "GetObject" {
            // (asked for its size, to read it)
            asked.remove(&k);
        }
        match writes_object(r) && done(r) {
            true => last.insert(k, r),
            false => last.remove(&k),
        };
    }
    let ids: BTreeSet<u64> = asked.values().flatten().copied().collect();
    let saved: Vec<u64> = asked.values().map(|[_, head]| *head).collect();
    // (the last few of a round are near their writes too)
    if saved.len() < least || saved.len() * 5 < all * 4 || !(ctx.any || ctx.worth(&saved)) {
        return;
    }
    let keys: Vec<At> = asked.into_keys().collect();
    let n = keys.len();
    out.push(
        info(
            p(
                "obs.storedasked",
                &[
                    ("n", n.to_string()),
                    ("s", plural(n)),
                    ("key", super::said::place(keys[0])),
                    ("prefix", super::said::shared(keys.iter().copied())),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), saved.len(), ctx.total)
        .saving_of(saved),
    );
}

/// Copies the run made and then deleted itself, unread, their sources still
/// there (`obs.mirrored`): a folder made like one source, then like another,
/// each round removing what the other brought.
pub(super) fn mirrored(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    if !records.iter().any(|r| r.kind == "CopyObject" && done(r)) {
        return;
    }
    let gone = crate::publish::deleted(records, ctx.batches());
    let all: HashSet<At> = gone.iter().map(|(_, b, k)| (*b, *k)).collect();
    if all.is_empty() {
        return;
    }
    let mut stands: HashMap<At, &Record> = HashMap::new();
    for r in sent(records, &|r| at(r).is_some_and(|k| all.contains(&k))) {
        let Some(k) = at(r) else { continue };
        let kept = r.kind == "CopyObject"
            && done(r)
            && crate::stored::copy_source(r)
                .is_some_and(|(b, s)| !all.contains(&(&*b, &*s)) && (&*b, &*s) != k);
        match kept {
            true => stands.insert(k, r),
            false if writes_object(r) || (r.kind == "GetObject" && done(r)) => stands.remove(&k),
            false => continue,
        };
    }
    // (looked for by a listing between the two: not a copy taken back)
    let looks = sent(records, &|r| reqlog::is_listing(&r.kind) && done(r));
    let mut lost: BTreeMap<At, [u64; 2]> = BTreeMap::new();
    for (i, b, k) in &gone {
        let d = &records[*i];
        let Some(w) = stands.get(&(*b, *k)) else {
            continue;
        };
        let seen = looks.iter().any(|l| {
            l.bucket.as_deref() == Some(*b)
                && query(l, "prefix").is_some_and(|p| k.starts_with(p))
                && start_us(l) >= end_us(w)
                && end_us(l) <= start_us(d)
                && callers::pid(l) == callers::pid(d)
        });
        if seen && callers::pid(w) == callers::pid(d) {
            lost.insert((*b, *k), [w.id, d.id]);
        }
    }
    if lost.len() < ctx.at(2, 1) {
        return;
    }
    let ids = lost.values().flatten().copied().collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.mirrored", &[], &ids, &keys);
}

/// `till/00017.json`: `till/`, 17, `.json`: the last number of its name.
fn counted(key: &str) -> Option<(&str, u64, &str)> {
    let dir = folder_of(key).len();
    let end = key.rfind(|c: char| c.is_ascii_digit())? + 1;
    let start = key[..end]
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + key[i..].chars().next().map_or(1, char::len_utf8));
    (start >= dir).then_some(())?;
    Some((&key[..start], key[start..end].parse().ok()?, &key[end..]))
}

type Of<'a> = (&'a str, &'a str, &'a str);

/// What a request's key counts in, and its number.
fn numbered(r: &Record) -> Option<(Of<'_>, u64)> {
    let (b, k) = at(r)?;
    let (head, n, tail) = counted(k)?;
    Some(((b, head, tail), n))
}

/// Reads that counted up and ended at the first number missing, with higher
/// ones there and never read (`obs.stoppedatgap`).
pub(super) fn stopped_at_gap(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let missing = |r: &Record| {
        r.kind == "GetObject" && r.status == Some(404) && !sondes_fault(r) && at(r).is_some()
    };
    if !records.iter().any(missing) {
        return;
    }
    let of = numbered;
    let mut ends: BTreeMap<Of, (u64, &Record)> = BTreeMap::new();
    let mut top: HashMap<Of, u64> = HashMap::new();
    let mut read: HashSet<(Of, u64)> = HashSet::new();
    for r in sent(records, &|r| r.kind == "GetObject") {
        let Some((of, n)) = of(r) else { continue };
        if missing(r) && top.get(&of).is_some_and(|t| t + 1 == n) {
            ends.entry(of).or_insert((n, r));
        } else if done(r) {
            read.insert((of, n));
        }
        let t = top.entry(of).or_insert(n);
        *t = (*t).max(n);
    }
    ends.retain(|of, (n, _)| top.get(of) == Some(n));
    if ends.is_empty() {
        return;
    }
    let gone: HashSet<At> = crate::publish::deleted(records, ctx.batches())
        .into_iter()
        .map(|(_, b, k)| (b, k))
        .collect();
    let mut lost: BTreeMap<At, [u64; 2]> = BTreeMap::new();
    for w in records.iter().filter(|r| writes_object(r) && done(r)) {
        let (Some(k), Some((o, n))) = (at(w), of(w)) else {
            continue;
        };
        if let Some((end, r)) = ends.get(&o)
            && n > *end
            && end_us(w) <= start_us(r)
            && !read.contains(&(o, n))
            && !gone.contains(&k)
        {
            lost.insert(k, [w.id, r.id]);
        }
    }
    if lost.len() < ctx.at(2, 1) {
        return;
    }
    let ids = lost.values().flatten().copied().collect();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.stoppedatgap", &[], &ids, &keys);
}

/// Names answered 404 that stand in another folder, in one alone, and are
/// never read there (`obs.elsewhere`): the folder is worked out another way
/// by who reads than by who wrote.
pub(super) fn elsewhere(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let missing = |r: &Record| {
        matches!(r.kind.as_str(), "GetObject" | "HeadObject")
            && r.status == Some(404)
            && !sondes_fault(r)
    };
    let least = ctx.at(5, 2);
    if records.iter().filter(|r| missing(r)).count() < least {
        return;
    }
    let name = |k: &'_ str| -> usize { folder_of(k).len() };
    let mut asked: BTreeMap<At, &Record> = BTreeMap::new();
    let mut wrote: HashMap<&str, Vec<(At, &Record)>> = HashMap::new();
    let mut touched: HashSet<At> = HashSet::new();
    for r in records {
        let Some(k) = at(r) else { continue };
        if missing(r) {
            asked.entry(k).or_insert(r);
        } else if writes_object(r) && done(r) {
            let all = wrote.entry(&k.1[name(k.1)..]).or_default();
            if !all.iter().any(|(x, _)| *x == k) {
                all.push((k, r));
            }
        } else if matches!(r.kind.as_str(), "GetObject" | "HeadObject") && done(r) {
            touched.insert(k);
        }
    }
    let mut lost: BTreeMap<At, [u64; 2]> = BTreeMap::new();
    let mut ways: HashSet<Option<String>> = HashSet::new();
    for (k, r) in &asked {
        if let Some([(there, w)]) = wrote.get(&k.1[name(k.1)..]).map(Vec::as_slice)
            && there != k
            && there.0 == k.0
            && !touched.contains(there)
            && end_us(w) <= start_us(r)
        {
            lost.insert(*k, [w.id, r.id]);
            ways.insert(function(r));
        }
    }
    // (most of what that function asks for: a look in one place before
    // another finds it in the end)
    let all = (asked.values()).filter(|r| ways.contains(&function(r)));
    if lost.len() < least || lost.len() * 2 < all.count() {
        return;
    }
    let ids = lost.values().flatten().copied().collect();
    let there = lost
        .values()
        .next()
        .and_then(|[w, _]| at(ctx.by_id.get(w)?))
        .map(super::said::place)
        .unwrap_or_default();
    let keys: Vec<At> = lost.into_keys().collect();
    found(ctx, out, "obs.elsewhere", &[("there", there)], &ids, &keys);
}
