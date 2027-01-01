use super::*;

/// Whether ranged reads look for a place in an object (51.0): each within
/// half of what the one before left, so where the next one is is known from
/// the answer alone (a binary search; an index gone down).
fn a_search<'a>(all: impl Iterator<Item = &'a Record>) -> bool {
    let mut of: HashMap<(&str, &str), Vec<(i64, u64)>> = HashMap::new();
    let mut n = 0;
    for r in all {
        let Some((a, ..)) = super::ranges::absolute(r) else {
            return false;
        };
        let at = super::ranges::place_of(r);
        of.entry(at)
            .or_default()
            .push((crate::profile::start_us(r), a));
        n += 1;
    }
    let (mut back, mut on) = (0, 0);
    for at in of.values_mut() {
        at.sort_unstable();
        for w in at.windows(2) {
            match w[1].1 < w[0].1 {
                true => back += 1,
                false => on += 1,
            }
        }
    }
    // (read through in order it goes on; back a quarter of the time or more
    // is no list of ranges, which is asked for as it is sorted)
    n > 0 && back * 4 >= back + on && on > 0
}

/// Requests one after another, each waiting for the one before (`obs.serial`):
/// one finding a loop, by what sent them and what they ask.
///
/// A chain of requests one after another may be a loop over a list (each
/// key known before the one before it is answered: they could go at once)
/// or each request needing the answer before it (a pointer followed from
/// object to object, a table's metadata then its manifest list then its
/// manifests, data files then the marker that commits them): no request
/// says which. Requests of one line of code (where it is known: the caller
/// of a wrapper in another file, as [`sonde_proxy::callers::edit_place`]
/// says it) to one shape of key (`b/in/{n}.json`, what changes from one to
/// the next taken out as in an identity) are the loop; requests of another
/// line or shape in the same chain are
/// taken as each needing the one before, and never sent at once. Each loop
/// is a finding of its own (`obs.serial|b/in/{n}.json|read|job.py load`, by
/// its file and function: D-587), so fixing one reads fixed, not less.
pub(super) fn serial(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let by_id = &ctx.by_id;
    // requests one after another, each waiting for the one before: all of
    // those that could go at once, whatever another finding says of them
    // (sent at once is a change of its own, weighed on its own). Not a
    // key asked again while not there, a poll; not a conditional write, which
    // waits for what it is conditional on. One that needs one before it
    // goes after that one, at once with the others that need it
    use crate::profile::{CHAIN_CONCURRENCY, CHAIN_MIN, Wait, chains, waits_on_others};
    let lat = |r: &Record| (r.latency_us().max(0) as f64) / 1000.0;
    // each loop, as it adds up (a million requests in loops are a million
    // of these figures, not of their records): the time of each request by
    // its level, the ids, what it asks, its first request, and the time each
    // chain of it ran, first request to last
    #[derive(Default)]
    struct Loop<'r> {
        /// What its chains take at once, each chain's levels on their own
        /// (37.0: level 1 of every chain was one set of waves, as if
        /// separate calls of a function could share them).
        fast: f64,
        ids: Vec<u64>,
        waiting: f64,
        /// When each chain of it ran.
        ran: Vec<(i64, i64)>,
        first: Option<((i64, u64), &'r Record)>,
        /// delete, read, write: what it asks
        ops: [bool; 3],
        /// The rounds the longest of its chains needs: a key written
        /// again waits for its write before.
        rounds: usize,
    }
    // a HEAD `obs.headget` pairs with the GET after it goes with that
    // finding: no loop of HEADs to send at once beside it
    let paired = &ctx.headget().paired;
    let mut loops: HashMap<(Option<String>, String), Loop> = HashMap::new();
    for c in chains(records) {
        let mut asked: HashSet<(&str, &str)> = Default::default();
        let mut groups: HashMap<(Option<String>, String), Vec<(u32, u32, Wait)>> = HashMap::new();
        for ((&level, &wait), i) in c
            .levels
            .iter()
            .zip(&c.waits)
            .zip(&c.ids)
            .filter_map(|(l, id)| Some((l, by_id.place(id)?)))
        {
            let r = &records[i];
            let place = (
                r.bucket.as_deref().unwrap_or(""),
                r.key.as_deref().unwrap_or(""),
            );
            let poll = r.status == Some(404) && !asked.insert(place);
            let conditional = is_write(r)
                && (header(r, "if-none-match").is_some() || header(r, "if-match").is_some());
            // (refused for what it is: at once it is refused as well, 56.0)
            if poll
                || conditional
                || super::failed::refused(r)
                || paired.contains(&r.id)
                || claims.table.contains(&r.id)
            {
                continue;
            }
            asked.insert(place);
            groups
                .entry((sonde_proxy::callers::edit_place(r), shape(r)))
                .or_default()
                .push((level, i as u32, wait));
        }
        for (key, mut kept) in groups {
            if !ctx.any && a_search(kept.iter().map(|k| &records[k.1 as usize])) {
                continue;
            }
            // (levels others' requests alone made are none of its own)
            let deepest = kept.iter().map(|k| k.0).max().unwrap_or(0);
            if kept.iter().any(|k| k.0 != deepest)
                && waits_on_others(kept.iter().map(|k| (&records[k.1 as usize], k.2)))
            {
                kept.iter_mut().for_each(|k| k.0 = deepest);
            }
            // one alone at its level waits for the one before and has none
            // to go at once with (a manifest read after it was written)
            let mut at_level: HashMap<u32, usize> = Default::default();
            for &(l, ..) in &kept {
                *at_level.entry(l).or_default() += 1;
            }
            kept.retain(|&(l, ..)| at_level[&l] > 1);
            if kept.len() < ctx.at(CHAIN_MIN, 2) {
                continue;
            }
            // (by its place: a million in one chain are 8 MB)
            let kept = kept.iter().map(|&(l, i, _)| (l, &records[i as usize]));
            let start = kept
                .clone()
                .map(|(_, r)| crate::profile::start_us(r))
                .min()
                .unwrap_or(0);
            let end = kept
                .clone()
                .map(|(_, r)| crate::profile::end_us(r))
                .max()
                .unwrap_or(start);
            let l = loops.entry(key).or_default();
            l.ran.push((start, end));
            // this chain at once: each level after the one it needs, in
            // waves of the longest ones
            let mut levels: HashMap<u32, Vec<f64>> = HashMap::new();
            for (lv, r) in kept.clone() {
                levels.entry(lv).or_default().push(lat(r));
            }
            l.rounds = l.rounds.max(levels.len());
            l.fast += levels
                .values_mut()
                .map(|ms| {
                    ms.sort_unstable_by(|a, b| b.total_cmp(a));
                    ms.iter().step_by(CHAIN_CONCURRENCY).sum::<f64>()
                })
                .sum::<f64>();
            for (_, r) in kept {
                let ms = lat(r);
                // only the waiting goes: the program's own work between
                // requests stays
                l.waiting += ms;
                l.ids.push(r.id);
                let at = (crate::profile::start_us(r), r.id);
                if l.first.is_none_or(|(f, _)| at < f) {
                    l.first = Some((at, r));
                }
                let op = match r.method.as_str() {
                    "DELETE" => 0,
                    _ if is_write(r) => 2,
                    _ => 1,
                };
                l.ops[op] = true;
            }
        }
    }
    let busy = crate::profile::in_flight_ms(records).max(1e-9);
    // each loop with the waiting it took and what it takes at once: each
    // level after the one it needs, in waves of the longest ones
    // a loop is known by its file and function, not its line (an edit above
    // it moves it): loops of one function that ask the same of one shape of
    // key are one finding, each line's levels weighed on their own
    type Known = (Option<String>, String, [bool; 3]);
    let mut merged: HashMap<Known, (Loop, f64, f64)> = HashMap::new();
    // a loop whose requests went at once elsewhere in the run, as many as
    // it would be sent with (a pool of eight whose requests at times fall
    // one after another): sent at once already, no finding (36.0 found
    // one, its count the timing's: the verdict flipped run to run)
    let at_once = already_at_once(records, loops.keys());
    for ((place, shape), mut l) in loops {
        if at_once.contains(&(place.as_deref().map(unlined), shape.clone())) {
            continue;
        }
        let fast = l.fast;
        let waiting = l.waiting;
        let known = (place.as_deref().map(unlined), shape, l.ops);
        match merged.get_mut(&known) {
            None => {
                merged.insert(known, (l, waiting, fast));
            }
            Some((m, w, f)) => {
                *w += waiting;
                *f += fast;
                m.waiting += l.waiting;
                m.rounds = m.rounds.max(l.rounds);
                m.ran.append(&mut l.ran);
                m.ids.append(&mut l.ids);
                if let Some((at, r)) = l.first
                    && m.first.is_none_or(|(f, _)| at < f)
                {
                    m.first = Some((at, r));
                }
            }
        }
    }
    let weighed: Vec<(Option<String>, Loop, f64, f64)> = merged
        .into_iter()
        .map(|((place, _, _), (l, w, f))| (place, l, w, f))
        .collect();
    // a loop worth its own change saves 100 ms; loops that each save less
    // and together save that are each worth one, the least of them aside.
    // One the program's run before found is found down to half that
    // (`hold_only` until its identity is known: [`crate::episode::held_observations`]),
    // and one under twice it is near it: hysteresis, so a loop of the same
    // code saving 90 ms, then 110, then 95 is not found, gone, found (38.0)
    let all: f64 = weighed.iter().map(|(_, _, w, f)| (w - f).max(0.0)).sum();
    let found_at = |saved: f64, ms: f64| saved >= ms || (all >= ms && saved * 10.0 >= all);
    let mut found: Vec<(f64, Observation)> = Vec::new();
    for (place, mut l, waiting, fast) in weighed {
        let saved = (waiting - fast).max(0.0);
        let full = found_at(saved, SERIAL_MS) || (any && saved > 0.0);
        if !(full || found_at(saved, SERIAL_MS / 2.0)) {
            continue;
        }
        let Some((_, first)) = l.first else { continue };
        let n = l.ids.len();
        let mut ids = std::mem::take(&mut l.ids);
        ids.sort_unstable();
        let time = sonde_fmt::duration;
        // what the loop asks (not said: the identity tells two loops of one
        // shape of key apart by it, a write's from a read's)
        let ops: Vec<&str> = ["delete", "read", "write"]
            .into_iter()
            .zip(l.ops)
            .filter_map(|(name, asked)| asked.then_some(name))
            .collect();
        let mut args = vec![
            ("n", n.to_string()),
            ("key", literal(first)),
            ("time", time(covered(&mut l.ran))),
            ("k", CHAIN_CONCURRENCY.to_string()),
            ("fast", time(fast)),
            ("ops", ops.join("+")),
        ];
        // (not said either: the file and function tell two loops of one
        // shape and what they ask apart: identity rules 7)
        if let Some(place) = place {
            args.push(("place", place));
        }
        let mut o = warn(
            p("obs.serial", &args),
            ctx.of_records(&mut ids.iter().copied()),
        );
        if l.rounds > 1 {
            o.phrases
                .push(p("obs.serial.rounds", &[("rounds", l.rounds.to_string())]));
            o.text = crate::phrase::en(&o.phrases);
        }
        if saved * 4.0 < busy {
            o.level = "info";
        }
        o.impact = n;
        // (said as time of the run once that is known: `fixes::rank_by_saving`)
        o.saves_ms = (saved * 10.0).round() / 10.0;
        // replayed at half as many at once (a smaller pool, or a store
        // slower with more in flight), its waves twice as many: the least
        o.simulated = Some(crate::depth::Range::ms(
            (waiting - 2.0 * fast).max(0.0),
            o.saves_ms,
        ));
        o.timed_ids = ids;
        o.hold_only = !full;
        o.near_threshold = !any && !found_at(saved, 2.0 * SERIAL_MS);
        found.push((saved, o));
    }
    // the most saved first, the place in the run after
    found.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(a.1.timed_ids.first().cmp(&b.1.timed_ids.first()))
    });
    out.extend(found.into_iter().take(ctx.most()).map(|(_, o)| o));
}

/// What a loop of requests one after another must save to be a finding of
/// its own, in ms: half of it for one the program's run before had, twice
/// it for one not near it ([`Observation::near_threshold`]).
pub(crate) const SERIAL_MS: f64 = 100.0;

/// The loops (by their file and function, and shape of key) whose requests
/// the run sent [`CHAIN_CONCURRENCY`] or more at once at some point: a
/// pool's own, whatever chains its requests fell into.
fn already_at_once<'a>(
    records: &[Record],
    loops: impl Iterator<Item = &'a (Option<String>, String)>,
) -> HashSet<(Option<String>, String)> {
    use crate::profile::CHAIN_CONCURRENCY;
    let wanted: HashSet<(Option<String>, String)> = loops
        .map(|(place, shape)| (place.as_deref().map(unlined), shape.clone()))
        .collect();
    let buckets: HashSet<&str> = wanted
        .iter()
        .filter_map(|(_, shape)| shape.split('/').next())
        .collect();
    let mut spans: HashMap<(Option<String>, String), Vec<(i64, i64)>> = HashMap::new();
    // a bucket as a shape names it (`data-2024` is `data-{n}`): whether it
    // is a loop's, worked out once a bucket
    let mut of_a_loop: HashMap<&str, bool> = HashMap::new();
    for r in records {
        // (the shape of a key is worked out only in a loop's bucket)
        let b = r.bucket.as_deref().unwrap_or("");
        let wanted_here = *of_a_loop
            .entry(b)
            .or_insert_with(|| buckets.contains(crate::profile::stable(b).as_str()));
        if !wanted_here {
            continue;
        }
        let k = (
            sonde_proxy::callers::edit_place(r).as_deref().map(unlined),
            shape(r),
        );
        if wanted.contains(&k) {
            spans
                .entry(k)
                .or_default()
                .push((crate::profile::start_us(r), crate::profile::end_us(r)));
        }
    }
    spans
        .into_iter()
        .filter(|(_, s)| peak(s) >= CHAIN_CONCURRENCY)
        .map(|(k, _)| k)
        .collect()
}

/// How long `spans` (start, end, in µs) cover, in ms: chains side by side
/// (threads of a loop each) are the time of one, never more than the run's.
fn covered(spans: &mut [(i64, i64)]) -> f64 {
    spans.sort_unstable();
    let (mut sum, mut until) = (0i64, i64::MIN);
    for &mut (a, b) in spans {
        sum += (b - a.max(until)).max(0);
        until = until.max(b);
    }
    sum as f64 / 1000.0
}

/// The most of `spans` (start, end) in flight at once.
fn peak(spans: &[(i64, i64)]) -> usize {
    let mut edges: Vec<(i64, i32)> = spans
        .iter()
        .flat_map(|&(a, b)| [(a, 1), (b.max(a), -1)])
        .collect();
    // (one ending as another starts is not at once with it)
    edges.sort_unstable();
    let (mut now, mut most) = (0i32, 0i32);
    for (_, d) in edges {
        now += d;
        most = most.max(now);
    }
    most.max(0) as usize
}

/// What a request asks, as it asked it: its bucket and key, or a
/// listing's prefix. A loop is said by its first (the identity takes out
/// what changes from one to the next).
fn literal(r: &Record) -> String {
    let b = r.bucket.as_deref().unwrap_or("");
    let what = r
        .key
        .as_deref()
        .or_else(|| query(r, "prefix"))
        .unwrap_or("");
    format!("{b}/{what}")
}

/// The shape of what a request asks, as one loop asks it again and again:
/// its bucket and key (or a listing's prefix), with what changes from one
/// to the next taken out (`b/in/{n}.json`), as an identity takes it out.
pub(crate) fn shape(r: &Record) -> String {
    crate::profile::stable(&literal(r))
}

/// A place in the code as a loop's identity names it: its file and
/// function, its line taken out (`job.py:10 load` is `job.py load`); a
/// place that is no `file:line` (an imported log's requester) as it is.
pub(crate) fn unlined(place: &str) -> String {
    // the line: the first `:` and digits followed by a space or the end
    // (a file's path may have a space in it: `lib/a b.py:7 f`)
    let b = place.as_bytes();
    for (i, _) in place.match_indices(':') {
        let digits = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        let end = i + 1 + digits;
        if i > 0 && digits > 0 && (end == b.len() || b[end] == b' ') {
            return format!("{}{}", &place[..i], &place[end..]);
        }
    }
    place.to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn chains_side_by_side_took_the_time_of_one() {
        let mut spans = [(10_000, 20_000), (0, 12_000), (30_000, 31_000)];
        assert_eq!(super::covered(&mut spans), 21.0);
    }

    #[test]
    fn a_place_is_its_file_and_function() {
        assert_eq!(super::unlined("job.py:10 load"), "job.py load");
        assert_eq!(super::unlined("lib/a b.py:7 f"), "lib/a b.py f");
        assert_eq!(super::unlined("job.py:10"), "job.py");
        assert_eq!(
            super::unlined("Job.java:12 com.x.Job.run"),
            "Job.java com.x.Job.run"
        );
        let arn = "arn:aws:iam::123456789012:user/etl";
        assert_eq!(super::unlined(arn), arn);
    }
}
