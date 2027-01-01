use super::*;

/// Throttled requests (`obs.throttled`, `obs.throttled.rate`).
pub(super) fn throttled(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    // throttled (the store's own: a 503 sonde answered in its place asks
    // for nothing)
    let is_throttle = |r: &Record| matches!(r.status, Some(503) | Some(429)) && !sondes_fault(r);
    let throttled: Vec<&Record> = records.iter().filter(|r| is_throttle(r)).collect();
    if !throttled.is_empty() {
        let n = throttled.len();
        // S3 refuses a prefix's requests past a rate, not past a number in
        // flight: the rate they came at, each against requests of its own
        // kind at its own prefix (their median, from a few throttles on)
        let phrase = match crate::depth::throttles_rate(records, &is_throttle) {
            Some(rate) => p(
                "obs.throttled",
                &[
                    ("n", n.to_string()),
                    ("s", plural(n)),
                    ("rate", sonde_fmt::count(rate as u64)),
                    ("rs", plural(rate)),
                ],
            ),
            None => p(
                "obs.throttled.rate",
                &[("n", n.to_string()), ("s", plural(n))],
            ),
        };
        // a warning when it cost the program a request (one it gave up on),
        // or when the retries alone are as many more requests as a check's
        // baseline lets a run grow by ([`THROTTLED_SHARE`]); throttles
        // retried away below that are the store pacing a burst: a note
        let gave_up = crate::signals::gave_up(records);
        let lost = records
            .iter()
            .zip(&gave_up)
            .any(|(r, &g)| g && is_throttle(r));
        let ids = ctx.of_records(&mut throttled.iter().map(|r| r.id));
        let o = if lost || n as f64 >= THROTTLED_SHARE * total as f64 {
            warn(phrase, ids)
        } else {
            info(phrase, ids)
        };
        out.push(in_a_log(ctx, &throttled, o.weigh(n, 0, total)));
    }
}

/// A log's throttling with when it was, and whose and where most of it was
/// (56.0: a log of four bursts at one job's folder said only how many).
fn in_a_log(ctx: &Ctx, throttled: &[&Record], mut o: Observation) -> Observation {
    if !super::when::of_a_log(ctx.records) || throttled.len() < 10 {
        return o;
    }
    let mut of: HashMap<Option<String>, Vec<&Record>> = HashMap::new();
    for r in throttled {
        of.entry(sonde_proxy::callers::caller(r))
            .or_default()
            .push(r);
    }
    let Some((Some(who), rs)) = of.into_iter().max_by_key(|(k, v)| (v.len(), k.clone())) else {
        return o;
    };
    if rs.len() * 10 < throttled.len() * 7 {
        return o;
    }
    let places = rs.iter().filter_map(|r| super::said::at(r));
    let mut args = vec![
        ("m", rs.len().to_string()),
        ("who", sonde_proxy::callers::named(&who).to_string()),
        ("prefix", super::said::shared(places)),
    ];
    let mut times: Vec<i64> = rs.iter().map(|r| crate::profile::start_us(r)).collect();
    times.sort_unstable();
    args.push(("from", super::when::clock(times[0])));
    args.push(("to", super::when::clock(times[times.len() - 1])));
    o.phrases.push(p("obs.throttled.when", &args));
    o.text = crate::phrase::en(&o.phrases);
    o
}

/// A prefix near what S3 serves one prefix a second (`obs.prefixrate.*`).
pub(super) fn prefixrate(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    // a prefix near what S3 serves one prefix a second
    use crate::profile::{
        READS_PER_PREFIX, WRITES_PER_PREFIX, is_read, peak_second, prefix_named, prefix_parts,
    };
    let mut per: HashMap<(&str, &str), (Vec<i64>, Vec<i64>, Vec<u64>, usize)> = HashMap::new();
    for r in records {
        let e = per.entry(prefix_parts(r)).or_default();
        if is_read(r) {
            e.0.push(r.time.timestamp_micros());
        } else {
            e.1.push(r.time.timestamp_micros());
        }
        e.2.push(r.id);
        e.3 += (matches!(r.status, Some(503) | Some(429)) && !sondes_fault(r)) as usize;
    }
    let mut hot: Vec<(String, usize, usize, bool, Vec<u64>, usize)> = Vec::new();
    for (prefix, (mut reads, mut writes, ids, throttled)) in per {
        reads.sort_unstable();
        writes.sort_unstable();
        let (pr, pw) = (peak_second(&reads), peak_second(&writes));
        // the nearer of the two to its limit
        let (n, limit, read) = if pr * WRITES_PER_PREFIX >= pw * READS_PER_PREFIX {
            (pr, READS_PER_PREFIX, true)
        } else {
            (pw, WRITES_PER_PREFIX, false)
        };
        // near the limit (four fifths of it), or past half of it and
        // throttled already: half of it alone is no finding (18.0);
        // traced at any threshold, any rate at all
        if n * 5 >= limit * 4 || (n * 2 >= limit && throttled > 0) || (any && n > 0) {
            let prefix = prefix_named(prefix.0, prefix.1);
            hot.push((prefix, n, limit, read, ids, throttled));
        }
    }
    // nearest its limit first: n/limit, compared without dividing
    hot.sort_by(|a, b| (b.1 * a.2).cmp(&(a.1 * b.2)).then(a.0.cmp(&b.0)));
    for (prefix, n, limit, read, ids, _) in hot.into_iter().take(ctx.most()) {
        let pct = n * 100 / limit;
        let phrase = p(
            if read {
                "obs.prefixrate.reads"
            } else {
                "obs.prefixrate.writes"
            },
            &[
                ("prefix", prefix),
                ("n", n.to_string()),
                ("pct", pct.to_string()),
                ("limit", sonde_fmt::count(limit as u64)),
            ],
        );
        let impact = ids.len();
        out.push(warn(phrase, ctx.of_records(&mut ids.into_iter())).weigh(impact, 0, total));
    }
}
