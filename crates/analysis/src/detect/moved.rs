use super::*;
use crate::moved::{Was, left_of};

// bytes moved for nothing: an object read to be written as it was under
// another name, a write of what the key held, an answer left unread

/// The fewest reads or writes one of these is about.
const MANY: usize = 10;
/// … of copies: each is a whole object there and back.
const COPIES: usize = 3;
/// … of answers left: what the sockets hold whole is not known to be left,
/// so those seen are the fewer of them.
const LEFT: usize = 5;

fn under<'a>(places: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    places
        .fold(None, |u, (b, k)| {
            Some(common_folder(u, &format!("{b}/{k}")))
        })
        .filter(|u| !u.is_empty())
        .unwrap_or("/".into())
}

fn place(r: &Record) -> (&str, &str) {
    ranges::place_of(r)
}

/// Objects read whole and written as they were to other keys
/// (`obs.copied`), and writes of what their key held already
/// (`obs.rewritten`).
pub(super) fn written(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut copies: Vec<(&Record, &Record)> = Vec::new();
    let mut same: Vec<(&Record, u64)> = Vec::new();
    for (i, was) in ctx.moved() {
        let r = &records[*i];
        if claims.table.contains(&r.id) {
            continue;
        }
        match was {
            Was::Copy(id) => copies.extend(ctx.by_id.get(id).map(|read| (r, read))),
            Was::Same(id) => same.push((r, *id)),
        }
    }
    // (of a program that makes something of most of what it reads there, the
    // few that came out as they were are not copies)
    if !ctx.any && copies.len() >= COPIES {
        let from: HashSet<(&str, &str)> = copies
            .iter()
            .map(|(_, r)| (place(r).0, folder_of(place(r).1)))
            .collect();
        let all = (records.iter())
            .filter(|r| r.kind == "GetObject" && !r.is_error() && header(r, "range").is_none())
            .filter(|r| from.contains(&(place(r).0, folder_of(place(r).1))))
            .count();
        if copies.len() * 2 < all {
            copies.clear();
        }
    }
    if copies.len() >= ctx.at(COPIES, 1) {
        // one object read for two copies of it is one read saved
        let reads: BTreeSet<u64> = copies.iter().map(|(_, read)| read.id).collect();
        let saved: Vec<u64> = reads.into_iter().collect();
        let bytes: u64 = copies
            .iter()
            .map(|(w, _)| w.request_bytes.get().unwrap_or(0))
            .sum();
        if ctx.any || ctx.worth(&saved) {
            let n = copies.len();
            let mut ids: Vec<u64> = copies.iter().map(|(w, _)| w.id).collect();
            let kept = ids.clone();
            ids.extend(&saved);
            ids.sort_unstable();
            out.push(
                info(
                    p(
                        "obs.copied",
                        &[
                            ("n", n.to_string()),
                            ("s", plural(n)),
                            ("from", under(copies.iter().map(|(_, r)| place(r)))),
                            ("prefix", under(copies.iter().map(|(w, _)| place(w)))),
                            ("size", human(bytes)),
                        ],
                    ),
                    ctx.of_records(&mut ids.iter().copied()),
                )
                .weigh(ids.len(), saved.len(), ctx.total)
                .saving_of(saved)
                .keeping(kept)
                .across(copies.iter().map(|(w, _)| place(w).0)),
            );
        }
    }
    // an upload in parts is all its requests, and its size its parts'
    let uploads: HashMap<&str, usize> = same
        .iter()
        .enumerate()
        .filter(|(_, (w, _))| w.kind == "CompleteMultipartUpload")
        .filter_map(|(i, (w, _))| Some((query(w, "uploadId")?, i)))
        .collect();
    let mut saved: Vec<u64> = same.iter().map(|(w, _)| w.id).collect();
    let mut bytes: u64 = (same.iter())
        .filter(|(w, _)| w.kind == "PutObject")
        .map(|(w, _)| w.request_bytes.get().unwrap_or(0))
        .sum();
    // (what is uploaded in parts is large: fewer of them are worth a word)
    let large = same.iter().filter(|(w, _)| w.kind != "PutObject").count();
    if !uploads.is_empty() {
        for r in records {
            if (r.kind == "UploadPart" || r.kind == "CreateMultipartUpload")
                && query(r, "uploadId").is_some_and(|u| uploads.contains_key(u))
            {
                saved.push(r.id);
                bytes += r.request_bytes.get().unwrap_or(0);
            }
        }
        saved.sort_unstable();
    }
    let enough = same.len() >= ctx.at(MANY, 1) || large >= COPIES;
    if enough && (ctx.any || ctx.worth(&saved) || large >= COPIES) {
        let n = same.len();
        let objects: BTreeSet<(&str, &str)> = same.iter().map(|(w, _)| place(w)).collect();
        // (what a key held is said by a write before, or by a read of it:
        // that one stays, unless it is such a write itself)
        let gone: HashSet<u64> = saved.iter().copied().collect();
        let mut kept: Vec<u64> = same.iter().map(|(_, id)| *id).collect();
        kept.retain(|id| !gone.contains(id));
        kept.sort_unstable();
        kept.dedup();
        out.push(
            info(
                p(
                    "obs.rewritten",
                    &[
                        ("n", n.to_string()),
                        ("m", objects.len().to_string()),
                        ("os", plural(objects.len())),
                        ("prefix", under(objects.iter().copied())),
                        ("size", human(bytes)),
                    ],
                ),
                ctx.of_records(&mut saved.iter().copied()),
            )
            .weigh(saved.len(), saved.len(), ctx.total)
            .saving_of(saved)
            .keeping(kept)
            .across(objects.iter().map(|(b, _)| *b)),
        );
    }
}

/// Reads the program left before their end (`obs.unread`): a GET for what
/// a HEAD says, or for an object's first bytes. Only what was not sent
/// yet when it left is known unread: of an object the sockets hold whole,
/// nothing is.
pub(super) fn unread(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    // (a tenth of the body at least: one byte short of the end is a
    // reader that knew where it was)
    let left: Vec<(&Record, u64)> = ranges::gets(ctx.records)
        .filter_map(|(_, r)| Some((r, left_of(r)?)))
        .filter(|(r, length)| (length - r.response_bytes.get().unwrap_or(0)) * 10 >= *length)
        .collect();
    let ids: Vec<u64> = left.iter().map(|(r, _)| r.id).collect();
    if left.len() < ctx.at(LEFT, 1) || !(ctx.any || ctx.worth(&ids)) {
        return;
    }
    let read: u64 = left
        .iter()
        .map(|(r, _)| r.response_bytes.get().unwrap_or(0))
        .sum();
    let n = left.len();
    // (what it saves is not said: which of the bytes sent the program
    // wanted, no record tells)
    let mut o = info(
        p(
            "obs.unread",
            &[
                ("n", n.to_string()),
                ("prefix", under(left.iter().map(|(r, _)| place(r)))),
                ("read", human(read)),
                ("size", human(left.iter().map(|(_, l)| l).sum())),
            ],
        ),
        ctx.of_records(&mut ids.iter().copied()),
    )
    .across(left.iter().map(|(r, _)| place(r).0));
    o.impact = n;
    out.push(o);
}

/// The fewest writes of one key that make it one that grows, how many times
/// its first size the last is, and the fewest bytes sent again.
const GROWS: usize = 8;
const TIMES: u64 = 4;
const AGAIN: u64 = 4 << 20;

/// An object written whole again each time something is added to it
/// (`obs.growing`): every byte it had goes up again.
pub(super) fn growing(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let puts = |r: &&Record| {
        r.kind == "PutObject" && ranges::ok(r) && r.key.is_some() && !claims.table.contains(&r.id)
    };
    let mut times: HashMap<(&str, &str), u32> = HashMap::new();
    for r in ctx.records.iter().filter(puts) {
        *times.entry(place(r)).or_default() += 1;
    }
    let most = ctx.at(GROWS, 3) as u32;
    times.retain(|_, n| *n >= most);
    if times.is_empty() {
        return;
    }
    let mut of_key: HashMap<(&str, &str), Vec<&Record>> = HashMap::new();
    for r in ctx.records.iter().filter(puts) {
        if times.contains_key(&place(r)) {
            of_key.entry(place(r)).or_default().push(r);
        }
    }
    let size = |r: &&Record| r.request_bytes.get().unwrap_or(0);
    let mut found: Vec<(Vec<&Record>, u64)> = Vec::new();
    for mut rs in of_key.into_values() {
        rs.sort_by_key(|r| order_of(r));
        let grew = rs.windows(2).filter(|w| size(&w[1]) > size(&w[0])).count();
        let (first, last) = (size(&rs[0]), rs.last().map_or(0, size));
        let again: u64 = rs.iter().map(size).sum::<u64>().saturating_sub(last);
        if grew * 10 >= (rs.len() - 1) * 9
            && last >= first.max(1) * TIMES
            && (ctx.any || again >= AGAIN)
        {
            found.push((rs, again));
        }
    }
    if found.is_empty() {
        return;
    }
    found.sort_by_key(|(rs, again)| (std::cmp::Reverse(*again), place(rs[0])));
    let again: u64 = found.iter().map(|(_, a)| a).sum();
    let mut ids: Vec<u64> = found
        .iter()
        .flat_map(|(rs, _)| rs.iter().map(|r| r.id))
        .collect();
    ids.sort_unstable();
    let (rs, _) = &found[0];
    let (b, k) = place(rs[0]);
    let mut o = info(
        p(
            "obs.growing",
            &[
                ("key", format!("{b}/{k}")),
                ("n", rs.len().to_string()),
                ("last", human(rs.last().map_or(0, size))),
                ("size", human(again)),
            ],
        ),
        ctx.of_records(&mut ids.iter().copied()),
    )
    .weigh(ids.len(), 0, ctx.total)
    .across(found.iter().map(|(rs, _)| place(rs[0]).0));
    o.saves_bytes = again;
    out.push(o);
}
