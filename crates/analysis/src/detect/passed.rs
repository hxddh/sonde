use std::collections::BTreeMap;

use super::*;
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;

// what a program takes for granted of names, times and order (48.0): a name
// from the clock that two writes share; numbers put in the order of names;
// a key looked for and then written by two at once; a time to go on from
// that is later than what was read; an input moved away before what is made
// of it is there

type At<'a> = (&'a str, &'a str);

fn at(r: &Record) -> Option<At<'_>> {
    Some((r.bucket.as_deref()?, r.key.as_deref()?))
}

fn place((b, k): At) -> String {
    format!("{b}/{k}")
}

fn shared<'a>(places: impl Iterator<Item = At<'a>>) -> String {
    places
        .fold(None, |u, at| Some(common_folder(u, &place(at))))
        .filter(|u| !u.is_empty())
        .unwrap_or("/".into())
}

fn done(r: &Record) -> bool {
    !r.is_error() && r.status.is_some_and(|s| s < 300) && !sondes_fault(r)
}

/// Whether `key` holds the time `r` was sent at, to the second, by the
/// machine's clock in UTC (or up to two seconds before: it is named first).
fn by_the_clock(r: &Record, key: &str) -> bool {
    if key.bytes().filter(u8::is_ascii_digit).count() < 6 {
        return false;
    }
    (0..3).any(|back| {
        let t = r.time - chrono::TimeDelta::seconds(back);
        ["%H%M%S", "%H-%M-%S", "%H:%M:%S", "%s"]
            .iter()
            .any(|f| key.contains(&t.format(f).to_string()))
    })
}

/// Objects named by the second they were written in, written over within it
/// with other contents that nothing read (`obs.clockkeys`).
pub(super) fn clock_keys(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut named: Vec<u32> = Vec::new();
    for (i, r) in records.iter().enumerate() {
        if writes_object(r) && done(r) && r.key.as_deref().is_some_and(|k| by_the_clock(r, k)) {
            named.push(i as u32);
        }
    }
    let of = |i: &u32| at(&records[*i as usize]);
    named.sort_by_key(|i| (of(i), start_us(&records[*i as usize])));
    let etag = |i: u32| crate::run::content_of(&records[i as usize]);
    let mut over: Vec<(At, u32, u32)> = Vec::new();
    for w in named.windows(2) {
        if let (Some(a), Some(b)) = (of(&w[0]), of(&w[1]))
            && a == b
            && etag(w[0]).is_some()
            && etag(w[1]).is_some()
            && etag(w[0]) != etag(w[1])
        {
            over.push((a, w[0], w[1]));
        }
    }
    if over.len() < ctx.at(2, 1) {
        return;
    }
    // (one read, or taken away, before it was written over was not lost)
    let keys: HashSet<At> = over.iter().map(|(at, ..)| *at).collect();
    let mut seen: HashMap<At, Vec<i64>> = HashMap::new();
    for r in records
        .iter()
        .filter(|r| r.kind == "GetObject" || r.kind == "DeleteObject")
    {
        if let Some(at) = at(r).filter(|at| keys.contains(at)) {
            seen.entry(at).or_default().push(start_us(r));
        }
    }
    over.retain(|(at, a, b)| {
        let span = start_us(&records[*a as usize])..start_us(&records[*b as usize]);
        !(seen.get(at).into_iter().flatten()).any(|t| span.contains(t))
    });
    let keys: BTreeSet<At> = over.iter().map(|(at, ..)| *at).collect();
    let (Some(first), true) = (keys.first(), over.len() >= ctx.at(2, 1)) else {
        return;
    };
    let ids: BTreeSet<u64> = over
        .iter()
        .flat_map(|(_, a, b)| [records[*a as usize].id, records[*b as usize].id])
        .collect();
    out.push(
        warn(
            p(
                "obs.clockkeys",
                &[
                    ("n", over.len().to_string()),
                    ("s", plural(over.len())),
                    ("prefix", shared(keys.iter().copied())),
                    ("key", place(*first)),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(keys.iter().map(|(b, _)| *b)),
    );
}

/// A key as the last number in it splits it.
fn numbered(key: &str) -> Option<(&str, &str, &str)> {
    let end = key.rfind(|c: char| c.is_ascii_digit())? + 1;
    let digits = key[..end].bytes().rev().take_while(u8::is_ascii_digit);
    let from = end - digits.count();
    Some((&key[..from], &key[from..end], &key[end..]))
}

/// The numbered objects a key is one of: its bucket, and its name but for
/// its last number.
fn family<'a>(b: &'a str, key: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    numbered(key).map(|(head, _, tail)| (b, head, tail))
}

/// After a listing, the last by name of numbered objects read alone, though
/// another has a greater number (`v9` after `v10`): `obs.nameorder`.
pub(super) fn name_order(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    // (`v9`, not `v09`: with noughts before them names are in their numbers' order)
    let plain = |k: &str| numbered(k).is_some_and(|(_, n, _)| !n.starts_with('0'));
    if !(records.iter()).any(|r| r.kind == "GetObject" && r.key.as_deref().is_some_and(plain)) {
        return;
    }
    // what each listing was followed by: the one key read of what it lists
    struct Look<'a> {
        id: u64,
        at: i64,
        /// It names what lies in the folder itself, not below.
        folder: bool,
        read: Option<(&'a str, u64)>,
        more: bool,
    }
    // (one key was read after it, and that one numbered)
    let told = |l: &Look| !l.more && l.read.is_some_and(|(k, _)| plain(k));
    let mut looks: HashMap<At, Look> = HashMap::new();
    let mut lengths: BTreeSet<usize> = BTreeSet::new();
    let mut alone: Vec<(&str, Look)> = Vec::new();
    for r in records {
        let Some(b) = r.bucket.as_deref() else {
            continue;
        };
        if reqlog::is_listing(&r.kind) {
            if !done(r) || later_page(r) {
                continue;
            }
            let prefix = query(r, "prefix").unwrap_or("");
            lengths.insert(prefix.len());
            let new = Look {
                id: r.id,
                at: start_us(r),
                folder: query(r, "delimiter").is_some(),
                read: None,
                more: false,
            };
            let last = looks.insert((b, prefix), new);
            alone.extend(last.filter(told).map(|l| (b, l)));
        } else if r.kind == "GetObject"
            && let Some(k) = r.key.as_deref()
        {
            for n in lengths.iter().take_while(|n| **n <= k.len()) {
                if !k.is_char_boundary(*n) {
                    continue;
                }
                if let Some(l) = looks.get_mut(&(b, &k[..*n])) {
                    if l.folder && k[*n..].contains('/') {
                        continue;
                    }
                    match l.read {
                        None => l.read = Some((k, r.id)),
                        Some((of, _)) => l.more |= of != k,
                    }
                }
            }
        }
    }
    alone.extend(
        looks
            .into_iter()
            .map(|((b, _), l)| (b, l))
            .filter(|(_, l)| told(l)),
    );
    let alone: Vec<(&str, &str, i64, [u64; 2])> = alone
        .into_iter()
        .filter_map(|(b, l)| l.read.map(|(k, id)| (b, k, l.at, [l.id, id])))
        .collect();
    if alone.is_empty() {
        return;
    }
    let of: HashSet<(&str, &str, &str)> =
        alone.iter().filter_map(|(b, k, ..)| family(b, k)).collect();
    let mut wrote: HashMap<(&str, &str, &str), BTreeMap<&str, i64>> = HashMap::new();
    for r in records.iter().filter(|r| writes_object(r) && done(r)) {
        if let Some((b, k)) = at(r)
            && let Some(f) = family(b, k).filter(|f| of.contains(f))
            && let Some((_, n, _)) = numbered(k)
        {
            wrote.entry(f).or_default().entry(n).or_insert(end_us(r));
        }
    }
    let mut old: Vec<(&str, &str, String, [u64; 2])> = Vec::new();
    for (b, k, t, ids) in &alone {
        let (Some(f), Some((head, n, tail))) = (family(b, k), numbered(k)) else {
            continue;
        };
        let there: Vec<&str> = (wrote.get(&f).into_iter().flatten())
            .filter(|(_, made)| *made <= t)
            .map(|(n, _)| *n)
            .collect();
        let value = |n: &str| n.parse::<u64>().unwrap_or(0);
        let Some(top) = there.iter().copied().max_by_key(|n| value(n)) else {
            continue;
        };
        // (three or more, and the last of them by name)
        if there.len() >= 3 && value(top) > value(n) && there.iter().all(|m| *m <= n) {
            old.push((b, k, format!("{head}{top}{tail}"), *ids));
        }
    }
    old.sort_by_key(|(.., ids)| *ids);
    let Some((b, k, top, _)) = old.first() else {
        return;
    };
    let ids: BTreeSet<u64> = old.iter().flat_map(|(.., ids)| *ids).collect();
    out.push(
        warn(
            p(
                "obs.nameorder",
                &[
                    ("n", old.len().to_string()),
                    ("s", plural(old.len())),
                    ("key", place((b, k))),
                    ("newest", place((b, top))),
                    ("prefix", shared(old.iter().map(|(b, k, ..)| (*b, *k)))),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(old.iter().map(|(b, ..)| *b)),
    );
}

/// Keys two looked for at once, found missing, and both wrote, with nothing
/// to stop the second (`obs.raced`).
pub(super) fn raced(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut missed: HashMap<At, Vec<&Record>> = HashMap::new();
    for r in records.iter().filter(|r| is_miss(r) && !sondes_fault(r)) {
        if matches!(r.kind.as_str(), "HeadObject" | "GetObject")
            && let Some(at) = at(r)
        {
            missed.entry(at).or_default().push(r);
        }
    }
    missed.retain(|_, m| m.len() > 1);
    if missed.is_empty() {
        return;
    }
    let mut wrote: BTreeMap<At, Vec<&Record>> = BTreeMap::new();
    for r in records.iter().filter(|r| r.kind == "PutObject" && done(r)) {
        if let Some(at) = at(r).filter(|at| missed.contains_key(at)) {
            wrote.entry(at).or_default().push(r);
        }
    }
    // (a key written once has one maker)
    wrote.retain(|_, puts| puts.len() > 1);
    if wrote.is_empty() {
        return;
    }
    // what was found there: a writer that read the key before it wrote it
    // again is no second maker of it
    let mut found: HashMap<At, Vec<&Record>> = HashMap::new();
    for r in records.iter().filter(|r| r.status.is_some_and(|s| s < 300)) {
        if matches!(r.kind.as_str(), "HeadObject" | "GetObject")
            && let Some(at) = at(r).filter(|at| wrote.contains_key(at))
        {
            found.entry(at).or_default().push(r);
        }
    }
    let mut lost: Vec<(At, [u64; 4])> = Vec::new();
    for (at, mut puts) in wrote {
        puts.sort_by_key(|r| start_us(r));
        let looks = &missed[&at];
        // each write's own look: the last that ended before it began, by a
        // thread that is the writer's (one that only waits for the key is no
        // second writer)
        let look = |put: &Record, not: Option<u64>| {
            looks
                .iter()
                .filter(|m| end_us(m) <= start_us(put) && Some(m.id) != not)
                .filter(|m| !sonde_proxy::callers::apart(m, put))
                .max_by_key(|m| end_us(m))
                .copied()
        };
        let pair = puts.windows(2).find_map(|w| {
            let (a, b) = (w[0], w[1]);
            let second = look(b, None)?;
            let first = look(a, Some(second.id))?;
            let caller = |r| header(r, sonde_proxy::callers::CALLER_HEADER);
            // one piece of code twice at once, not a job's two writes of its
            // state while something waits for the key
            let alike = match (caller(a), caller(b)) {
                (Some(x), Some(y)) => x == y,
                _ => start_us(b) < end_us(a),
            };
            let etags = (crate::run::content_of(a), crate::run::content_of(b));
            let free = sonde_proxy::fault::condition_of(a).is_none()
                && sonde_proxy::fault::condition_of(b).is_none();
            let saw = found.get(&at).is_some_and(|f| {
                f.iter().any(|r| {
                    start_us(r) >= end_us(second)
                        && end_us(r) <= start_us(b)
                        && !sonde_proxy::callers::apart(r, b)
                })
            });
            (alike
                && free
                && !saw
                && start_us(second) < end_us(a)
                && matches!(etags, (Some(x), Some(y)) if x != y))
            .then_some([first.id, second.id, a.id, b.id])
        });
        if let Some(ids) = pair {
            lost.push((at, ids));
        }
    }
    let Some((first, _)) = lost.first() else {
        return;
    };
    let ids: BTreeSet<u64> = lost.iter().flat_map(|(_, ids)| *ids).collect();
    out.push(
        warn(
            p(
                "obs.raced",
                &[
                    ("n", lost.len().to_string()),
                    ("s", plural(lost.len())),
                    ("key", place(*first)),
                    ("prefix", shared(lost.iter().map(|(at, _)| *at))),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(lost.iter().map(|((b, _), _)| *b)),
    );
}

/// Objects that came while a round of a program was at work, and that its
/// next round, which read those that came after them, passed over: it goes
/// on from a time taken when it was done (`obs.passedover`).
pub(super) fn passed_over(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut rounds: HashMap<At, Vec<(i64, i64)>> = HashMap::new();
    for r in records {
        // (what goes on from a key is `obs.latekeys`')
        if !reqlog::is_listing(&r.kind) || !done(r) || query(r, "delimiter").is_some() {
            continue;
        }
        if later_page(r) || query(r, "start-after").is_some_and(|k| !k.is_empty()) {
            continue;
        }
        let at = (
            r.bucket.as_deref().unwrap_or(""),
            query(r, "prefix").unwrap_or(""),
        );
        rounds.entry(at).or_default().push((start_us(r), end_us(r)));
    }
    rounds.retain(|_, all| all.len() > 2);
    if rounds.is_empty() {
        return;
    }
    let lengths: BTreeSet<usize> = rounds.keys().map(|(_, p)| p.len()).collect();
    let listed = |(b, k): At| {
        lengths
            .iter()
            .take_while(|n| **n <= k.len())
            .filter(|n| k.is_char_boundary(**n))
            .any(|n| rounds.contains_key(&(b, &k[..*n])))
    };
    // each object under them: when it was written, how often, and read
    // (a run may write a million: small, its write by its place)
    struct Came {
        write: u32,
        once: bool,
        read: bool,
    }
    let mut came: HashMap<At, Came> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        let write = writes_object(r) && done(r);
        if !write && r.kind != "GetObject" && !r.kind.starts_with("Delete") {
            continue;
        }
        let Some(at) = at(r).filter(|at| listed(*at)) else {
            continue;
        };
        if write {
            came.entry(at)
                .and_modify(|o| o.once = false)
                .or_insert(Came {
                    write: i as u32,
                    once: true,
                    read: false,
                });
        } else if let Some(o) = came.get_mut(&at) {
            // (taken away is dealt with, as read is)
            o.read = true;
        }
    }
    // (by name: a place's are side by side, not looked for among all of them)
    let mut came: Vec<(At, Came)> = came.into_iter().filter(|(_, o)| o.once).collect();
    came.sort_unstable_by_key(|(at, _)| *at);
    let mut passed: BTreeMap<At, u64> = BTreeMap::new();
    let mut ids: BTreeSet<u64> = BTreeSet::new();
    'places: for ((b, prefix), all) in &mut rounds {
        all.sort_unstable();
        let write = |o: &Came| &records[o.write as usize];
        let from = came.partition_point(|(at, _)| *at < (*b, *prefix));
        let mut here: Vec<(&str, &Came)> = came[from..]
            .iter()
            .take_while(|((cb, k), _)| cb == b && k.starts_with(*prefix))
            .map(|((_, k), o)| (*k, o))
            .collect();
        here.sort_by_key(|(k, o)| (end_us(write(o)), *k));
        let shapes: HashSet<String> = here
            .iter()
            .filter(|(_, o)| o.read)
            .map(|(k, _)| crate::profile::stable(k))
            .collect();
        here.retain(|(k, _)| shapes.contains(&crate::profile::stable(k)));
        let mut over: Vec<(&str, u64)> = Vec::new();
        for w in all.windows(2) {
            let (since, until) = (w[0].1, w[1].0);
            let round: Vec<&(&str, &Came)> = here
                .iter()
                .filter(|(_, o)| start_us(write(o)) >= since && end_us(write(o)) <= until)
                .collect();
            let first = round.iter().position(|(_, o)| o.read);
            // (a round that read none of what came says nothing)
            let Some(first) = first else { continue };
            // and those after the first read were read too: a time tells
            // them apart, and nothing else
            let from = start_us(write(round[first].1));
            if (round[first..].iter()).any(|(_, o)| !o.read && start_us(write(o)) > from) {
                continue 'places;
            }
            over.extend(round[..first].iter().map(|(k, o)| (*k, write(o).id)));
            if first > 0 {
                ids.insert(write(round[first].1).id);
            }
        }
        for (k, id) in over {
            passed.insert((b, k), id);
        }
    }
    let (Some((first, _)), true) = (passed.first_key_value(), passed.len() >= ctx.at(3, 1)) else {
        return;
    };
    ids.extend(passed.values());
    out.push(
        warn(
            p(
                "obs.passedover",
                &[
                    ("n", passed.len().to_string()),
                    ("s", plural(passed.len())),
                    ("key", place(*first)),
                    ("prefix", shared(passed.keys().copied())),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(passed.keys().map(|(b, _)| *b)),
    );
}

/// Inputs copied away and deleted, then read where they went, and only then
/// made into something (`obs.movedfirst`): a stop in between leaves them
/// where done work is, with nothing made of them.
pub(super) fn moved_first(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut copies: HashMap<At, ((String, String), &Record)> = HashMap::new();
    for r in records.iter().filter(|r| r.kind == "CopyObject" && done(r)) {
        if let (Some(to), Some(from)) = (at(r), crate::stored::copy_source(r))
            && (to.0, to.1) != (from.0.as_str(), from.1.as_str())
        {
            copies.insert(to, (from, r));
        }
    }
    if copies.len() < ctx.at(3, 1) {
        return;
    }
    let gone: HashMap<At, (i64, u64)> = crate::publish::deleted(records, ctx.batches())
        .into_iter()
        .map(|(i, b, k)| ((b, k), (start_us(&records[i]), records[i].id)))
        .collect();
    // (one that is moved on once it is dealt with was only taken in hand)
    let on: HashSet<(String, String)> = copies.values().map(|(from, _)| from.clone()).collect();
    copies.retain(|to, (from, c)| {
        !gone.contains_key(to)
            && !on.contains(&(to.0.to_string(), to.1.to_string()))
            && gone
                .get(&(from.0.as_str(), from.1.as_str()))
                .is_some_and(|(t, _)| *t >= end_us(c))
    });
    if copies.len() < ctx.at(3, 1) {
        return;
    }
    // where each went, first read after its original was deleted
    let mut reads: BTreeMap<At, &Record> = BTreeMap::new();
    for r in records.iter().filter(|r| r.kind == "GetObject" && done(r)) {
        if let Some(to) = at(r)
            && let Some((from, _)) = copies.get(&to)
            && start_us(r) >= gone[&(from.0.as_str(), from.1.as_str())].0
        {
            reads.entry(to).or_insert(r);
        }
    }
    if reads.len() < ctx.at(3, 1) {
        return;
    }
    // … and as many written after, in one folder that is not theirs
    let folders: HashSet<At> = copies
        .iter()
        .flat_map(|(to, (from, _))| {
            [
                (to.0, folder_of(to.1)),
                (from.0.as_str(), folder_of(&from.1)),
            ]
        })
        .collect();
    let mut made: HashMap<At, Vec<i64>> = HashMap::new();
    for r in records.iter().filter(|r| r.kind == "PutObject" && done(r)) {
        if let Some((b, k)) = at(r)
            && !folders.contains(&(b, folder_of(k)))
        {
            made.entry((b, folder_of(k))).or_default().push(start_us(r));
        }
    }
    let mut ends: Vec<i64> = reads.values().map(|r| end_us(r)).collect();
    ends.sort_unstable();
    let each = made.into_values().any(|mut puts| {
        puts.sort_unstable();
        let mut puts = puts.into_iter();
        ends.iter().all(|e| puts.any(|t| t >= *e))
    });
    let (Some((first, _)), true) = (reads.first_key_value(), each) else {
        return;
    };
    let mut ids: BTreeSet<u64> = BTreeSet::new();
    for (to, r) in &reads {
        let (from, c) = &copies[to];
        ids.extend([c.id, gone[&(from.0.as_str(), from.1.as_str())].1, r.id]);
    }
    out.push(
        warn(
            p(
                "obs.movedfirst",
                &[
                    ("n", reads.len().to_string()),
                    ("s", plural(reads.len())),
                    ("key", place(*first)),
                    ("prefix", shared(reads.keys().copied())),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(reads.keys().map(|(b, _)| *b)),
    );
}
