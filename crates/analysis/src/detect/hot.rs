use super::*;

/// The keys of one folder, each read again, said as one finding.
const MANY_KEYS: usize = 4;

/// The same key read again and again, the same each time (`obs.hot`, `obs.hot.head`).
pub(super) fn hot(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    // the HEADs `obs.headget` pairs with a GET are its own
    let paired = &ctx.headget().paired;
    let writes = ctx.writes();
    let place = |i: &u32| ctx.place(i);
    // (a key read under If-Match is one whose HEADs ask whether it changed)
    let held: HashSet<_> = (0..records.len() as u32)
        .filter(|i| {
            let r = &records[*i as usize];
            r.method == "GET" && r.key.is_some() && header(r, "if-match").is_some()
        })
        .map(|i| place(&i))
        .collect();
    // the same key read again and again, and the same each time: what a
    // cache would answer as the store did (counted by the records' own
    // names: only a hot key's is written out)
    // each key's reads side by side (sorted by place, in the records' order
    // within a key): no list is made of each
    let mut reads: Vec<u32> = (0..records.len() as u32)
        .filter(|i| {
            let r = &records[*i as usize];
            (r.method == "GET" || r.method == "HEAD")
                && r.bucket.is_some()
                && r.key.is_some()
                // asked whether it changed and told no (304): what a cache
                // that checks sends, not a read a cache would save
                && r.status != Some(304)
                && !(r.method == "HEAD" && !held.is_empty() && held.contains(&place(i)))
                && !claims.table.contains(&r.id)
        })
        .collect();
    // (each version named is an object of its own)
    let place = |i: &u32| (place(i), query(&records[*i as usize], "versionId"));
    reads.sort_by(|a, b| place(a).cmp(&place(b)));
    // each stretch of a key's reads between its writes on its own: a cache
    // the program keeps answers each stretch from its first read (and is
    // told of its own writes). A key is a finding when its stretches that
    // would be answered the same hold at least 10 reads and what a cache
    // saves is at least 1% of the run's requests or of its cost
    // A key read by range and asked with HEAD again and again: its HEADs
    // alone, each stretch's answered by what its first said (a HEAD paired
    // with the GET after it is `obs.headget`'s)
    let mut hot: Vec<(String, Vec<u64>, Vec<u64>, Vec<u64>, bool)> = Vec::new();
    // what each process sent, in time, once one is asked of
    let sent: OnceLock<HashMap<Sender, Vec<i64>>> = OnceLock::new();
    let sent = || sent.get_or_init(|| sent_by(records));
    for group in reads.chunk_by(|a, b| place(a) == place(b)) {
        if group.len() < ctx.at(10, 2) {
            continue;
        }
        let stretches = unchanging(records, group, writes, ctx.for_writes());
        let heads = !stretches.is_empty() && stretches.iter().all(|s| s.1);
        // (a HEAD paired with the GET after it is `obs.headget`'s, read
        // again or not: each request saved once)
        let stretches: Vec<Vec<u64>> = stretches
            .into_iter()
            .map(|(mut s, _)| {
                s.retain(|id| !paired.contains(id));
                s
            })
            .filter(|s| s.len() >= 2)
            .collect();
        // (each process keeps a copy of its own, and looks again for a
        // change: a poll, whose answer the same is what it asks)
        let stretches: Vec<Vec<u64>> = match any {
            true => stretches,
            false => (stretches.into_iter())
                .flat_map(|s| by_sender(ctx, s))
                .filter(|s| s.len() < 3 || !polls(ctx, s, &sent))
                .collect(),
        };
        let n: usize = stretches.iter().map(Vec::len).sum();
        // a cache reads each stretch once, or once a minute ([`aged`])
        let again: Vec<u64> = (stretches.iter())
            .flat_map(|s| kept_from(ctx, s).1)
            .collect();
        let enough = if any {
            !again.is_empty()
        } else {
            n >= 10 && ctx.worth(&again)
        };
        if enough {
            let (Some(b), Some(k)) = place(&group[0]).0 else {
                continue;
            };
            let firsts: Vec<u64> = (stretches.iter())
                .flat_map(|s| kept_from(ctx, s).0)
                .collect();
            hot.push((format!("{b}/{k}"), stretches.concat(), again, firsts, heads));
        }
    }
    drop(reads);
    hot.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    // many keys of one folder and shape, each read again (an array's
    // chunks, read by the row): one finding, as one change is its fix
    let mut alike: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    for (i, (k, ..)) in hot.iter().enumerate() {
        let folder = &k[..k.rfind('/').map_or(0, |at| at + 1)];
        let folder = match folder.trim_end_matches('/').rsplit_once('/') {
            // (chunks under a folder of numbers: `c/0/1`)
            Some((above, last)) if last.bytes().all(|b| b.is_ascii_digit()) => {
                format!("{above}/")
            }
            _ => folder.to_string(),
        };
        alike.entry(folder).or_default().push(i);
    }
    let mut joined: HashSet<usize> = HashSet::new();
    for (folder, of) in alike.into_iter().filter(|(_, of)| of.len() >= MANY_KEYS) {
        let part = |f: fn(&(String, Vec<u64>, Vec<u64>, Vec<u64>, bool)) -> &Vec<u64>| -> Vec<u64> {
            of.iter()
                .flat_map(|i| f(&hot[*i]).iter().copied())
                .collect()
        };
        let (ids, again, firsts) = (part(|h| &h.1), part(|h| &h.2), part(|h| &h.3));
        let n = ids.len();
        let told = told_apart(ctx, &ids, &firsts);
        out.push(told_of(
            info(
                p(
                    "obs.hot.many",
                    &[
                        ("prefix", folder),
                        ("keys", of.len().to_string()),
                        ("n", n.to_string()),
                        ("pct", share_pct(n, total).to_string()),
                    ],
                ),
                ctx.of_records(&mut ids.into_iter()),
            )
            .weigh(n, again.len(), total)
            .saving_of(again)
            .keeping(firsts),
            told,
        ));
        joined.extend(of);
    }
    // (at any threshold each key is one too: what a finding of one key
    // before is told apart from)
    let hot: Vec<_> = hot
        .into_iter()
        .enumerate()
        .filter(|(i, _)| any || !joined.contains(i))
        .map(|(_, h)| h)
        .collect();
    for (k, ids, again, firsts, heads) in hot.into_iter().take(ctx.most()) {
        let n = ids.len();
        // read, checked with HEAD, or both: each said as what it was
        let checked = ids
            .iter()
            .filter(|id| ctx.by_id.get(id).is_some_and(|r| r.method == "HEAD"))
            .count();
        let said = if heads {
            p(
                "obs.hot.head",
                &[
                    ("key", k),
                    ("n", n.to_string()),
                    ("pct", share_pct(n, total).to_string()),
                ],
            )
        } else if checked > 0 && checked < n {
            p(
                "obs.hot.mixed",
                &[
                    ("key", k),
                    ("n", n.to_string()),
                    ("reads", (n - checked).to_string()),
                    ("heads", checked.to_string()),
                    ("pct", share_pct(n, total).to_string()),
                ],
            )
        } else {
            p(
                "obs.hot",
                &[
                    ("key", k),
                    ("n", n.to_string()),
                    ("pct", share_pct(n, total).to_string()),
                ],
            )
        };
        let told = match heads {
            true => Vec::new(),
            false => told_apart(ctx, &ids, &firsts),
        };
        let since = since_when(ctx, &ids);
        let mut o = told_of(
            info(said, ctx.of_records(&mut ids.into_iter()))
                .weigh(n, again.len(), total)
                .saving_of(again)
                .keeping(firsts),
            told,
        );
        super::when::say_began(&mut o, since);
        out.push(o);
    }
}

/// How long a copy is kept that a program lives longer than: read again
/// once a minute, a change is seen within one.
const AGE_US: i64 = 60_000_000;
/// The least wait between two looks of a poll, and of one told by its
/// steady pace alone.
const POLL_US: i64 = 200_000;
const PACE_US: i64 = 1_000_000;

/// What holds a copy of its own: a process, or a log's session.
type Sender<'a> = (Option<u32>, Option<&'a str>);

fn sender(r: &Record) -> Sender<'_> {
    (sonde_proxy::callers::pid(r), r.requester())
}

fn sent_by(records: &[Record]) -> HashMap<Sender<'_>, Vec<i64>> {
    let mut of: HashMap<Sender, Vec<i64>> = HashMap::new();
    for r in records {
        of.entry(sender(r))
            .or_default()
            .push(crate::profile::start_us(r));
    }
    of.values_mut().for_each(|v| v.sort_unstable());
    of
}

/// A stretch's reads, each process's on their own, in time.
fn by_sender(ctx: &Ctx, ids: Vec<u64>) -> Vec<Vec<u64>> {
    let mut of: std::collections::BTreeMap<Sender, Vec<u64>> = Default::default();
    for id in ids {
        if let Some(r) = ctx.by_id.get(&id) {
            of.entry(sender(r)).or_default().push(id);
        }
    }
    of.into_values().collect()
}

fn starts(ctx: &Ctx, ids: &[u64]) -> Vec<i64> {
    (ids.iter())
        .filter_map(|id| ctx.by_id.get(id))
        .map(crate::profile::start_us)
        .collect()
}

/// Whether one process's reads of a key are a poll (56.0): it waits
/// between them, and sends nothing else in most of its waits, or waits the
/// same each time. Read once and kept, it would see no change.
fn polls<'a, 'b>(
    ctx: &Ctx<'a>,
    ids: &[u64],
    sent: &dyn Fn() -> &'b HashMap<Sender<'a>, Vec<i64>>,
) -> bool {
    let at = starts(ctx, ids);
    let mut waits: Vec<i64> = at.windows(2).map(|w| w[1] - w[0]).collect();
    let pairs: Vec<(i64, i64)> = at.windows(2).map(|w| (w[0], w[1])).collect();
    waits.sort_unstable();
    let Some(half) = waits
        .get(waits.len() / 2)
        .copied()
        .filter(|w| *w >= POLL_US)
    else {
        return false;
    };
    let steady = waits
        .iter()
        .filter(|w| (*w - half).abs() * 5 <= half)
        .count();
    if half >= PACE_US && steady * 10 >= waits.len() * 7 {
        return true;
    }
    // (of a log's session, what it did between is not all known: a web
    // server's reads, one a page view)
    if ctx.log {
        return false;
    }
    let Some(all) = ids
        .first()
        .and_then(|id| ctx.by_id.get(id))
        .and_then(|r| sent().get(&sender(r)))
    else {
        return false;
    };
    let idle = (pairs.iter())
        .filter(|(a, b)| all.partition_point(|t| t < b) <= all.partition_point(|t| t <= a))
        .count();
    idle * 10 >= pairs.len() * 6
}

/// Of one process's reads of a key, in time: those a cache sends, and those
/// it saves. Over more than a minute, one a minute is sent.
fn kept_from(ctx: &Ctx, ids: &[u64]) -> (Vec<u64>, Vec<u64>) {
    if ctx.any {
        let (a, b) = ids.split_at(ids.len().min(1));
        return (a.to_vec(), b.to_vec());
    }
    let (mut sends, mut saves) = (Vec::new(), Vec::new());
    let mut last = None;
    for (id, at) in ids.iter().zip(starts(ctx, ids)) {
        match last {
            Some(t) if at - t < AGE_US => saves.push(*id),
            _ => {
                last = Some(at);
                sends.push(*id);
            }
        }
    }
    (sends, saves)
}

/// What is said past the count: by how many processes, and that a copy is
/// kept for a minute, where the reads go on for longer.
fn told_apart(ctx: &Ctx, ids: &[u64], firsts: &[u64]) -> Vec<Phrase> {
    let reads = || ids.iter().filter_map(|id| ctx.by_id.get(id));
    let senders: HashSet<Sender> = reads().map(sender).collect();
    let mut out = Vec::new();
    if senders.len() > 1 {
        let n = senders.len().to_string();
        out.push(p("obs.hot.apart", &[("senders", n)]));
    }
    let at = starts(ctx, ids);
    let long = at.iter().max().zip(at.iter().min());
    let keys: HashSet<_> = reads()
        .map(|r| (r.bucket.as_deref(), r.key.as_deref()))
        .collect();
    if long.is_some_and(|(a, b)| a - b >= AGE_US) && firsts.len() > keys.len() * senders.len() {
        out.push(p("obs.hot.aged", &[]));
    }
    out
}

fn told_of(mut o: Observation, told: Vec<Phrase>) -> Observation {
    if !told.is_empty() {
        o.phrases.extend(told);
        o.text = crate::phrase::en(&o.phrases);
    }
    o
}

/// From when a log's key was read as often ([`super::when::began`]), against
/// all that its senders sent.
fn since_when(ctx: &Ctx, ids: &[u64]) -> Option<(i64, f64)> {
    use sonde_proxy::callers::role_of;
    // (fewer have no beginning: `began`)
    if ctx.any || !ctx.log || ids.len() < 20 {
        return None;
    }
    let roles: HashSet<&str> = (ids.iter())
        .filter_map(|id| ctx.by_id.get(id)?.requester().map(role_of))
        .collect();
    let all: Vec<i64> = (ctx.records.iter())
        .filter(|r| r.requester().is_some_and(|w| roles.contains(role_of(w))))
        .map(crate::profile::start_us)
        .collect();
    super::when::began(&starts(ctx, ids), &all)
}

/// The reads a write on a condition (`If-Match`) goes by, by id: asked for
/// the write, whatever was said before, so no copy would do. One a write,
/// the last before it; and of a writer that asks with HEAD just before it
/// writes, that HEAD and the GET before it, which its content was made from
/// (53.0: eight writers of one file, each with both, were said to read it
/// again, and to check it before a read that was another's). A HEAD that
/// only the GET after it can have been for is that GET's.
pub(super) fn for_writes(records: &[Record]) -> HashSet<u64> {
    fn place(r: &Record) -> Option<(&str, &str)> {
        Some((r.bucket.as_deref()?, r.key.as_deref()?))
    }
    let writes = |r: &Record| r.method != "GET" && r.method != "HEAD";
    let held = |r: &&Record| writes(r) && header(r, "if-match").is_some();
    let keys: HashSet<_> = records.iter().filter(held).filter_map(place).collect();
    let mut of: HashMap<_, Vec<&Record>> = HashMap::new();
    if !keys.is_empty() {
        for r in records.iter().filter(|r| !writes(r) || held(r)) {
            if let Some(at) = place(r).filter(|at| keys.contains(at)) {
                of.entry(at).or_default().push(r);
            }
        }
    }
    let mut found = HashSet::new();
    for all in of.values_mut() {
        all.sort_unstable_by_key(|r| order_of(r));
        let (mut gets, mut heads): (Vec<&Record>, Vec<&Record>) = Default::default();
        for r in all.iter() {
            match r.method.as_str() {
                "GET" => gets.push(r),
                "HEAD" => heads.push(r),
                _ => {
                    let before = |h: &&Record| {
                        let at = gets.partition_point(|g| order_of(g) < order_of(h));
                        at.checked_sub(1)
                    };
                    // (the GET the last HEAD came after, or the last)
                    let made_from = heads.last().and_then(before);
                    if made_from.is_some() || gets.is_empty() {
                        found.extend(heads.pop().map(|h| h.id));
                    }
                    let made_from = made_from.or(gets.len().checked_sub(1));
                    found.extend(made_from.map(|at| gets.remove(at).id));
                }
            }
        }
    }
    found
}

/// The stretches of one key's reads (`group`, by place) between its writes
/// ([`Writes`]) that a copy kept from each stretch's
/// first read would answer as the store did, each the ids of its reads, of
/// two reads or more: each read found (no miss), whole (no range or part:
/// those are the parallel reading of one object), and of one ETag where the
/// store said it. Of two in one stretch, someone else writes the key while the
/// program runs: a copy kept would be wrong, and none of its stretches is one. A miss is not kept by a cache (an exception is not cached;
/// a key polled for appears), so a stretch with one is none. A read that
/// failed otherwise (throttled, a 500) said nothing of the key: it is
/// counted in its stretch and judges nothing (a cache would not have sent
/// it). A stretch whose other reads are ranged, of one ETag and one size
/// (as their Content-Range says it), is its HEADs alone, of two or more
/// (`true` beside it): what HEAD said kept.
fn unchanging(
    records: &[Record],
    group: &[u32],
    writes: &Writes,
    asked: &HashSet<u64>,
) -> Vec<(Vec<u64>, bool)> {
    let Some(r) = group.first().map(|i| &records[*i as usize]) else {
        return Vec::new();
    };
    let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
        return Vec::new();
    };
    // the key's writes, in time order
    let (w, of_key) = writes.of_key(b, k);
    // each read's stretch: how many of the key's writes were sent before it
    let mut reads: Vec<(usize, Order, &Record)> = group
        .iter()
        .map(|i| &records[*i as usize])
        // (asked for a write: anew each time, by each writer)
        .filter(|r| !asked.contains(&r.id))
        .map(|r| {
            let at = order_of(r);
            let stretch = of_key.partition_point(|i| w[*i as usize].0 < at);
            (stretch, at, r)
        })
        .collect();
    reads.sort_by_key(|(s, at, _)| (*s, *at));
    let mut out = Vec::new();
    for stretch in reads.chunk_by(|a, b| a.0 == b.0) {
        if stretch.len() < 2 {
            continue;
        }
        // (a read that failed judges nothing)
        let answered = || {
            stretch
                .iter()
                .filter(|(_, _, r)| !crate::summary::is_failure(r))
        };
        let kept = answered().find_map(|(_, _, r)| crate::run::content_of(r));
        let other = |r: &Record| crate::run::content_of(r).is_some_and(|c| Some(c) != kept);
        if answered().any(|(_, _, r)| other(r)) {
            return Vec::new();
        }
        let same = answered().next().is_some()
            && answered().all(|(_, _, r)| {
                header(r, "range").is_none() && query(r, "partNumber").is_none() && !is_miss(r)
            });
        if same {
            out.push((stretch.iter().map(|(_, _, r)| r.id).collect(), false));
            continue;
        }
        // a key read by range (or part) and asked with HEAD again: what a
        // HEAD said (its size, its ETag) is kept as a cache keeps a read,
        // when its other reads are ranged and all of them say one object
        // (one ETag where said, one size where a Content-Range says it)
        let head = |r: &Record| r.method == "HEAD";
        let size_of = |r: &Record| crate::request::placed(r).map(|(.., size)| size);
        let size = answered().find_map(|(_, _, r)| size_of(r));
        let heads_alone = answered().any(|(_, _, r)| head(r))
            && answered().all(|(_, _, r)| {
                (head(r) || header(r, "range").is_some() || query(r, "partNumber").is_some())
                    && !is_miss(r)
                    && size_of(r).is_none_or(|s| Some(s) == size)
            });
        let heads: Vec<u64> = stretch
            .iter()
            .filter(|(_, _, r)| head(r))
            .map(|(_, _, r)| r.id)
            .collect();
        if heads_alone && heads.len() >= 2 {
            out.push((heads, true));
        }
    }
    out
}
