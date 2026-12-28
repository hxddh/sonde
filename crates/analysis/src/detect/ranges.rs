use super::*;

// reads of bytes: a range read again, objects read whole that the
// program also reads by range, a storm of small objects, prefixes
// listed one by one

pub(super) fn ok(r: &Record) -> bool {
    r.status.is_some_and(|s| (200..300).contains(&s))
}

pub(super) fn ranged(r: &Record) -> bool {
    header(r, "range").is_some()
}

/// The pause after each piece that says an object is read as it is used.
const PLAYED_US: i64 = 20_000;

/// The GETs of objects answered, each with its place in `records`.
pub(super) fn gets(records: &[Record]) -> impl Iterator<Item = (usize, &Record)> {
    records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == "GetObject" && ok(r) && r.bucket.is_some() && r.key.is_some())
}

pub(super) fn place_of(r: &Record) -> (&str, &str) {
    (
        r.bucket.as_deref().unwrap_or(""),
        r.key.as_deref().unwrap_or(""),
    )
}

/// The same range of an object read again (`obs.rangeagain`): claims its reads for [`near`].
pub(super) fn again(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    let writes = ctx.writes();
    // the same range of the same object read again with nothing written
    // to it between: a Parquet footer read by each query, an index read
    // by each lookup. The same bytes, however they were asked: a footer
    // found by its suffix (`bytes=-8`) and read again by its offsets
    let mut ranges: Vec<(&str, &str, Option<&str>, Asked, u32)> = gets(records)
        .filter(|(_, r)| !claims.table.contains(&r.id))
        .filter_map(|(i, r)| {
            let (b, k) = place_of(r);
            Some((b, k, query(r, "versionId"), asked(r)?, i as u32))
        })
        .collect();
    ranges.sort_unstable();
    let (mut again, mut firsts) = (Vec::new(), Vec::new());
    let (mut again_bytes, mut objects) = (0u64, 0usize);
    let mut under: Option<String> = None;
    let mut again_in: Vec<&str> = Vec::new();
    for object in ranges.chunk_by(|a, b| (a.0, a.1, a.2) == (b.0, b.1, b.2)) {
        // someone else writes it while the program runs: two contents read
        // with none of the program's writes between, and bytes kept would be
        // the old ones
        let mut in_time: Vec<&Record> = (object.iter().map(|o| &records[o.4 as usize])).collect();
        in_time.sort_by_key(|r| order_of(r));
        let changed = |a: &Record, b: &Record| {
            let (x, y) = (crate::run::content_of(a), crate::run::content_of(b));
            x.is_some() && y.is_some() && x != y
        };
        if in_time.windows(2).any(|w| {
            changed(w[0], w[1])
                && !writes.key_written_between(
                    object[0].0,
                    object[0].1,
                    order_of(w[0]),
                    order_of(w[1]),
                )
        }) {
            continue;
        }
        let mut read_again = false;
        let (before, kept_before, bytes_before) = (again.len(), firsts.len(), again_bytes);
        for range in object.chunk_by(|a, b| a.3 == b.3) {
            let mut first: Option<&Record> = None;
            // (the first of each stretch is kept only when it is read
            // again: a range read once is no other finding's to keep)
            let (from, again_from) = (firsts.len(), again.len());
            for (b, k, _, _, i) in range {
                let r = &records[*i as usize];
                let other = changed;
                let changed = first.is_some_and(|f| {
                    writes.key_written_between(b, k, order_of(f), order_of(r)) || other(f, r)
                });
                match first {
                    Some(_) if !changed => {
                        again.push(r.id);
                        again_bytes += r.response_bytes.get().unwrap_or(0);
                        read_again = true;
                    }
                    _ => {
                        first = Some(r);
                        firsts.push(r.id);
                    }
                }
            }
            if again.len() == again_from {
                firsts.truncate(from);
            }
        }
        // a table file's footer looked at twice by one scan (its schema, then
        // its groups): the reader's own way, nothing its program keeps (47.0)
        let one_scan = again.len() == before + 1
            && !any
            && [".parquet", ".orc"]
                .iter()
                .any(|x| object[0].1.ends_with(x))
            && in_time.len() > 1
            && (in_time[in_time.len() - 1].time - in_time[0].time).num_milliseconds() <= IDLE;
        if one_scan {
            again.truncate(before);
            firsts.truncate(kept_before);
            again_bytes = bytes_before;
            continue;
        }
        if read_again {
            objects += 1;
            under = Some(common_folder(
                under,
                &format!("{}/{}", object[0].0, object[0].1),
            ));
            again_in.push(object[0].0);
        }
    }
    let found = if any {
        !again.is_empty()
    } else {
        again.len() >= 10 && ctx.worth(&again)
    };
    // what it claims, no other finding of ranges claims too: the reads
    // it saves, and the first of each range it keeps in their place
    let claimed = &mut claims.ranges;
    if found {
        again.sort_unstable();
        claimed.extend(again.iter().chain(&firsts).copied());
        let n = again.len();
        let mut o = info(
            p(
                "obs.rangeagain",
                &[
                    ("n", n.to_string()),
                    ("m", objects.to_string()),
                    ("os", plural(objects)),
                    ("size", human(again_bytes)),
                    (
                        "prefix",
                        under.filter(|u| !u.is_empty()).unwrap_or("/".into()),
                    ),
                ],
            ),
            ctx.of_records(&mut again.iter().copied()),
        )
        .weigh(n, n, total)
        .saving_of(again)
        .keeping(firsts)
        .across(again_in);
        o.saves_bytes = again_bytes;
        out.push(o);
    }
    drop(ranges);
}

/// Objects read whole and by range both (`obs.wholeread`).
pub(super) fn whole(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let writes = ctx.writes();
    // objects read whole and by range both: the program reads only parts
    // of them elsewhere, so a whole read fetches what it does not use
    // (each read whole saves what it read past the ranges read of it,
    // of the same object: nothing written to it between)
    let mut by_range: HashMap<(&str, &str), Vec<(Order, &str, u64)>> = HashMap::new();
    for (_, r) in gets(records).filter(|(_, r)| ranged(r)) {
        by_range.entry(place_of(r)).or_default().push((
            order_of(r),
            header(r, "range").unwrap_or(""),
            r.response_bytes.get().unwrap_or(0),
        ));
    }
    // a key's writes, in time order
    let writes_of = |b: &str, k: &str| -> Vec<Order> {
        let (w, at) = writes.of_key(b, k);
        at.iter().map(|i| w[*i as usize].0).collect()
    };
    let (mut whole, mut whole_bytes, mut saved_bytes) = (Vec::new(), 0u64, 0u64);
    let mut whole_objects: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut under: Option<String> = None;
    for (_, r) in gets(records).filter(|(_, r)| !ranged(r) && query(r, "partNumber").is_none()) {
        let bytes = r.response_bytes.get().unwrap_or(0);
        let Some(read) = by_range.get(&place_of(r)).filter(|_| bytes >= WHOLE_READ) else {
            continue;
        };
        let (b, k) = place_of(r);
        let changed = writes_of(b, k);
        let at = order_of(r);
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let parts: u64 = read
            .iter()
            .filter(|(when, _, _)| {
                let (from, to) = (at.min(*when), at.max(*when));
                let i = changed.partition_point(|w| *w <= from);
                changed.get(i).is_none_or(|w| *w >= to)
            })
            .filter(|(_, range, _)| seen.insert(range))
            .map(|(_, _, n)| n)
            .sum();
        if seen.is_empty() || bytes <= parts {
            continue;
        }
        whole.push(r.id);
        whole_bytes += bytes;
        saved_bytes += bytes - parts;
        if whole_objects.insert((b, k)) {
            under = Some(common_folder(under, &format!("{b}/{k}")));
        }
    }
    drop(by_range);
    let bytes_out: u64 = records
        .iter()
        .map(|r| r.response_bytes.get().unwrap_or(0))
        .sum();
    let found = if any {
        saved_bytes > 0
    } else {
        saved_bytes >= 16 * WHOLE_READ && saved_bytes * 10 >= bytes_out
    };
    if found {
        let mut o = info(
            p(
                "obs.wholeread",
                &[
                    ("n", whole.len().to_string()),
                    ("m", whole_objects.len().to_string()),
                    ("os", plural(whole_objects.len())),
                    ("size", human(whole_bytes)),
                    (
                        "prefix",
                        under.filter(|u| !u.is_empty()).unwrap_or("/".into()),
                    ),
                ],
            ),
            ctx.of_records(&mut whole.iter().copied()),
        )
        .across(whole_objects.iter().map(|(b, _)| *b));
        o.impact = whole.len();
        o.saves_bytes = saved_bytes;
        let s = p(
            "obs.savesBytes",
            &[
                ("size", human(saved_bytes)),
                (
                    "pct",
                    share_pct(saved_bytes as usize, bytes_out as usize).to_string(),
                ),
            ],
        );
        o.saving_text = Some(s.en());
        o.saving = Some(s);
        out.push(o);
    }
}

/// Small ranges of one object read near one another (`obs.nearranges`), but those [`again`] claimed.
pub(super) fn near(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    let by_id = &ctx.by_id;
    // what `obs.rangeagain` claimed (read again) is its own
    let claimed = std::mem::take(&mut claims.ranges);
    // small ranges of one object read near one another, a request each:
    // a reader that coalesces them (object_store's `get_ranges`) reads
    // them in one. An object's reads that follow one another (each
    // within [`IDLE`] of the one before: one pass over it), by where
    // they are in it, a group while the next begins within [`NEAR`] of
    // the last and all of it within [`COALESCED`], of [`NEAR_GROUP`]
    // reads or more that skip no more bytes than they read (a Parquet
    // file's columns read far apart, the rest pruned, are no group). A
    // range read again is `obs.rangeagain`'s, never counted here too
    type Near<'a> = (&'a str, &'a str, Option<u64>, usize, u64, u64, u64);
    let mut near: Vec<Near> = gets(records)
        .filter(|(_, r)| ranged(r) && !claimed.contains(&r.id))
        .filter_map(|(_, r)| {
            let (a, b, size) = absolute(r)?;
            let (bucket, key) = place_of(r);
            (b - a < NEAR).then_some((bucket, key, size, 0, a, b, r.id))
        })
        .collect();
    // each object's passes, numbered in time
    near.sort_unstable_by_key(|x| (x.0, x.1, x.2, by_id.get(&x.6).map(order_of)));
    for object in near.chunk_by_mut(|x, y| (x.0, x.1, x.2) == (y.0, y.1, y.2)) {
        let mut pass = 0;
        let mut last: Option<DateTime<Utc>> = None;
        for x in object.iter_mut() {
            let Some(r) = by_id.get(&x.6) else { continue };
            if last.is_some_and(|t| (r.time - t).num_milliseconds() > IDLE) {
                pass += 1;
            }
            last = Some(last.map_or(end_of(r), |t| t.max(end_of(r))));
            x.3 = pass;
        }
    }
    near.sort_unstable();
    let (mut near_ids, mut near_saved, mut near_kept) = (Vec::new(), Vec::new(), Vec::new());
    let (mut near_bytes, mut near_gap, mut near_twice) = (0u64, 0u64, 0u64);
    let mut near_objects: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut under: Option<String> = None;
    for object in near.chunk_by(|x, y| (x.0, x.1, x.2, x.3) == (y.0, y.1, y.2, y.3)) {
        let mut from = 0;
        while from < object.len() {
            let (start, mut end) = (object[from].4, object[from].5);
            // the bytes the group reads (each once)
            let mut read = end - start + 1;
            let mut to = from + 1;
            while let Some(&(.., a, b, _)) = object.get(to) {
                let far = a > end.saturating_add(1).saturating_add(NEAR);
                if far || b.max(end) - start >= COALESCED {
                    break;
                }
                if b > end {
                    read += b - a.max(end + 1) + 1;
                    end = b;
                }
                to += 1;
            }
            let group = &object[from..to];
            from = to;
            let skipped = (end - start + 1) - read;
            if group.len() < ctx.at(NEAR_GROUP, 2) || skipped > read {
                continue;
            }
            let mut ids: Vec<u64> = group.iter().map(|x| x.6).collect();
            // one object downloaded in pieces side by side, several at once:
            // what a transfer manager does, and quicker than one request
            let pieces = skipped == 0 && group.iter().all(|x| x.5 - x.4 + 1 >= PIECE || x.5 == end);
            if pieces && at_once(ids.iter().filter_map(|id| by_id.get(id))) >= 3 {
                continue;
            }
            // read through piece by piece with pauses between, as it is
            // used (a sound played, 51.0): the rest may never be asked for
            let used = || {
                let mut at: Vec<(i64, i64)> = (ids.iter())
                    .filter_map(|id| by_id.get(id))
                    .map(|r| (crate::profile::start_us(r), crate::profile::end_us(r)))
                    .collect();
                at.sort_unstable();
                let Some(&(first, mut until)) = at.first() else {
                    return false;
                };
                let mut still = 0;
                for (start, end) in &at[1..] {
                    still += (start - until).max(0);
                    until = until.max(*end);
                }
                still * 2 >= until - first && still >= PLAYED_US * (at.len() as i64 - 1)
            };
            if !any && skipped == 0 && pieces && used() {
                continue;
            }
            ids.sort_unstable();
            // one request in their place: the first sent
            near_kept.push(ids[0]);
            near_saved.extend_from_slice(&ids[1..]);
            let got = ids
                .iter()
                .filter_map(|id| by_id.get(id))
                .map(|r| r.response_bytes.get().unwrap_or(0))
                .sum::<u64>();
            near_bytes += got;
            near_gap += skipped;
            // one request reads the group's span once: ranges that overlap
            // read their shared bytes once (41.0: none said saved)
            near_twice += got.saturating_sub(end - start + 1);
            near_ids.extend(ids);
            let (b, k) = (group[0].0, group[0].1);
            if near_objects.insert((b, k)) {
                under = Some(common_folder(under, &format!("{b}/{k}")));
            }
        }
    }
    drop(near);
    let found = if any {
        !near_saved.is_empty()
    } else {
        near_ids.len() >= NEAR_READS && ctx.worth(&near_saved)
    };
    if found {
        near_ids.sort_unstable();
        near_saved.sort_unstable();
        near_kept.sort_unstable();
        let n = near_ids.len();
        let groups = near_kept.len();
        out.push(
            info(
                p(
                    "obs.nearranges",
                    &[
                        ("n", n.to_string()),
                        ("m", near_objects.len().to_string()),
                        ("os", plural(near_objects.len())),
                        ("g", groups.to_string()),
                        ("size", human(near_bytes)),
                        ("gap", human(near_gap)),
                        (
                            "prefix",
                            under.filter(|u| !u.is_empty()).unwrap_or("/".into()),
                        ),
                    ],
                ),
                ctx.of_records(&mut near_ids.iter().copied()),
            )
            .weigh(n, near_saved.len(), total)
            .saving_of(near_saved)
            .keeping(near_kept)
            // the same bytes are read, and those between them, in
            // fewer requests: their round trips are saved, not bytes
            .keeping_bytes()
            .across(near_objects.iter().map(|(b, _)| *b)),
        );
        if let Some(o) = out.last_mut() {
            o.saves_bytes = near_twice;
        }
    }
}

/// A piece of a download split on purpose, at least (47.0).
const PIECE: u64 = 256 << 10;

/// How many of these requests were under way at once, at most.
fn at_once<'a>(of: impl Iterator<Item = &'a Record>) -> usize {
    let mut edges: Vec<(i64, i32)> = of
        .flat_map(|r| {
            [
                (crate::profile::start_us(r), 1),
                (crate::profile::end_us(r), -1),
            ]
        })
        .collect();
    edges.sort_unstable();
    let mut now = 0;
    edges
        .into_iter()
        .map(|(_, d)| {
            now += d;
            now.max(0) as usize
        })
        .max()
        .unwrap_or(0)
}

/// What a ranged read asked for: its bytes as its answer placed them
/// (first, last, the object's size), else its `Range` as it was written.
/// The same bytes are one range however they were asked (`bytes=-8` and
/// `bytes=92-99` of 100 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Asked<'a> {
    Bytes(u64, u64, u64),
    Said(&'a str),
}

fn asked(r: &Record) -> Option<Asked<'_>> {
    match crate::request::placed(r) {
        Some((a, b, size)) => Some(Asked::Bytes(a, b, size)),
        None => header(r, "range").map(Asked::Said),
    }
}

/// A ranged read's first and last byte, and its object's size when its
/// answer said it: as its answer placed them, else as its `Range` named
/// both (`bytes=a-b`; a suffix or an open end places nothing).
pub(super) fn absolute(r: &Record) -> Option<(u64, u64, Option<u64>)> {
    if let Some((a, b, size)) = crate::request::placed(r) {
        return Some((a, b, Some(size)));
    }
    let (a, b) = header(r, "range")?
        .trim()
        .strip_prefix("bytes=")?
        .split_once('-')?;
    let (a, b): (u64, u64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a <= b).then_some((a, b, None))
}
