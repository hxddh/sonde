use super::*;

/// The writes a read of a key can be written back by: a PUT, an upload in
/// parts completed onto it, a copy onto it.
fn writes_back(r: &Record) -> bool {
    matches!(
        r.kind.as_str(),
        "PutObject" | "CompleteMultipartUpload" | "CopyObject"
    )
}

/// Who wrote a request, as far as a run tells writers apart: its process's
/// SDK and version (its user agent without what changes from one request
/// to the next: the features it used, `m/U,Z,b`, and its settings,
/// `cfg/…`) and, from an imported log, who sent it. 37.0: the whole user
/// agent, so one process's PutObject (with a checksum, `m/U,Z,b`) and
/// CopyObject (`m/Z,b`) read as two writers.
fn writer(r: &Record) -> (Option<String>, Option<&str>) {
    (header(r, "user-agent").map(sdk_of), r.requester())
}

/// A user agent's SDK and version: its words but those a request adds of
/// its own (`m/…` the features it used, `cfg/…`, `ft/…`).
fn sdk_of(agent: &str) -> String {
    agent
        .split_whitespace()
        .filter(|w| !["m/", "cfg/", "ft/"].iter().any(|p| w.starts_with(p)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A key read and written back with no condition (`obs.rmw`): a warning
/// when the run shows more than one writer of a key so (a write-back sent
/// before the read it writes back was answered; a read of it at once with
/// another of it, or two reads of it each written back (two cycles
/// overlapping, as threads of one process do); writers of it of two
/// processes, as their user agents or a log's requesters say); with one
/// writer it is safe, and said as such (`obs.rmw.one`, info). A read, then
/// another, then one write, one after another, is one cycle: the first read
/// a look (is it there, which version), not a cycle of its own (37.0: a
/// warning). A PUT, an upload completed onto it and a copy onto it each
/// write it back. A cycle seen to overlap another is found however few (one
/// lost update is one too many, 42.0); the rest, three or more.
pub(super) fn rmw(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    // a key read and then written back with no condition (If-Match): a write
    // by another between the read and this one is lost
    // (one of these for each key written back, a lake's every file: kept
    // small, who read and wrote it as places in `who`, the cycles found in
    // `found` by the key's place in `keys`)
    const NONE: u64 = u64::MAX;
    const NOBODY: u32 = u32::MAX;
    const WRITERS: u8 = 2;
    const INTERLEAVED: u8 = 4;
    // (two reads, then two writes, one after another: two cycles at once,
    // unless it is written more often than read)
    const SECOND: u8 = 8;
    /// The reads of a key for each of its cycles that make them a poll.
    const POLLS: usize = 5;
    #[derive(Clone, Copy)]
    struct Key {
        /// The read of it since its last write (`NONE`), and when it ended.
        read: u64,
        read_end: i64,
        /// A read before that one, not written back: a look (is it there,
        /// which version) when one write follows them; two cycles of it
        /// (threads of one process, one user agent) when a second write
        /// writes it back. A read after a write lets it go.
        earlier: u64,
        /// Who wrote it (`writers`'s, `NOBODY`); `WRITERS`: more than one
        /// did. `INTERLEAVED`: a cycle of it overlapped another.
        writer: u32,
        /// Its whole reads.
        reads: u16,
        /// Its writes once it was read, and how many reads the last followed.
        writes: u16,
        before: u16,
        flags: u8,
    }
    const FRESH: Key = Key {
        read: NONE,
        read_end: 0,
        earlier: NONE,
        writer: NOBODY,
        reads: 0,
        writes: 0,
        before: 0,
        flags: 0,
    };
    fn at(r: &Record) -> Option<(&str, &str)> {
        Some((r.bucket.as_deref()?, r.key.as_deref()?))
    }
    let mut writers: HashMap<(Option<String>, Option<&str>), u32> = HashMap::new();
    let mut slot: HashMap<(&str, &str), u32> = HashMap::new();
    // (a cycle is of a key both read and written: looked for among those of
    // the fewer requests, so a million written once are not held)
    let reads = |r: &Record| r.kind == "GetObject" && header(r, "range").is_none();
    let written = |r: &Record| writes_back(r);
    let count = |of: &dyn Fn(&Record) -> bool| records.iter().filter(|r| of(r)).count();
    let (few, others): (&dyn Fn(&Record) -> bool, &dyn Fn(&Record) -> bool) =
        match count(&reads) < count(&written) {
            true => (&reads, &written),
            false => (&written, &reads),
        };
    for r in records.iter().filter(|r| few(r) && !r.is_error()) {
        if let Some(k) = at(r) {
            slot.insert(k, 0);
        }
    }
    for r in records.iter().filter(|r| others(r) && !r.is_error()) {
        if let Some(both) = at(r).and_then(|k| slot.get_mut(&k)) {
            *both = 1;
        }
    }
    slot.retain(|_, both| *both == 1);
    slot.shrink_to_fit();
    for (n, i) in slot.values_mut().enumerate() {
        *i = n as u32;
    }
    let mut keys: Vec<Key> = vec![FRESH; slot.len()];
    // (a cycle: the key's place, the read it writes back and the write)
    let mut found: Vec<(u32, u64, u64)> = Vec::new();
    if !slot.is_empty() {
        let mut sent: Vec<(&Record, u32)> = records
            .iter()
            .filter(|r| !r.is_error() && (r.kind == "GetObject" || writes_back(r)))
            .filter_map(|r| Some((r, *slot.get(&at(r)?)?)))
            .collect();
        // (read by a thread of a kind that never writes it: a look at what
        // another keeps, no cycle of its own, 51.0)
        let mut by: HashMap<u32, Option<BTreeSet<String>>> = HashMap::new();
        for (r, i) in sent.iter().filter(|(r, _)| r.kind != "GetObject") {
            let all = by.entry(*i).or_insert_with(|| Some(BTreeSet::new()));
            match (sonde_proxy::callers::thread_of(r), all.as_mut()) {
                (Some(t), Some(all)) => drop(all.insert(t)),
                _ => *all = None,
            }
        }
        sent.retain(|(r, i)| {
            r.kind != "GetObject"
                || match (by.get(i), sonde_proxy::callers::thread_of(r)) {
                    (Some(Some(all)), Some(t)) => all.contains(&t),
                    _ => true,
                }
        });
        drop(by);
        sent.sort_by_key(|(r, _)| (crate::profile::start_us(r), r.id));
        for (r, i) in sent {
            let key = &mut keys[i as usize];
            if r.kind == "GetObject" {
                if header(r, "range").is_none() {
                    key.reads = key.reads.saturating_add(1);
                    if key.read != NONE {
                        // a read at once with another of it: two cycles
                        // overlap, whoever sent them
                        if crate::profile::start_us(r) < key.read_end {
                            key.flags |= INTERLEAVED;
                        }
                        key.earlier = key.read;
                    } else {
                        // (a look before the last write: done with)
                        key.earlier = NONE;
                    }
                    key.read = r.id;
                    key.read_end = crate::profile::end_us(r);
                }
                continue;
            }
            if key.reads > 0 {
                key.writes = key.writes.saturating_add(1);
                key.before = key.reads;
            }
            let n = writers.len() as u32;
            let who = *writers.entry(writer(r)).or_insert(n);
            if key.writer == NOBODY {
                key.writer = who;
            } else if key.writer != who {
                key.flags |= WRITERS;
            }
            // (a copy's conditions on its source, `x-amz-copy-source-if-*`,
            // are not on what it writes over)
            // (the latest read is the one it writes back; an earlier one
            // written back by a second write is a second cycle at once)
            let read = if key.read != NONE {
                Some((std::mem::replace(&mut key.read, NONE), key.read_end, false))
            } else if key.earlier != NONE {
                Some((std::mem::replace(&mut key.earlier, NONE), i64::MIN, true))
            } else {
                None
            };
            // (a conditional write loses nothing, whatever cycle it ends: it
            // makes no other of the key's overlap; 37.0: two reads then a
            // write and an If-Match one read as threads, a warning)
            if let Some((got, ended, second)) = read
                && header(r, "if-match").is_none()
                && header(r, "if-none-match").is_none()
            {
                // the write sent before the read it writes back ended, or
                // a second write back of reads sent before either
                if second {
                    key.flags |= SECOND;
                } else if crate::profile::start_us(r) < ended {
                    key.flags |= INTERLEAVED;
                }
                found.push((i, got, r.id));
            }
        }
    }
    // one that saves what it holds again and again, its state read as it
    // began: its second save writes back no read (49.0: a warning)
    for key in &mut keys {
        if key.flags & SECOND != 0 && key.writes <= key.before {
            key.flags |= INTERLEAVED;
        }
    }
    // each key's cycles, together
    found.sort_unstable_by_key(|c| c.0);
    let mut names: Vec<Option<(&str, &str)>> = vec![None; keys.len()];
    if !found.is_empty() {
        for (k, i) in &slot {
            names[*i as usize] = Some(*k);
        }
    }
    drop(slot);
    let mut cycles: Vec<(String, Vec<u64>, bool)> = Vec::new();
    let few = found.len() < ctx.at(3, 1);
    for group in found.chunk_by(|a, b| a.0 == b.0) {
        let i = group[0].0 as usize;
        let Some((b, k)) = names[i] else { continue };
        if few && keys[i].flags & INTERLEAVED == 0 {
            continue;
        }
        // read time and again by one function and written by another: a
        // reader that looks for what is new beside the one that writes it,
        // no change made of what was read (46.2)
        if keys[i].reads as usize >= POLLS * group.len() {
            let of = |id: u64| {
                let r = ctx.by_id.get(&id)?;
                let place = sonde_proxy::callers::edit_place(r)?;
                Some(place.split_once(' ')?.1.to_string())
            };
            let apart = |c: &(u32, u64, u64)| of(c.1).zip(of(c.2)).is_some_and(|(a, b)| a != b);
            if group.iter().all(apart) {
                continue;
            }
        }
        let several = keys[i].flags & (INTERLEAVED | WRITERS) != 0;
        // the state one program keeps: read as it began, saved again and
        // again as it went (51.0)
        if !several && !ctx.any && keys[i].writes as usize > 2 * group.len() {
            continue;
        }
        // the one publisher of a pointer (`current`, `latest.json`) reads it
        // for what it published last: said when another writes it too (47.0)
        if !several && crate::publish::is_current(k) && !ctx.any {
            continue;
        }
        if group.iter().all(|c| claims.stale.contains(&c.2)) {
            continue;
        }
        if !several && group.iter().any(|c| claims.pieces.contains(&c.2)) {
            continue;
        }
        let ids = group.iter().flat_map(|c| [c.1, c.2]).collect();
        cycles.push((format!("{b}/{k}"), ids, several));
    }
    let n: usize = cycles.iter().map(|c| c.1.len() / 2).sum();
    if n > 0 {
        // the key with more than one writer first, then the most written back
        cycles.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(b.1.len().cmp(&a.1.len()))
                .then(a.0.cmp(&b.0))
        });
        let key = cycles[0].0.clone();
        let several = cycles[0].2;
        // (the key read and written back the most is one bucket's this
        // run and another's the next: the finding is about all of them)
        let buckets: BTreeSet<String> = cycles
            .iter()
            .filter_map(|c| c.0.split_once('/').map(|(b, _)| b.to_string()))
            .collect();
        let mut ids: Vec<u64> = cycles.into_iter().flat_map(|c| c.1).collect();
        ids.sort_unstable();
        let t = p(
            if several { "obs.rmw" } else { "obs.rmw.one" },
            &[("key", key), ("n", n.to_string()), ("s", plural(n))],
        );
        let eps = ctx.of_records(&mut ids.iter().copied());
        // a warning when another writer's change is lost, which is wrong, not
        // slow; with one writer, safe as it is
        let o = if several { warn(t, eps) } else { info(t, eps) };
        out.push(
            o.weigh(ids.len(), 0, total)
                .across(buckets.iter().map(String::as_str)),
        );
    }
}
