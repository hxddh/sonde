use super::*;

/// A key asked for again and again while it is not there (`obs.polled`).
pub(super) fn polled(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    let place = |i: &u32| ctx.place(i);
    // a folder asked for by its name as an object is no marker waited for
    let folders: HashSet<_> = listed::folder_probes(ctx).iter().map(place).collect();
    // a key asked for again and again while it is not there: a loop polling
    // for a marker (`_SUCCESS`, `_DONE`). Backing off (a second, doubling to a minute) asks as
    // often over the same time as [`backoff_tries`] says
    let mut misses: Vec<u32> = (0..records.len() as u32)
        .filter(|i| {
            let r = &records[*i as usize];
            // a table's or a log's own file looked for is its format's way
            // (SlateDB's newest manifest, its GC boundaries): not a loop
            // the program can back off from
            is_miss(r)
                && !folders.contains(&place(i))
                && r.bucket.is_some()
                && r.key.as_deref().is_some_and(|k| part_of(k).is_none())
                // (nor a tool's, in its own store)
                && !ctx.in_store(r.id)
        })
        .collect();
    let by_time = |i: &u32| order_of(&records[*i as usize]);
    misses.sort_unstable_by(|a, b| place(a).cmp(&place(b)).then(by_time(a).cmp(&by_time(b))));
    let mut polled: Vec<(String, Vec<u64>, Vec<u64>)> = Vec::new();
    for g in misses.chunk_by(|a, b| place(a) == place(b)) {
        if g.len() < ctx.at(5, 2) {
            continue;
        }
        let (first, last) = (&records[g[0] as usize], &records[g[g.len() - 1] as usize]);
        let span = (last.time - first.time).num_milliseconds() as f64 / 1000.0;
        // a program backing off already (its waits growing) has no tries
        // to save: fixed, not less for as long as it waits
        let kept = if backs_off(g.iter().map(|i| records[*i as usize].time)) {
            g.len()
        } else {
            backoff_tries(span, g.len())
        };
        let saved: Vec<u64> = g[kept..].iter().map(|i| records[*i as usize].id).collect();
        let enough = if any {
            !saved.is_empty()
        } else {
            ctx.worth(&saved)
        };
        if let (true, (Some(b), Some(k))) = (enough, place(&g[0])) {
            let ids = g.iter().map(|i| records[*i as usize].id).collect();
            polled.push((format!("{b}/{k}"), ids, saved));
        }
    }
    drop(misses);
    polled.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    for (key, ids, saved) in polled.into_iter().take(ctx.most()) {
        let n = ids.len();
        out.push(
            info(
                p("obs.polled", &[("key", key), ("n", n.to_string())]),
                ctx.of_records(&mut ids.into_iter()),
            )
            .weigh(n, saved.len(), total)
            .saving_of(saved),
        );
    }
}

/// Whether tries at `times` (in order) back off: each wait at least 1.4
/// times the one before (doubling, give or take its jitter), the second at
/// least; once half a minute or more, as long as the one before (backing
/// off to its cap). Three tries at least: one wait says nothing of the
/// next, and a steady poll is none.
fn backs_off(times: impl Iterator<Item = chrono::DateTime<chrono::Utc>>) -> bool {
    let times: Vec<_> = times.collect();
    let waits: Vec<i64> = times
        .windows(2)
        .map(|w| (w[1] - w[0]).num_microseconds().unwrap_or(i64::MAX))
        .collect();
    let grows = |w: &[i64]| w[1].saturating_mul(10) >= w[0].saturating_mul(14);
    let capped =
        |w: &[i64]| w[0] >= 30_000_000 && w[1].saturating_mul(10) >= w[0].saturating_mul(9);
    waits.len() >= 2
        && waits[0] > 0
        && grows(&waits[..2])
        && waits.windows(2).all(|w| grows(w) || capped(w))
}
