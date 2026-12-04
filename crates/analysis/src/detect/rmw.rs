use super::*;

/// A key read and written back with no condition (`obs.rmw`).
pub(super) fn rmw(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    // a key read and then written back with no condition (If-Match): a write
    // by another between the read and this one is lost
    // each key written: the read of it since its last write, and the
    // cycles found, the records taken as they were sent
    type Cycles = (Option<u64>, Vec<u64>);
    let mut of_key: HashMap<(&str, &str), Cycles> = records
        .iter()
        .filter(|r| r.kind == "PutObject" && !r.is_error())
        .filter_map(|r| {
            Some((
                (r.bucket.as_deref()?, r.key.as_deref()?),
                (None, Vec::new()),
            ))
        })
        .collect();
    if !of_key.is_empty() {
        for r in records.iter().filter(|r| !r.is_error()) {
            let get = r.kind == "GetObject";
            if !get && r.kind != "PutObject" {
                continue;
            }
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            let Some((read, ids)) = of_key.get_mut(&(b, k)) else {
                continue;
            };
            if get {
                if header(r, "range").is_none() {
                    *read = Some(r.id);
                }
            } else if let Some(got) = read.take()
                && header(r, "if-match").is_none()
                && header(r, "if-none-match").is_none()
            {
                ids.extend([got, r.id]);
            }
        }
    }
    let mut cycles: Vec<(String, Vec<u64>)> = of_key
        .into_iter()
        .filter(|(_, (_, ids))| !ids.is_empty())
        .map(|((b, k), (_, ids))| (format!("{b}/{k}"), ids))
        .collect();
    let n: usize = cycles.iter().map(|c| c.1.len() / 2).sum();
    if n >= ctx.at(3, 1) {
        cycles.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
        let key = cycles[0].0.clone();
        // (the key read and written back the most is one bucket's this
        // run and another's the next: the finding is about all of them)
        let buckets: BTreeSet<String> = cycles
            .iter()
            .filter_map(|c| c.0.split_once('/').map(|(b, _)| b.to_string()))
            .collect();
        let mut ids: Vec<u64> = cycles.into_iter().flat_map(|c| c.1).collect();
        ids.sort_unstable();
        // a warning: another writer's change is lost, which is wrong, not slow
        out.push(
            warn(
                p(
                    "obs.rmw",
                    &[("key", key), ("n", n.to_string()), ("s", plural(n))],
                ),
                ctx.of_records(&mut ids.iter().copied()),
            )
            .weigh(ids.len(), 0, total)
            .across(buckets.iter().map(String::as_str)),
        );
    }
}
