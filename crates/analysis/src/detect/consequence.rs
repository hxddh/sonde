use std::collections::BTreeMap;

use super::said::{At, at, differ, done, place, shared};
use super::*;
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;
use sonde_proxy::callers;

// what a run did to its data, read from the requests alone (50.0): a name in
// use taken for a new one; a round that read what the round before left; its
// own output taken for input; a name asked for in another spelling; objects
// deleted under who was reading them; tags wiped; a copy that made an old
// object the newest; a write refused and let go. Each is said of what
// happened, never of what could.

/// The function a request was sent from (its innermost frame's), where a
/// caller is known.
fn function(r: &Record) -> Option<String> {
    Some(callers::path(r).first()?.rsplit_once(' ')?.1.to_string())
}

/// Whether `look` was sent on the way of the function that sent `r`, itself
/// or through helpers: `r`'s own, or the one that called it when that is a
/// helper's (`put`), but not a whole program's.
fn led_to(look: &Record, r: &Record) -> bool {
    fn name(f: &str) -> Option<&str> {
        f.rsplit_once(' ').map(|(_, name)| name)
    }
    let whole = |n: &str| matches!(n, "<module>" | "main" | "__main__" | "<anonymous>");
    let (path, from) = (callers::path(r), callers::path(look));
    (path.iter().take(2).enumerate())
        .filter_map(|(i, f)| Some((i, name(f)?)))
        .filter(|(i, n)| *i == 0 || !whole(n))
        .any(|(_, n)| from.iter().take(4).any(|f| name(f) == Some(n)))
}

fn folder<'a>((b, k): At<'a>) -> (&'a str, &'a str) {
    (b, folder_of(k))
}

fn reads(r: &Record) -> bool {
    r.kind == "GetObject" && done(r)
}

/// The run's requests that `of` holds of, in the order they were sent.
fn in_order(ctx: &Ctx, of: &dyn Fn(&Record) -> bool) -> Vec<usize> {
    let mut all: Vec<u32> = (ctx.records.iter().enumerate())
        .filter(|(_, r)| of(r))
        .map(|(i, _)| i as u32)
        .collect();
    all.sort_unstable_by_key(|i| {
        let r = &ctx.records[*i as usize];
        (start_us(r), r.id)
    });
    all.into_iter().map(|i| i as usize).collect()
}

/// The keys a run wrote more than once, by [`crate::profile::object_of`]: of
/// most runs none, and then nothing more is asked of its keys (a map of a
/// million is a tenth of what the analysis takes).
fn written_twice(ctx: &Ctx) -> HashSet<u64> {
    let mut all: Vec<u64> = (ctx.records.iter())
        .filter(|r| writes_object(r))
        .map(crate::profile::object_of)
        .collect();
    all.sort_unstable();
    all.windows(2)
        .filter(|w| w[0] == w[1])
        .map(|w| w[0])
        .collect()
}

/// What the run knows to stand in the store: the keys it wrote, and those a
/// listing named or a read got, from when.
fn standing<'a>(ctx: &Ctx<'a>) -> HashMap<(&'a str, std::borrow::Cow<'a, str>), i64> {
    let mut of: HashMap<(&str, std::borrow::Cow<str>), i64> = HashMap::new();
    let mut put = |b: &'a str, k: std::borrow::Cow<'a, str>, t: i64| {
        let e = of.entry((b, k)).or_insert(t);
        *e = (*e).min(t);
    };
    for r in ctx.records {
        let Some(b) = r.bucket.as_deref() else {
            continue;
        };
        if let Some(k) = r.key.as_deref() {
            if writes_object(r) || reads(r) || (r.kind == "HeadObject" && done(r)) {
                put(b, k.into(), end_us(r));
            }
        } else if let Some(said) = r.header(reqlog::LISTED_HEADER) {
            for (k, ..) in reqlog::named(said) {
                put(b, k, end_us(r));
            }
        }
    }
    of
}

fn finding(
    ctx: &Ctx,
    out: &mut Vec<Observation>,
    key: &'static str,
    args: &[(&'static str, String)],
    ids: &BTreeSet<u64>,
    keys: &mut dyn Iterator<Item = At>,
) {
    let buckets: BTreeSet<String> = keys.map(|(b, _)| b.to_string()).collect();
    out.push(
        warn(p(key, args), ctx.of_records(&mut ids.iter().copied()))
            .weigh(ids.len(), 0, ctx.total)
            .across(buckets.iter().map(String::as_str)),
    );
}

/// A name with a number in it that a function looked for in a listing, took
/// for free and wrote, though an object stood there that nothing had read
/// (`obs.nameinuse`): the next number told by a count, of names one of which
/// was deleted since. Said beside the same function's writes of names that
/// were free.
pub(super) fn name_in_use(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let twice = written_twice(ctx);
    if twice.is_empty() || !records.iter().any(|r| reqlog::is_listing(&r.kind)) {
        return;
    }
    let digits = |k: &str| k[folder_of(k).len()..].bytes().any(|c| c.is_ascii_digit());
    // each key's last write, whether it was read since; each function's looks
    let mut stands: HashMap<At, (usize, bool)> = HashMap::new();
    let mut looks: Vec<(usize, bool)> = Vec::new();
    #[derive(Default)]
    struct Of<'a> {
        free: usize,
        // (read before, or with no look of its own: it knew)
        knew: usize,
        used: Vec<(At<'a>, [u64; 3])>,
    }
    let mut by: BTreeMap<(String, &str, String), Of> = BTreeMap::new();
    let deletes: HashMap<usize, Vec<At>> = {
        let mut of: HashMap<usize, Vec<At>> = HashMap::new();
        for (i, b, k) in crate::publish::deleted(records, ctx.batches()) {
            of.entry(i).or_default().push((b, k));
        }
        of
    };
    let asked = |r: &Record| {
        reqlog::is_listing(&r.kind)
            || r.kind == "DeleteObjects"
            || r.kind == "PutObject"
            || (r.key.is_some() && twice.contains(&crate::profile::object_of(r)))
    };
    for i in in_order(ctx, &asked) {
        let r = &records[i];
        if reqlog::is_listing(&r.kind) && done(r) {
            looks.push((i, false));
            if looks.len() > 64 {
                looks.remove(0);
            }
            continue;
        }
        for gone in deletes.get(&i).into_iter().flatten() {
            stands.remove(gone);
        }
        let Some(k) = at(r) else { continue };
        if reads(r) || r.kind == "HeadObject" {
            if let Some(s) = stands.get_mut(&k) {
                s.1 = true;
            }
            continue;
        }
        if !writes_object(r) {
            continue;
        }
        let before = (twice.contains(&crate::profile::object_of(r)))
            .then(|| stands.insert(k, (i, false)))
            .flatten();
        // (on a condition, the store itself would have refused it)
        if r.kind != "PutObject" || header(r, "if-none-match").is_some() || !digits(k.1) {
            continue;
        }
        let Some(name) = function(r) else { continue };
        let look = (looks.iter_mut().rev()).find(|(l, taken)| {
            let l = &records[*l];
            !taken
                && end_us(l) <= start_us(r)
                && l.bucket == r.bucket
                && query(l, "prefix").is_some_and(|p| k.1.starts_with(p) && p.len() < k.1.len())
                && led_to(l, r)
        });
        let of = by
            .entry((name, k.0, crate::profile::stable(folder_of(k.1))))
            .or_default();
        let Some(look) = look else {
            of.knew += 1;
            continue;
        };
        look.1 = true;
        match before {
            None => of.free += 1,
            Some((w, false)) if differ(&records[w], r) && end_us(&records[w]) <= start_us(r) => {
                of.used.push((k, [records[w].id, records[look.0].id, r.id]));
            }
            Some(_) => of.knew += 1,
        }
    }
    by.retain(|_, o| !o.used.is_empty() && o.knew == 0 && o.free >= o.used.len().max(ctx.at(2, 1)));
    let lost: Vec<&(At, [u64; 3])> = by.values().flat_map(|o| &o.used).collect();
    let Some((first, _)) = lost.first() else {
        return;
    };
    let ids: BTreeSet<u64> = lost.iter().flat_map(|(_, ids)| *ids).collect();
    let n = lost.len();
    finding(
        ctx,
        out,
        "obs.nameinuse",
        &[
            ("n", n.to_string()),
            ("s", plural(n)),
            ("key", place(*first)),
        ],
        &ids,
        &mut lost.iter().map(|(at, _)| *at),
    );
}

/// Objects read a second time after a look at their folder, unchanged, for
/// another result, and written anew only after (`obs.staleround`): the round
/// went by what the round before had left. Their new contents are read by
/// nothing.
pub(super) fn stale_round(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let twice = written_twice(ctx);
    if twice.is_empty() {
        return;
    }
    let mut of: BTreeMap<At, Vec<usize>> = BTreeMap::new();
    let of_one = |r: &Record| {
        (reads(r) || writes_object(r)) && twice.contains(&crate::profile::object_of(r))
    };
    for i in in_order(ctx, &of_one) {
        if let Some(k) = at(&records[i]) {
            of.entry(k).or_default().push(i);
        }
    }
    // a key of the kind: written, read by a line, read by it again, written
    // with other contents, and never read after
    struct Stale<'a> {
        key: At<'a>,
        first: usize,
        again: usize,
        then: usize,
    }
    let mut by: BTreeMap<(&str, &str, String), Vec<Stale>> = BTreeMap::new();
    for (k, all) in &of {
        let [.., w, a, b, then] = all[..] else {
            continue;
        };
        let (w, a, b, t) = (&records[w], &records[a], &records[b], &records[then]);
        if !(writes_object(w) && reads(a) && reads(b) && writes_object(t)) {
            continue;
        }
        let line = callers::edit_place(a);
        if line.is_none() || line != callers::edit_place(b) {
            continue;
        }
        if !differ(w, t) || differ(a, b) || end_us(b) > start_us(t) || end_us(a) > start_us(b) {
            continue;
        }
        let (b_, f) = folder(*k);
        by.entry((b_, f, line.unwrap_or_default()))
            .or_default()
            .push(Stale {
                key: *k,
                first: all[all.len() - 3],
                again: all[all.len() - 2],
                then,
            });
    }
    if by.is_empty() {
        return;
    }
    let mut whole: BTreeMap<(&str, &str), HashSet<&str>> = (by.keys())
        .map(|(b, f, _)| ((*b, *f), HashSet::new()))
        .collect();
    for k in records.iter().filter(|r| writes_object(r)).filter_map(at) {
        if let Some(all) = whole.get_mut(&folder(k)) {
            all.insert(k.1);
        }
    }
    // (most of what the folder holds, and between the two reads a result
    // written elsewhere, and the folder looked at)
    by.retain(|(b, f, _), all| {
        if all.len() < ctx.at(3, 2) || all.len() * 5 < whole[&(*b, *f)].len() * 4 {
            return false;
        }
        let from = all.iter().map(|s| end_us(&records[s.first])).max();
        let to = all.iter().map(|s| start_us(&records[s.again])).min();
        let (Some(from), Some(to)) = (from, to) else {
            return false;
        };
        let between = |r: &&Record| start_us(r) >= from && end_us(r) <= to;
        let looked = records.iter().filter(between).any(|r| {
            reqlog::is_listing(&r.kind)
                && r.bucket.as_deref() == Some(*b)
                && query(r, "prefix").is_some_and(|p| f.starts_with(p.trim_end_matches('/')))
        });
        let wrote = (records.iter().filter(between))
            .any(|r| writes_object(r) && at(r).is_some_and(|k| folder(k) != (*b, *f)));
        looked && wrote
    });
    let stale: Vec<&Stale> = by.values().flatten().collect();
    let Some(first) = stale.first() else { return };
    claims
        .stale
        .extend(stale.iter().map(|s| records[s.then].id));
    let ids: BTreeSet<u64> = (stale.iter())
        .flat_map(|s| [s.first, s.again, s.then])
        .map(|i| records[i].id)
        .collect();
    finding(
        ctx,
        out,
        "obs.staleround",
        &[
            ("n", stale.len().to_string()),
            ("key", place(first.key)),
            ("prefix", shared(stale.iter().map(|s| s.key))),
        ],
        &ids,
        &mut stale.iter().map(|s| s.key),
    );
}

/// Whether a name begins, or ends, with the same word twice, past a digit
/// or two (`preview_preview_a.jpg`, `a.json.gz.gz`).
fn doubled(name: &str) -> bool {
    let n = name.as_bytes();
    let word = |w: &[u8]| w.iter().any(u8::is_ascii_alphabetic);
    (2..=n.len() / 2).any(|l| {
        let e = n.len();
        (n[..l] == n[l..2 * l] && word(&n[..l]))
            || (n[e - l..] == n[e - 2 * l..e - l] && word(&n[e - l..]))
    })
}

fn base(k: &str) -> &str {
    &k[folder_of(k).len()..]
}

/// What a line wrote of an object read by another line, taken by that line
/// for an object to read, and what it wrote of that (`obs.ownoutput`):
/// `preview_preview_IMG.jpg`. Told by the names, each held whole in the
/// next, beside inputs that are not its own.
pub(super) fn own_output(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    if !(records.iter()).any(|r| writes_object(r) && at(r).is_some_and(|k| doubled(base(k.1)))) {
        return;
    }
    let mut wrote: HashMap<At, usize> = HashMap::new();
    let mut read: HashMap<At, usize> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        let Some(k) = at(r) else { continue };
        if writes_object(r) {
            wrote.entry(k).or_insert(i);
        } else if reads(r) {
            read.entry(k).or_insert(i);
        }
    }
    // what it added to a name: `preview_` before, `` after
    let mut kinds: BTreeMap<((&str, &str), String, String), Vec<[At; 3]>> = BTreeMap::new();
    let mut keys: Vec<At> = (wrote.keys().copied())
        .filter(|k| doubled(base(k.1)))
        .collect();
    keys.sort_unstable();
    for last in keys {
        let (name, dir) = (base(last.1), folder(last));
        // (the name it was made of: a part of it, itself made and read)
        let made = |added: usize, before: bool| -> Option<([At; 3], (String, String))> {
            let cut = |n: &str| -> Option<String> {
                let at = if before {
                    added
                } else {
                    n.len().checked_sub(added)?
                };
                if !n.is_char_boundary(at) || at == 0 || at >= n.len() {
                    return None;
                }
                Some(if before { &n[at..] } else { &n[..at] }.to_string())
            };
            let pre = |n: &str| -> String {
                if before {
                    &n[..added]
                } else {
                    &n[n.len() - added..]
                }
                .to_string()
            };
            let mid = cut(name)?;
            let first = cut(&mid)?;
            if first.len() < 3 || pre(name) != pre(&mid) {
                return None;
            }
            let find = |n: &str| {
                let k = format!("{}{n}", dir.1);
                let i = *read.get(&(last.0, k.as_str()))?;
                at(&records[i])
            };
            let (mid, first) = (find(&mid)?, find(&first)?);
            // in the order of it: read, written, read, written
            let (a, b, c, d) = (
                &records[read[&first]],
                &records[*wrote.get(&mid)?],
                &records[read[&mid]],
                &records[wrote[&last]],
            );
            let ordered =
                end_us(a) <= start_us(b) && end_us(b) <= start_us(c) && end_us(c) <= start_us(d);
            let lines = callers::edit_place(a) == callers::edit_place(c)
                && callers::edit_place(b) == callers::edit_place(d);
            let added = pre(name);
            let added = if before {
                (added, String::new())
            } else {
                (String::new(), added)
            };
            (ordered && lines).then_some(([first, mid, last], added))
        };
        // (a repeated beginning or end is at most half the name)
        let twice = (2..=name.len() / 2).filter(|n| name.is_char_boundary(*n));
        let found = twice.clone().find_map(|n| {
            let doubled = name.is_char_boundary(2 * n) && name[..n] == name[n..2 * n];
            doubled.then(|| made(n, true)).flatten()
        });
        let found = found.or_else(|| {
            twice.clone().find_map(|n| {
                let (e, m) = (name.len(), name.len() - n);
                let l = m.checked_sub(n)?;
                (name.is_char_boundary(m) && name.is_char_boundary(l) && name[m..e] == name[l..m])
                    .then(|| made(n, false))
                    .flatten()
            })
        });
        if let Some((chain, (pre, suf))) = found {
            kinds.entry((dir, pre, suf)).or_default().push(chain);
        }
    }
    kinds.retain(|_, all| all.len() >= ctx.at(2, 1));
    let all: Vec<&[At; 3]> = kinds.values().flatten().collect();
    let Some(first) = all.first() else { return };
    let ids: BTreeSet<u64> = (all.iter())
        .flat_map(|[_, mid, last]| [wrote[mid], read[mid], wrote[last]])
        .map(|i| records[i].id)
        .collect();
    finding(
        ctx,
        out,
        "obs.ownoutput",
        &[
            ("n", all.len().to_string()),
            ("key", place(first[2])),
            ("from", base(first[1].1).to_string()),
            ("prefix", shared(all.iter().map(|c| c[2]))),
        ],
        &ids,
        &mut all.iter().map(|c| c[2]),
    );
}

/// A name with its escapes undone, `+` a space: how an event says a key.
fn decoded(k: &str) -> Option<String> {
    if !k.contains(['%', '+']) {
        return None;
    }
    let plus = k.replace('+', " ");
    let said = percent_encoding::percent_decode_str(&plus)
        .decode_utf8()
        .ok()?;
    (said != k).then(|| said.into_owned())
}

/// The other ways a name not found could have been meant.
fn meant(b: &str, k: &str) -> Vec<String> {
    let mut all: Vec<String> = decoded(k).into_iter().collect();
    // (a key begun with its slash, its bucket or its URL)
    let bare = k
        .strip_prefix("s3://")
        .or_else(|| k.strip_prefix("s3a://"))
        .unwrap_or(k)
        .trim_start_matches('/');
    let bare = bare
        .strip_prefix(b)
        .and_then(|r| r.strip_prefix('/'))
        .unwrap_or(bare);
    all.push(bare.to_string());
    let mut one = bare.to_string();
    while one.contains("//") {
        one = one.replace("//", "/");
    }
    all.push(one);
    all.push(k.trim().to_string());
    all.retain(|m| m != k && !m.is_empty());
    all
}

/// Objects asked for under another spelling of their name and not found,
/// though they stand under the right one (`obs.misspelt`): a key of an event
/// used as it comes (`a+b%2B`), one with the bucket or a slash before it. A
/// program that then asks by the right one looks for both on purpose.
pub(super) fn misspelt(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let missed: Vec<(usize, At, Vec<String>)> = (ctx.records.iter().enumerate())
        .filter(|(_, r)| is_miss(r) && !sondes_fault(r))
        .filter_map(|(i, r)| {
            let k = at(r)?;
            let all = meant(k.0, k.1);
            (!all.is_empty()).then_some((i, k, all))
        })
        .collect();
    if missed.is_empty() {
        return;
    }
    let there = standing(ctx);
    let mut asked: HashMap<At, i64> = HashMap::new();
    for r in ctx.records {
        if let Some(k) = at(r).filter(|_| matches!(r.kind.as_str(), "GetObject" | "HeadObject")) {
            let e = asked.entry(k).or_insert(i64::MIN);
            *e = (*e).max(start_us(r));
        }
    }
    let mut found: BTreeMap<At, (String, BTreeSet<u64>)> = BTreeMap::new();
    for (i, k, all) in &missed {
        let r = &ctx.records[*i];
        let real = all.iter().find(|m| {
            there.contains_key(&(k.0, m.as_str().into()))
                && !there.contains_key(&(k.0, k.1.into()))
                && asked
                    .get(&(k.0, m.as_str()))
                    .is_none_or(|t| *t < start_us(r))
        });
        if let Some(real) = real {
            let e = found
                .entry(*k)
                .or_insert_with(|| (real.clone(), BTreeSet::new()));
            e.1.insert(r.id);
        }
    }
    let Some((first, (real, _))) = found.first_key_value() else {
        return;
    };
    let ids: BTreeSet<u64> = found.values().flat_map(|(_, ids)| ids).copied().collect();
    let n = found.len();
    finding(
        ctx,
        out,
        "obs.misspelt",
        &[
            ("n", n.to_string()),
            ("s", plural(n)),
            ("were", if n == 1 { "was" } else { "were" }.into()),
            ("key", place(*first)),
            ("real", real.clone()),
        ],
        &ids,
        &mut found.keys().copied(),
    );
}

/// Objects of one set deleted together while a reader was at it
/// (`obs.deletedinuse`): it had read some of the folder, and the next was
/// gone. A consumer that deletes what it has itself read is a queue, whose
/// others find nothing by design.
pub(super) fn deleted_in_use(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let missed: Vec<usize> = (records.iter().enumerate())
        .filter(|(_, r)| r.kind == "GetObject" && is_miss(r) && !sondes_fault(r))
        .map(|(i, _)| i)
        .collect();
    if missed.is_empty() {
        return;
    }
    let gone = crate::publish::deleted(records, ctx.batches());
    // each key's deletes, and how many of a folder one function deletes
    let mut of: HashMap<At, Vec<usize>> = HashMap::new();
    let mut sets: HashMap<((&str, &str), Option<String>), usize> = HashMap::new();
    for (i, b, k) in &gone {
        of.entry((*b, *k)).or_default().push(*i);
        *sets
            .entry((folder((*b, *k)), function(&records[*i])))
            .or_default() += 1;
    }
    let mut got: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    let near: HashSet<(&str, &str)> = (missed.iter())
        .filter_map(|i| at(&records[*i]).map(folder))
        .collect();
    for (i, r) in records.iter().enumerate().filter(|(_, r)| reads(r)) {
        if let Some(k) = at(r).filter(|k| near.contains(&folder(*k))) {
            got.entry(folder(k)).or_default().push(i);
        }
    }
    let mut found: BTreeMap<At, [u64; 3]> = BTreeMap::new();
    for i in missed {
        let r = &records[i];
        let Some(k) = at(r) else { continue };
        let Some(d) = (of.get(&k).into_iter().flatten())
            .rfind(|d| start_us(&records[**d]) <= end_us(r))
            .map(|d| &records[*d])
        else {
            continue;
        };
        // (looked for and gone long since: no set of its own it was part way
        // through)
        let by = function(d);
        if by.is_none() || by == function(r) || sets[&(folder(k), by.clone())] < 2 {
            continue;
        }
        // (one of a folder where one kind of thread puts things and takes
        // them back, another than the reader's: gone is an answer, 51.0. A
        // set taken away whole has nothing put beside it after)
        let kept = |w: &&Record| writes_object(w) && callers::together(w, d);
        let goes_on =
            |w: &Record| at(w).is_some_and(|x| folder(x) == folder(k)) && start_us(w) > end_us(d);
        if callers::apart(r, d)
            && callers::pid(r) == callers::pid(d)
            && records.iter().filter(kept).any(|w| at(w) == Some(k))
            && records.iter().filter(kept).any(goes_on)
        {
            continue;
        }
        let near = got
            .get(&folder(k))
            .into_iter()
            .flatten()
            .map(|i| &records[*i]);
        // read by who deletes it: taken, not in use
        let same = |x: &&Record| {
            callers::path(x).iter().any(|f| {
                f.rsplit_once(' ')
                    .is_some_and(|(_, n)| Some(n) == by.as_deref())
            })
        };
        if near.clone().any(|x| at(x) == Some(k) && same(&x)) {
            continue;
        }
        let place_of = callers::caller(r);
        let before = near
            .filter(|x| at(x) != Some(k) && callers::caller(x) == place_of)
            .filter(|x| end_us(x) <= start_us(r) && start_us(x) <= end_us(d))
            .max_by_key(|x| start_us(x));
        // a write since, and it was not the delete it met
        let anew = records.iter().any(|w| {
            writes_object(w)
                && at(w) == Some(k)
                && start_us(w) > start_us(d)
                && end_us(w) < start_us(r)
        });
        if let Some(before) = before.filter(|_| !anew) {
            found.insert(k, [before.id, d.id, r.id]);
        }
    }
    let Some((first, _)) = found.first_key_value() else {
        return;
    };
    let ids: BTreeSet<u64> = found.values().flatten().copied().collect();
    let n = found.len();
    finding(
        ctx,
        out,
        "obs.deletedinuse",
        &[
            ("n", n.to_string()),
            ("s", plural(n)),
            ("key", place(*first)),
            ("prefix", place(folder(*first))),
        ],
        &ids,
        &mut found.keys().copied(),
    );
}

/// The names of the tags a request sends with its object.
fn tags_of(r: &Record) -> Vec<String> {
    let said = header(r, "x-amz-tagging").unwrap_or("");
    said.split('&')
        .filter_map(|t| t.split('=').next())
        .filter(|t| !t.is_empty())
        .map(|t| decoded(t).unwrap_or_else(|| t.to_string()))
        .collect()
}

/// Objects stored with tags, then given others by `PutObjectTagging`
/// (`obs.tagslost`): it puts the whole set, so the first are gone. Asked
/// for between (`GetObjectTagging`), the program knew them.
pub(super) fn tags_lost(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let sets = |r: &Record| r.kind == "PutObjectTagging" && done(r);
    let keys: HashSet<At> = (ctx.records.iter())
        .filter(|r| sets(r))
        .filter_map(at)
        .collect();
    if keys.is_empty() {
        return;
    }
    let mut of: BTreeMap<At, Vec<&Record>> = BTreeMap::new();
    for r in ctx.records.iter().filter(|r| done(r)) {
        if let Some(k) = at(r).filter(|k| keys.contains(k)) {
            of.entry(k).or_default().push(r);
        }
    }
    let mut lost: BTreeMap<At, ([u64; 2], Vec<String>)> = BTreeMap::new();
    for (k, all) in &mut of {
        all.sort_by_key(|r| (start_us(r), r.id));
        let mut has: Option<(u64, Vec<String>)> = None;
        for r in all {
            match r.kind.as_str() {
                "PutObject" | "CreateMultipartUpload" => {
                    has = Some((r.id, tags_of(r))).filter(|(_, t)| !t.is_empty());
                }
                "GetObjectTagging" => has = None,
                "PutObjectTagging" => {
                    let body = r.rare().request_body.as_deref().unwrap_or("");
                    let Some((id, had)) = has.take().filter(|_| body.contains("<Key>")) else {
                        continue;
                    };
                    let gone: Vec<String> = had
                        .into_iter()
                        .filter(|t| !body.contains(&format!("<Key>{t}</Key>")))
                        .collect();
                    if !gone.is_empty() {
                        lost.insert(*k, ([id, r.id], gone));
                    }
                }
                _ => {}
            }
        }
    }
    if lost.len() < ctx.at(2, 1) {
        return;
    }
    let Some((first, (_, what))) = lost.first_key_value() else {
        return;
    };
    let ids: BTreeSet<u64> = lost.values().flat_map(|(ids, _)| *ids).collect();
    finding(
        ctx,
        out,
        "obs.tagslost",
        &[
            ("n", lost.len().to_string()),
            ("key", place(*first)),
            ("what", what.join(", ")),
            ("prefix", shared(lost.keys().copied())),
        ],
        &ids,
        &mut lost.keys().copied(),
    );
}

/// An object read as the newest of its folder that is so only by a copy onto
/// itself (`obs.renewed`): two or more old ones were copied so (another class,
/// other metadata), which makes their LastModified now, and one listed after
/// was read, alone, though another was written later.
pub(super) fn renewed(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut copied: HashMap<At, usize> = HashMap::new();
    let mut wrote: HashMap<At, i64> = HashMap::new();
    let gone: HashSet<At> = crate::publish::deleted(records, ctx.batches())
        .into_iter()
        .map(|(_, b, k)| (b, k))
        .collect();
    let own = |r: &Record| {
        crate::stored::copy_source(r)
            .is_some_and(|(b, s)| r.bucket.as_deref() == Some(&*b) && r.key.as_deref() == Some(&*s))
    };
    if !records.iter().any(|r| r.kind == "CopyObject" && own(r)) {
        return;
    }
    let order = in_order(ctx, &|_| true);
    let mut found: BTreeMap<At, (At, [u64; 3])> = BTreeMap::new();
    let mut looks: Vec<usize> = Vec::new();
    // each look, and what its function read after it
    let mut read_of: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in order {
        let r = &records[i];
        if reqlog::is_listing(&r.kind) && done(r) {
            looks.push(i);
            continue;
        }
        let Some(k) = at(r) else { continue };
        if writes_object(r) {
            if own(r) {
                copied.insert(k, i);
            } else {
                copied.remove(&k);
                wrote.insert(k, end_us(r));
            }
        } else if reads(r)
            && !copied.is_empty()
            && let Some(l) = looks.iter().rev().take(16).find(|l| {
                let l = &records[**l];
                end_us(l) <= start_us(r)
                    && l.bucket == r.bucket
                    && query(l, "prefix").is_some_and(|p| k.1.starts_with(p))
                    && led_to(l, r)
            })
        {
            read_of.entry(*l).or_default().push(i);
        }
    }
    for (l, read) in &read_of {
        let [i] = read[..] else { continue };
        let (look, r) = (&records[*l], &records[i]);
        let Some(k) = at(r) else { continue };
        let Some(c) = copied.get(&k).map(|c| &records[*c]) else {
            continue;
        };
        let prefix = query(look, "prefix").unwrap_or("");
        let under = |x: &At| x.0 == k.0 && x.1.starts_with(prefix);
        let before = |c: &Record| end_us(c) <= start_us(look);
        let others: Vec<&Record> = (copied.iter())
            .filter(|(x, c)| under(x) && before(&records[**c]))
            .map(|(_, c)| &records[*c])
            .collect();
        // (the last of them copied: the newest by the store's clock, which
        // says a time to the second)
        let second = |c: &Record| end_us(c) / 1_000_000;
        let last = others.iter().map(|c| second(c)).max();
        if others.len() < ctx.at(2, 1) || last.is_none_or(|t| t > second(c) + 1) {
            continue;
        }
        let Some(own) = wrote.get(&k) else { continue };
        let newest = (wrote.iter())
            .filter(|(x, t)| under(x) && !gone.contains(*x) && **t < start_us(look))
            .max_by_key(|(x, t)| (**t, x.1));
        if let Some((n, t)) = newest
            && t > own
            && !copied.contains_key(n)
        {
            found.insert(k, (*n, [c.id, look.id, r.id]));
        }
    }
    let Some((first, (newest, _))) = found.first_key_value() else {
        return;
    };
    let ids: BTreeSet<u64> = found.values().flat_map(|(_, ids)| *ids).collect();
    finding(
        ctx,
        out,
        "obs.renewed",
        &[
            ("key", place(*first)),
            ("newest", base(newest.1).to_string()),
        ],
        &ids,
        &mut found.keys().copied(),
    );
}

/// Bodies refused because the key was there (`If-None-Match: *`, 412) and
/// let go, though what stood there was of another size (`obs.notstored`):
/// taken for stored already, and nowhere. A body sent again (under the next
/// number), or the object read to merge with, is not let go.
pub(super) fn not_stored(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    /// A lock's or a marker's body is its owner's name: it is meant to lose.
    const BODY: u64 = 512;
    let records = ctx.records;
    let refused = |r: &Record| {
        r.kind == "PutObject"
            && r.status == Some(412)
            && !sondes_fault(r)
            && header(r, "if-none-match").is_some()
            && r.request_bytes.get().is_some_and(|n| n >= BODY)
    };
    if !records.iter().any(refused) {
        return;
    }
    let mut stands: HashMap<At, usize> = HashMap::new();
    let mut lost: BTreeMap<usize, usize> = BTreeMap::new();
    let keys: HashSet<At> = (records.iter())
        .filter(|r| refused(r))
        .filter_map(at)
        .collect();
    // (and every write: one of the same body)
    let asked = |r: &Record| writes_object(r) || at(r).is_some_and(|k| keys.contains(&k));
    for i in in_order(ctx, &asked) {
        let r = &records[i];
        let Some(k) = at(r) else { continue };
        if refused(r) {
            if let Some(w) = stands.get(&k)
                && records[*w].request_bytes.get() != r.request_bytes.get()
            {
                lost.insert(i, *w);
            }
        } else if writes_object(r) {
            // (the same body under another name)
            lost.retain(|l, _| {
                let l = &records[*l];
                !(l.request_bytes.get() == r.request_bytes.get() || at(l) == Some(k))
            });
            if keys.contains(&k) {
                stands.insert(k, i);
            }
        } else if matches!(r.kind.as_str(), "GetObject" | "HeadObject") {
            // (looked at by who was refused)
            let by = function(r);
            lost.retain(|l, _| {
                at(&records[*l]) != Some(k)
                    || !(by.is_some()
                        && (callers::path(&records[*l]).iter().take(4))
                            .any(|f| f.rsplit_once(' ').map(|(_, n)| n) == by.as_deref()))
            });
        }
    }
    let keys: BTreeSet<At> = lost.keys().filter_map(|i| at(&records[*i])).collect();
    if keys.len() < ctx.at(2, 1) {
        return;
    }
    let Some(first) = keys.first() else { return };
    let bytes: u64 = (lost.keys())
        .filter_map(|i| records[*i].request_bytes.get())
        .sum();
    let ids: BTreeSet<u64> = (lost.iter())
        .flat_map(|(l, w)| [records[*w].id, records[*l].id])
        .collect();
    finding(
        ctx,
        out,
        "obs.notstored",
        &[
            ("n", keys.len().to_string()),
            ("size", human(bytes)),
            ("key", place(*first)),
            ("prefix", shared(keys.iter().copied())),
        ],
        &ids,
        &mut keys.iter().copied(),
    );
}
