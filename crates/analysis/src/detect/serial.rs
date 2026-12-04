use super::*;

/// Requests one after another, each waiting for the one before (`obs.serial`).
pub(super) fn serial(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let by_id = &ctx.by_id;
    // requests one after another, each waiting for the one before: all of
    // those that could go at once, whatever another finding says of them
    // (sent at once is a change of its own, weighed on its own). Not a
    // key asked again while not there, a poll; not a conditional write, which
    // waits for what it is conditional on. One that needs one before it
    // goes after that one, at once with the others that need it
    use crate::profile::{CHAIN_CONCURRENCY, CHAIN_MIN, at_once_ms, chains};
    let lat = |r: &Record| (r.latency_us().max(0) as f64) / 1000.0;
    let (mut serial, mut wall, mut fast, mut waiting) = (0usize, 0.0, 0.0, 0.0);
    let mut chained: Vec<u64> = Vec::new();
    for c in chains(records) {
        let mut asked: std::collections::HashSet<(&str, &str)> = Default::default();
        let mut dropped = 0.0;
        let mut kept: Vec<(u32, &Record)> = Vec::new();
        for (&level, r) in c.levels.iter().zip(&c.ids).filter_map(|(l, id)| {
            let r: &Record = by_id.get(id)?;
            Some((l, r))
        }) {
            let place = (
                r.bucket.as_deref().unwrap_or(""),
                r.key.as_deref().unwrap_or(""),
            );
            let poll = r.status == Some(404) && !asked.insert(place);
            let conditional = is_write(r)
                && (header(r, "if-none-match").is_some() || header(r, "if-match").is_some());
            if poll || conditional {
                dropped += lat(r);
            } else {
                asked.insert(place);
                kept.push((level, r));
            }
        }
        // one alone at its level waits for the one before and has none
        // to go at once with (a manifest read after it was written)
        let mut at_level: std::collections::HashMap<u32, usize> = Default::default();
        for &(l, _) in &kept {
            *at_level.entry(l).or_default() += 1;
        }
        kept.retain(|&(l, r)| {
            let alone = at_level[&l] == 1;
            if alone {
                dropped += lat(r);
            }
            !alone
        });
        if kept.len() < CHAIN_MIN {
            continue;
        }
        // the same requests at once: each level after the one it needs,
        // in waves of the longest ones
        let ms: Vec<(u32, f64)> = kept.iter().map(|&(l, r)| (l, lat(r))).collect();
        serial += kept.len();
        wall += (c.end_ms - c.start_ms - dropped).max(0.0);
        // only the waiting goes: the program's own work between requests stays
        waiting += ms.iter().map(|(_, ms)| ms).sum::<f64>();
        fast += at_once_ms(ms);
        chained.extend(kept.iter().map(|(_, r)| r.id));
    }
    let saved = (waiting - fast).max(0.0);
    if serial > 0 && (saved >= 100.0 || (any && saved > 0.0)) {
        let busy = crate::profile::waiting_ms(records).max(1e-9);
        let time = sonde_fmt::duration;
        let mut o = warn(
            p(
                "obs.serial",
                &[
                    ("n", serial.to_string()),
                    ("time", time(wall)),
                    ("k", CHAIN_CONCURRENCY.to_string()),
                    ("fast", time(fast)),
                ],
            ),
            ctx.of_records(&mut chained.iter().copied()),
        );
        if saved * 4.0 < busy {
            o.level = "info";
        }
        o.impact = serial;
        // (said as time of the run once that is known: `fixes::rank_by_saving`)
        o.saves_ms = (saved * 10.0).round() / 10.0;
        // replayed at half as many at once (a smaller pool, or a store
        // slower with more in flight), its waves twice as many: the least
        o.simulated = Some(crate::depth::Range::ms(
            (waiting - 2.0 * fast).max(0.0),
            o.saves_ms,
        ));
        o.timed_ids = chained;
        out.push(o);
    }
}
