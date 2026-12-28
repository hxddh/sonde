use std::collections::BTreeMap;

use super::*;
use crate::moved::{said as kept, said_of};
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;

// what a request says wrong, and the store does as told (48.0): a range whose
// last byte is the next one's first; an ETag of a look later than the read; a
// name deleted that was sent anew since it was read; a page with no type; a
// year in every cache for what is written again; tags sent on their own

pub(super) type At<'a> = (&'a str, &'a str);

pub(super) fn at(r: &Record) -> Option<At<'_>> {
    Some((r.bucket.as_deref()?, r.key.as_deref()?))
}

pub(super) fn place((b, k): At) -> String {
    format!("{b}/{k}")
}

pub(super) fn shared<'a>(places: impl Iterator<Item = At<'a>>) -> String {
    places
        .fold(None, |u, at| Some(common_folder(u, &place(at))))
        .filter(|u| !u.is_empty())
        .unwrap_or("/".into())
}

pub(super) fn done(r: &Record) -> bool {
    !r.is_error() && r.status.is_some_and(|s| s < 300) && !sondes_fault(r)
}

/// Whether two reads or writes of an object are known to be of two contents
/// (a run read lean says which of its object's each was, not its ETag).
pub(super) fn differ(a: &Record, b: &Record) -> bool {
    let (a, b) = (crate::run::content_of(a), crate::run::content_of(b));
    a.is_some() && b.is_some() && a != b
}

/// How many joints of an object's ranges make a finding, at the least.
const JOINTS: usize = 3;

/// Ranges of an object, one after another, each from the very byte the one
/// before it ended with (`obs.overlap`): a range's end is its last byte, not
/// the one after, so put together they hold each such byte twice.
pub(super) fn overlap(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let mut of: BTreeMap<At, Vec<(u64, u64, u64)>> = BTreeMap::new();
    for r in ctx.records {
        if r.kind != "GetObject" || !done(r) {
            continue;
        }
        if let Some(at) = at(r)
            && let Some((a, b)) = header(r, "range").and_then(bytes_of)
            && b > a
        {
            of.entry(at).or_default().push((a, b, r.id));
        }
    }
    let mut found: Vec<At> = Vec::new();
    let (mut n, mut ids) = (0, BTreeSet::new());
    for (at, ranges) in &mut of {
        ranges.sort_unstable();
        ranges.dedup_by_key(|(a, b, _)| (*a, *b));
        let joints: Vec<_> = ranges.windows(2).filter(|w| w[1].0 == w[0].1).collect();
        // (all of them but one, or it is no way of cutting it)
        if joints.len() >= ctx.at(JOINTS, 1) && joints.len() + 2 >= ranges.len() {
            n += joints.len();
            ids.extend(joints.iter().flat_map(|w| [w[0].2, w[1].2]));
            found.push(*at);
        }
    }
    let Some(first) = found.first() else { return };
    out.push(
        warn(
            p(
                "obs.overlap",
                &[
                    ("n", n.to_string()),
                    ("s", plural(n)),
                    ("key", place(*first)),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(found.iter().map(|(b, _)| *b)),
    );
}

/// `bytes=0-99`: 0 and 99.
fn bytes_of(range: &str) -> Option<(u64, u64)> {
    let (a, b) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// Whether `look` was sent by the function that sent `write`, itself or
/// through a helper or two.
fn one_function(look: &Record, write: &Record) -> bool {
    let of = |r: &Record| -> Vec<String> {
        (sonde_proxy::callers::path(r).iter().take(3))
            .filter_map(|f| Some(f.rsplit_once(' ')?.1.to_string()))
            .collect()
    };
    let (look, write) = (of(look), of(write));
    look.iter().take(2).any(|f| write.contains(f))
}

/// Writes held to the ETag of a HEAD made after the read they come from, when
/// the object had changed between the two (`obs.laterlook`): the condition
/// holds, and what was written meanwhile is lost.
pub(super) fn later_look(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let held = |r: &Record| {
        writes_object(r) && done(r) && header(r, "if-match").is_some_and(|v| v.trim() != "*")
    };
    let keys: HashSet<At> = (ctx.records.iter())
        .filter(|r| held(r))
        .filter_map(at)
        .collect();
    if keys.is_empty() {
        return;
    }
    let mut of: BTreeMap<At, Vec<&Record>> = BTreeMap::new();
    for r in ctx.records.iter().filter(|r| done(r)) {
        if let Some(at) = at(r).filter(|at| keys.contains(at))
            && (matches!(r.kind.as_str(), "GetObject" | "HeadObject") || writes_object(r))
        {
            of.entry(at).or_default().push(r);
        }
    }
    let mut lost: BTreeMap<At, Vec<u64>> = BTreeMap::new();
    let mut n = 0;
    for (at, all) in &mut of {
        all.sort_by_key(|r| (start_us(r), r.id));
        for (i, w) in all.iter().enumerate().filter(|(_, r)| held(r)) {
            let before = || all[..i].iter().rev().filter(|r| end_us(r) <= start_us(w));
            // the look that gave it the ETag: the last, in the function that
            // writes (the store took the write: nothing came after it)
            let Some(look) = before().find(|r| r.kind == "HeadObject") else {
                continue;
            };
            if !one_function(look, w) {
                continue;
            }
            // nobody had read what stands under it, and an older one was read
            let reads = || before().filter(|r| r.kind == "GetObject");
            let Some(old) = reads().find(|r| end_us(r) <= start_us(look)) else {
                continue;
            };
            if !reads().all(|r| differ(r, look)) {
                continue;
            }
            let over = before().find(|r| writes_object(r) && !differ(r, look));
            n += 1;
            let ids = lost.entry(*at).or_default();
            ids.extend([old.id, look.id, w.id]);
            ids.extend(over.map(|r| r.id));
        }
    }
    let Some((first, _)) = lost.first_key_value() else {
        return;
    };
    let ids: BTreeSet<u64> = lost.values().flatten().copied().collect();
    out.push(
        warn(
            p(
                "obs.laterlook",
                &[
                    ("n", n.to_string()),
                    ("s", plural(n)),
                    ("it", if n == 1 { "it" } else { "they" }.into()),
                    ("key", place(*first)),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(lost.keys().map(|(b, _)| *b)),
    );
}

/// Inputs read and then deleted by name, though another had been sent under
/// the name since (`obs.deletednewer`): the newer one is gone, unread. Said
/// where most of their kind are deleted as they were read, so that a program
/// that writes its own scratch again and again is none.
pub(super) fn deleted_newer(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let named =
        |r: &Record| header(r, "if-match").is_some() || query(r, "versionId").is_some() || !done(r);
    let mut gone: Vec<(At, &Record)> = crate::publish::deleted(records, ctx.batches())
        .into_iter()
        .map(|(i, b, k)| ((b, k), &records[i]))
        .filter(|(_, r)| !named(r))
        .collect();
    if gone.is_empty() {
        return;
    }
    gone.sort_by_key(|(at, r)| (*at, start_us(r)));
    let keys: HashSet<At> = gone.iter().map(|(at, _)| *at).collect();
    let by_name: HashMap<(String, String), At> = (keys.iter())
        .map(|at| ((at.0.to_string(), at.1.to_string()), *at))
        .collect();
    let mut of: HashMap<At, Vec<&Record>> = HashMap::new();
    for r in records.iter().filter(|r| done(r)) {
        if let Some(at) = at(r).filter(|at| keys.contains(at))
            && (r.kind == "GetObject" || writes_object(r))
        {
            of.entry(at).or_default().push(r);
        }
        // (copied elsewhere is dealt with, as read is)
        if let Some(at) = crate::stored::copy_source(r).and_then(|from| by_name.get(&from)) {
            of.entry(*at).or_default().push(r);
        }
    }
    let mut kinds: BTreeMap<(&str, String), (usize, Vec<(At, [u64; 3])>)> = BTreeMap::new();
    for (at, d) in &gone {
        let Some(all) = of.get(at) else { continue };
        let was = |r: &&&Record| end_us(r) <= start_us(d);
        let writes = |r: &Record| writes_object(r) && self::at(r) == Some(*at);
        let last = |w: bool| {
            (all.iter().filter(was))
                .filter(|r| writes(r) == w)
                .max_by_key(|r| start_us(r))
        };
        let Some(read) = last(false) else { continue };
        let kind = kinds
            .entry((at.0, crate::profile::stable(folder_of(at.1))))
            .or_default();
        let Some(new) = last(true).filter(|w| start_us(w) >= end_us(read)) else {
            kind.0 += 1;
            continue;
        };
        // (or taken away by who had sent it, another thread than the reader's)
        let by = |r: &Record| {
            Some((
                sonde_proxy::callers::pid(r)?,
                sonde_proxy::callers::thread_of(r)?,
            ))
        };
        let its_own = by(new).is_some() && by(new) == by(d) && by(read) != by(d);
        if !differ(read, new) || its_own {
            kind.0 += 1;
            continue;
        }
        kind.1.push((*at, [read.id, new.id, d.id]));
    }
    kinds.retain(|_, (well, newer)| *well >= newer.len().max(ctx.at(2, 1)));
    let newer: Vec<_> = kinds.values().flat_map(|(_, n)| n).collect();
    let Some((first, _)) = newer.first() else {
        return;
    };
    let ids: BTreeSet<u64> = newer.iter().flat_map(|(_, ids)| *ids).collect();
    out.push(
        warn(
            p(
                "obs.deletednewer",
                &[
                    ("n", newer.len().to_string()),
                    ("s", plural(newer.len())),
                    ("key", place(*first)),
                    ("prefix", shared(newer.iter().map(|(at, _)| *at))),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(newer.iter().map(|((b, _), _)| *b)),
    );
}

/// What a browser asks for by its type: a page, and what a page is made of.
fn of_a_site(key: &str) -> Option<bool> {
    let ends = |all: &[&str]| all.iter().any(|e| key.ends_with(e));
    if ends(&[".html", ".htm"]) {
        return Some(true);
    }
    ends(&[".css", ".js", ".mjs", ".svg", ".wasm"]).then_some(false)
}

/// A web site's files stored with no type (`obs.untyped`): S3 serves each as
/// `binary/octet-stream`, which a browser downloads and does not show. Pages
/// alone may be data (a crawler's): with a stylesheet, a script or a picture
/// beside them they are a site.
pub(super) fn untyped(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let mut bare: BTreeMap<At, u64> = BTreeMap::new();
    let (mut pages, mut parts) = (0, 0);
    for r in ctx.records {
        // (an upload in parts says its type as it begins)
        if !matches!(r.kind.as_str(), "PutObject" | "CreateMultipartUpload") || !done(r) {
            continue;
        }
        let Some(at) = at(r) else { continue };
        let Some(page) = of_a_site(at.1) else {
            continue;
        };
        // (what an SDK says unasked, octet-stream, is no type)
        let none = said_of(r) & kept::TYPE == 0;
        if none && bare.insert(at, r.id).is_none() {
            pages += usize::from(page);
            parts += usize::from(!page);
        }
    }
    let Some((first, _)) = bare.first_key_value() else {
        return;
    };
    if bare.len() < ctx.at(3, 2) || pages == 0 || parts == 0 {
        return;
    }
    let ids: BTreeSet<u64> = bare.values().copied().collect();
    out.push(
        warn(
            p(
                "obs.untyped",
                &[
                    ("n", bare.len().to_string()),
                    ("key", place(*first)),
                    ("prefix", shared(bare.keys().copied())),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(bare.keys().map(|(b, _)| *b)),
    );
}

/// Objects written over with other contents and told each time to be kept
/// for a week or longer (`obs.cachedlong`): who has one shows it until then.
pub(super) fn cached_long(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let mut of: BTreeMap<At, Vec<&Record>> = BTreeMap::new();
    for r in ctx.records {
        if done(r)
            && writes_object(r)
            && said_of(r) & kept::LONG != 0
            && let Some(at) = at(r)
        {
            of.entry(at).or_default().push(r);
        }
    }
    // each written three times or more, no two after one another the same
    of.retain(|_, w| {
        w.sort_by_key(|r| (start_us(r), r.id));
        w.windows(2).filter(|w| differ(w[0], w[1])).count() >= ctx.at(2, 1)
    });
    let Some((first, all)) = of.iter().rev().max_by_key(|(_, w)| w.len()) else {
        return;
    };
    let ids: BTreeSet<u64> = of.values().flatten().map(|r| r.id).collect();
    out.push(
        warn(
            p(
                "obs.cachedlong",
                &[
                    ("n", of.len().to_string()),
                    ("s", plural(of.len())),
                    ("key", place(*first)),
                    ("times", all.len().to_string()),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(of.keys().map(|(b, _)| *b)),
    );
}

/// Objects written and then tagged by a request of its own each
/// (`obs.tagged`), nothing asked of them between: the tags go with the write.
pub(super) fn tagged(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let tags = |r: &Record| r.kind == "PutObjectTagging" && done(r);
    let keys: HashSet<At> = (ctx.records.iter())
        .filter(|r| tags(r))
        .filter_map(at)
        .collect();
    if keys.is_empty() {
        return;
    }
    let mut of: BTreeMap<At, Vec<&Record>> = BTreeMap::new();
    for r in ctx.records.iter().filter(|r| !sondes_fault(r)) {
        if let Some(at) = at(r).filter(|at| keys.contains(at)) {
            of.entry(at).or_default().push(r);
        }
    }
    let mut saved: Vec<u64> = Vec::new();
    let mut found: Vec<At> = Vec::new();
    for (at, all) in &mut of {
        all.sort_by_key(|r| (start_us(r), r.id));
        let own = all.windows(2).filter(|w| {
            // (a copy takes its source's tags, or says its own)
            matches!(w[0].kind.as_str(), "PutObject" | "CompleteMultipartUpload")
                && done(w[0])
                && header(w[0], "x-amz-tagging").is_none()
                && tags(w[1])
        });
        let before = saved.len();
        saved.extend(own.map(|w| w[1].id));
        if saved.len() > before {
            found.push(*at);
        }
    }
    saved.sort_unstable();
    if saved.len() < ctx.at(20, 2) || !(ctx.any || ctx.worth(&saved)) {
        return;
    }
    let n = saved.len();
    out.push(
        info(
            p(
                "obs.tagged",
                &[
                    ("n", n.to_string()),
                    ("prefix", shared(found.iter().copied())),
                ],
            ),
            ctx.of_records(&mut saved.iter().copied()),
        )
        .weigh(n, n, ctx.total)
        .saving_of(saved)
        .across(found.iter().map(|(b, _)| *b)),
    );
}
