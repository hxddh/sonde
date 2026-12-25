use std::borrow::Cow;
use std::collections::BTreeMap;

use super::*;
use crate::moved::{said, said_of};
use crate::profile::{end_us, is_read, start_us};
use crate::publish::writes_object;

// what a program leaves behind or never comes back to (47.0): keys that
// come late, sorted before where it goes on from; the parts of a longer
// write before; what a copy onto itself does not say again; small objects
// in a class billed for large ones; an object rewritten a piece at a time

fn place(b: &str, k: &str) -> String {
    format!("{b}/{k}")
}

fn shared(places: impl Iterator<Item = String>) -> String {
    places
        .fold(None, |u, at| Some(common_folder(u, &at)))
        .filter(|u| !u.is_empty())
        .unwrap_or("/".into())
}

type At<'a> = (&'a str, &'a str);

fn at(r: &Record) -> Option<At<'_>> {
    Some((r.bucket.as_deref()?, r.key.as_deref()?))
}

/// Objects written after a folder was listed, whose names sort before the
/// key its next listings go on from (`StartAfter`), and that nothing read
/// (`obs.latekeys`).
pub(super) fn late_keys(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    struct Look<'a> {
        to: i64,
        after: &'a str,
        id: u64,
    }
    let mut looks: HashMap<At, Vec<Look>> = HashMap::new();
    let mut goes_on = false;
    for r in records {
        if r.kind != "ListObjectsV2" || r.is_error() || query(r, "delimiter").is_some() {
            continue;
        }
        // (a page of a listing goes on from the page before, not from a key)
        if query(r, "continuation-token").is_some() {
            continue;
        }
        let after = query(r, "start-after").unwrap_or("");
        goes_on |= !after.is_empty();
        let b = r.bucket.as_deref().unwrap_or("");
        looks
            .entry((b, query(r, "prefix").unwrap_or("")))
            .or_default()
            .push(Look {
                to: end_us(r),
                after,
                id: r.id,
            });
    }
    if !goes_on {
        return;
    }
    looks.retain(|(_, p), all| all.len() > 1 && all.iter().any(|l| l.after.len() > p.len()));
    if looks.is_empty() {
        return;
    }
    // when each key was last asked for by its name
    let mut asked: HashMap<At, i64> = HashMap::new();
    for r in records.iter().filter(|r| is_read(r)) {
        if let Some(at) = at(r) {
            let last = asked.entry(at).or_insert(i64::MIN);
            *last = (*last).max(start_us(r));
        }
    }
    let mut late: BTreeMap<At, u64> = BTreeMap::new();
    let mut ids: BTreeSet<u64> = BTreeSet::new();
    for r in records.iter().filter(|r| writes_object(r)) {
        let Some((b, k)) = at(r) else { continue };
        for ((lb, prefix), all) in &looks {
            if *lb != b || !k.starts_with(prefix) || asked.get(&(b, k)) > Some(&start_us(r)) {
                continue;
            }
            let before = all.iter().any(|l| l.to <= start_us(r));
            // every listing that could have told of it went on from past it
            let mut since = all.iter().filter(|l| l.to > start_us(r)).peekable();
            let Some(next) = since.peek().map(|l| l.id) else {
                continue;
            };
            if before && since.all(|l| l.after >= k) {
                late.insert((b, k), r.id);
                ids.extend([r.id, next]);
            }
        }
    }
    let (Some(((b, k), _)), true) = (late.first_key_value(), late.len() >= ctx.at(2, 1)) else {
        return;
    };
    out.push(
        warn(
            p(
                "obs.latekeys",
                &[
                    ("n", late.len().to_string()),
                    ("s", plural(late.len())),
                    ("key", place(b, k)),
                    ("prefix", shared(late.keys().map(|(b, k)| place(b, k)))),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(late.keys().map(|(b, _)| *b)),
    );
}

/// A folder's numbered parts written again, fewer of them, and those left
/// of the write before read with the new ones (`obs.leftover`).
pub(super) fn leftover(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    // each folder's parts of one shape of name: every write of each
    let mut parts: HashMap<(&str, &str, String), HashMap<&str, Vec<&Record>>> = HashMap::new();
    let mut again: HashSet<At> = HashSet::new();
    let mut once: HashSet<At> = HashSet::new();
    for r in records.iter().filter(|r| writes_object(r)) {
        if let Some(at) = at(r).filter(|_| !claims.table.contains(&r.id))
            && !once.insert(at)
        {
            again.insert((at.0, folder_of(at.1)));
        }
    }
    if again.is_empty() {
        return;
    }
    for r in records.iter().filter(|r| writes_object(r)) {
        let Some((b, k)) = at(r) else { continue };
        if again.contains(&(b, folder_of(k))) && number(k).is_some() {
            let shape = crate::profile::stable(k);
            let of = parts.entry((b, folder_of(k), shape)).or_default();
            of.entry(k).or_default().push(r);
        }
    }
    let gone: HashMap<At, i64> = crate::publish::deleted(records, ctx.batches())
        .into_iter()
        .map(|(i, b, k)| ((b, k), start_us(&records[i])))
        .collect();
    let mut reads: HashMap<At, Vec<&Record>> = HashMap::new();
    for r in records
        .iter()
        .filter(|r| r.kind == "GetObject" && !r.is_error())
    {
        if let Some(at) = at(r) {
            reads.entry(at).or_default().push(r);
        }
    }
    let mut left: BTreeSet<At> = BTreeSet::new();
    let mut ids: BTreeSet<u64> = BTreeSet::new();
    let mut fresh = 0usize;
    for ((b, _, _), of) in &parts {
        // the last write of the set: from the first part's last writing to
        // the last's
        let (new, old): (Vec<_>, Vec<_>) = of.iter().partition(|(_, w)| w.len() > 1);
        let last = |w: &[&Record]| w.iter().map(|r| start_us(r)).max().unwrap_or(0);
        let (Some(from), Some(top)) = (
            new.iter().map(|(_, w)| last(w)).min(),
            new.iter().filter_map(|(k, _)| number(k)).max(),
        ) else {
            continue;
        };
        let to = new.iter().map(|(_, w)| last(w)).max().unwrap_or(0);
        // (two parts or more written over, from the first on; what is left
        // follows them and is older than any)
        if new.len() < 2 || old.iter().any(|(k, _)| number(k) < Some(top)) {
            continue;
        }
        // read with the new ones, by one reading
        let after = |k: &str| {
            let all = reads.get(&(*b, k)).into_iter().flatten();
            all.copied().find(|r| start_us(r) > to)
        };
        let new_reads: Vec<&Record> = new.iter().filter_map(|(k, _)| after(k)).collect();
        if new_reads.len() * 2 < new.len() {
            continue;
        }
        for (k, w) in &old {
            if last(w) < from
                && !gone.contains_key(&(*b, **k))
                && let Some(r) = after(k)
            {
                left.insert((b, k));
                ids.extend([w[0].id, r.id]);
            }
        }
        if !left.is_empty() {
            fresh = fresh.max(new.len());
            ids.extend(new_reads.iter().map(|r| r.id));
        }
    }
    let Some((b, k)) = left.first() else { return };
    out.push(
        warn(
            p(
                "obs.leftover",
                &[
                    ("n", left.len().to_string()),
                    ("s", plural(left.len())),
                    ("key", place(b, k)),
                    ("m", fresh.to_string()),
                    ("prefix", shared(left.iter().map(|(b, k)| place(b, k)))),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(left.iter().map(|(b, _)| *b)),
    );
}

/// The number a part's name ends in (`part-00015.parquet`: 15).
fn number(key: &str) -> Option<u64> {
    let name = &key[key.rfind('/').map_or(0, |i| i + 1)..];
    let stem = name.split('.').next()?;
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    stem[stem.len() - digits..].parse().ok()
}

/// What the store keeps with an object and a copy that replaces it has to
/// say again.
const WITH: [(u16, &str); 6] = [
    (said::TYPE, "Content-Type"),
    (said::ENCODING, "Content-Encoding"),
    (said::DISPOSITION, "Content-Disposition"),
    (said::LANGUAGE, "Content-Language"),
    (said::CACHE, "Cache-Control"),
    (said::META, "x-amz-meta-*"),
];

/// Copies that replace an object's metadata and do not say again what it
/// had (`obs.metalost`).
pub(super) fn meta_lost(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let replaces =
        |r: &Record| r.kind == "CopyObject" && !r.is_error() && said_of(r) & said::REPLACE != 0;
    if !ctx.records.iter().any(replaces) {
        return;
    }
    let mut sent: Vec<&Record> = (ctx.records.iter())
        .filter(|r| !r.is_error())
        .filter(|r| r.kind == "HeadObject" || writes_object(r) || r.kind == "CreateMultipartUpload")
        .collect();
    sent.sort_by_key(|r| (start_us(r), r.id));
    // what each object is kept with, and the request that said so
    let mut has: HashMap<(&str, Cow<str>), (u16, u64)> = HashMap::new();
    let mut found: Vec<(&Record, u64)> = Vec::new();
    let mut lost = 0u16;
    for r in sent {
        let Some((b, k)) = at(r) else { continue };
        let says = said_of(r);
        let here = (b, Cow::Borrowed(k));
        match r.kind.as_str() {
            "CopyObject" => {
                let had = crate::profile::copied_from(r).and_then(|f| has.get(&f).copied());
                if says & said::REPLACE == 0 {
                    has.insert(here, had.unwrap_or_default());
                    continue;
                }
                let (had, by) = had.unwrap_or_default();
                let all = WITH.iter().fold(0, |all, w| all | w.0);
                let not = had & all & !says;
                // (a copy that says nothing at all means to clear it)
                if not != 0 && says & all != 0 {
                    lost |= not;
                    found.push((r, by));
                }
                has.insert(here, (says, r.id));
            }
            // (an upload in parts said it as it began)
            "CompleteMultipartUpload" => {}
            "HeadObject" => {
                let known = has.entry(here).or_insert((0, r.id));
                known.0 |= says;
            }
            _ => {
                has.insert(here, (says, r.id));
            }
        }
    }
    let Some((first, _)) = found.first() else {
        return;
    };
    let what: Vec<&str> = (WITH.iter().filter(|w| lost & w.0 != 0).map(|w| w.1)).collect();
    let ids: BTreeSet<u64> = found.iter().flat_map(|(r, by)| [r.id, *by]).collect();
    let (b, k) = at(first).unwrap_or_default();
    out.push(
        warn(
            p(
                "obs.metalost",
                &[
                    ("n", found.len().to_string()),
                    ("s", plural(found.len())),
                    ("key", place(b, k)),
                    ("what", what.join(", ")),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(found.iter().filter_map(|(r, _)| r.bucket.as_deref())),
    );
}

/// The least a class for cold data bills an object as, and for how long.
fn least_billed(class: &str) -> Option<(u64, u32)> {
    match class {
        "STANDARD_IA" | "ONEZONE_IA" => Some((128 << 10, 30)),
        "GLACIER_IR" => Some((128 << 10, 90)),
        _ => None,
    }
}

/// How many small objects in a cold class make a finding.
const COLD: usize = 10;

/// Small or short-lived objects in a class that bills each as 128 KiB for a
/// month at least (`obs.coldsmall`).
pub(super) fn cold_small(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let cold: Vec<(&Record, u64, u32)> = (ctx.records.iter())
        .filter(|r| r.kind == "PutObject" && !r.is_error())
        .filter_map(|r| {
            let (least, days) = least_billed(header(r, "x-amz-storage-class")?)?;
            Some((r, least, days))
        })
        .collect();
    if cold.len() < ctx.at(COLD, 1) {
        return;
    }
    let gone: HashSet<At> = crate::publish::deleted(ctx.records, ctx.batches())
        .into_iter()
        .map(|(_, b, k)| (b, k))
        .collect();
    let mut deleted = 0usize;
    let (mut held, mut billed) = (0u64, 0u64);
    let found: Vec<&(&Record, u64, u32)> = (cold.iter())
        .filter(|(r, least, _)| {
            let bytes = r.request_bytes.get().unwrap_or(0);
            let short = at(r).is_some_and(|at| gone.contains(&at));
            let dear = bytes < *least / 2 || short;
            if dear {
                deleted += usize::from(short);
                held += bytes;
                billed += bytes.max(*least);
            }
            dear
        })
        .collect();
    let Some((first, _, days)) = found.first().filter(|_| found.len() >= ctx.at(COLD, 1)) else {
        return;
    };
    let class = header(first, "x-amz-storage-class").unwrap_or("");
    let key = if deleted * 2 > found.len() {
        "obs.coldsmall.gone"
    } else {
        "obs.coldsmall"
    };
    let mut ids: Vec<u64> = found.iter().map(|(r, ..)| r.id).collect();
    ids.sort_unstable();
    out.push(
        warn(
            p(
                key,
                &[
                    ("n", found.len().to_string()),
                    ("s", plural(found.len())),
                    ("class", class.to_string()),
                    ("size", human(held)),
                    ("billed", human(billed)),
                    ("days", days.to_string()),
                    ("m", deleted.to_string()),
                    (
                        "prefix",
                        shared(
                            (found.iter().filter_map(|(r, ..)| at(r))).map(|(b, k)| place(b, k)),
                        ),
                    ),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(found.iter().filter_map(|(r, ..)| r.bucket.as_deref())),
    );
}

/// How many times an object is read whole and written back before it is
/// one rewritten a piece at a time, and the least it holds.
const ROUNDS: usize = 8;
const HELD: u64 = 16 << 10;

/// An object read whole and written back whole again and again, a piece of
/// it changed each time (`obs.piecemeal`): a chunk of an array filled a step
/// at a time. One log that grows is `obs.growing`'s.
pub(super) fn piecemeal(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let mut of: HashMap<At, Vec<&Record>> = HashMap::new();
    let whole = |r: &&Record| {
        (r.kind == "GetObject" && header(r, "range").is_none()) || r.kind == "PutObject"
    };
    for r in (ctx.records.iter()).filter(|r| !r.is_error()).filter(whole) {
        if claims.table.contains(&r.id) {
            continue;
        }
        let bytes = if is_read(r) {
            &r.response_bytes
        } else {
            &r.request_bytes
        };
        if bytes.get().unwrap_or(0) >= HELD
            && let Some(at) = at(r)
        {
            of.entry(at).or_default().push(r);
        }
    }
    let least = ctx.at(ROUNDS, 2);
    let (mut saved, mut kept) = (Vec::new(), Vec::new());
    let mut found: Vec<(At, bool, Vec<(&Record, &Record)>)> = Vec::new();
    for (at, mut all) in of {
        if all.len() < least * 2 {
            continue;
        }
        all.sort_by_key(|r| (start_us(r), r.id));
        // read, then written once it was read, and so on
        let cycles: Vec<(&Record, &Record)> = (all.windows(2))
            .filter(|w| is_read(w[0]) && !is_read(w[1]) && start_us(w[1]) >= end_us(w[0]))
            .map(|w| (w[0], w[1]))
            .collect();
        if cycles.len() < least {
            continue;
        }
        let size = |r: &Record| r.request_bytes.get().unwrap_or(0);
        let (first, last) = (size(cycles[0].1), size(cycles[cycles.len() - 1].1));
        // one after another, by one place in the program: two jobs' is a
        // race, and what each writes is not the other's to hold back
        let place = |r: &Record| sonde_proxy::callers::edit_place(r);
        if (cycles.windows(2)).any(|w| place(w[0].1) != place(w[1].1)) {
            continue;
        }
        found.push((at, last > first * 2, cycles));
    }
    // one that grows is a log added to; several filled so are an array's
    // chunks, which compress to more as they fill
    if found.len() < 3 {
        found.retain(|(_, grew, _)| !grew);
    }
    let size = |r: &Record| r.request_bytes.get().unwrap_or(0);
    let mut objects: BTreeSet<At> = BTreeSet::new();
    let (mut rounds, mut bytes) = (0usize, 0u64);
    for (at, _, cycles) in &found {
        objects.insert(*at);
        rounds += cycles.len();
        for (i, (g, w)) in cycles.iter().enumerate() {
            bytes += g.response_bytes.get().unwrap_or(0) + size(w);
            if i == 0 {
                kept.extend([g.id, w.id]);
            } else {
                saved.extend([g.id, w.id]);
            }
        }
    }
    if saved.is_empty() || (!ctx.any && !ctx.worth(&saved)) {
        return;
    }
    let writes = |(_, _, c): &(At, bool, Vec<(&Record, &Record)>)| {
        c.iter().map(|(_, w)| w.id).collect::<Vec<_>>()
    };
    claims.pieces.extend(found.iter().flat_map(writes));
    saved.sort_unstable();
    kept.sort_unstable();
    let mut ids: Vec<u64> = saved.iter().chain(&kept).copied().collect();
    ids.sort_unstable();
    out.push(
        info(
            p(
                "obs.piecemeal",
                &[
                    ("n", rounds.to_string()),
                    ("m", objects.len().to_string()),
                    ("os", plural(objects.len())),
                    ("size", human(bytes)),
                    ("prefix", shared(objects.iter().map(|(b, k)| place(b, k)))),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), saved.len(), ctx.total)
        .saving_of(saved)
        .keeping(kept)
        .across(objects.iter().map(|(b, _)| *b)),
    );
}
