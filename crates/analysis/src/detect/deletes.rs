use super::*;

/// Objects deleted one request each (`obs.deletes`), but a rename's.
pub(super) fn deletes(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    // objects deleted one request each: DeleteObjects takes up to 1,000 in
    // one (a commit's renames and markers' deletes are their own findings)
    let (_, deletes) = ctx.renamed();
    let renamed: std::collections::HashSet<u64> = deletes.iter().copied().collect();
    // (an input taken away once its own output is there, each in its turn:
    // left for a batch at the end, a stop before it would do them all again)
    if in_turn(records) {
        return;
    }
    let mut by_bucket: HashMap<&str, Vec<u64>> = HashMap::new();
    let mut under: Option<String> = None;
    for r in records
        .iter()
        .filter(|r| r.kind == "DeleteObject" && !crate::summary::is_failure(r))
    {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        // (on a condition, which a batch does not take: a lock let go)
        let conditional = r
            .request_headers()
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("if-match"));
        if k.ends_with('/') || renamed.contains(&r.id) || conditional {
            continue;
        }
        by_bucket.entry(b).or_default().push(r.id);
        under = Some(common_folder(under, &format!("{b}/{k}")));
    }
    let n: usize = by_bucket.values().map(Vec::len).sum();
    let mut ids: Vec<u64> = Vec::with_capacity(n);
    let mut saved: Vec<u64> = Vec::new();
    for of_bucket in by_bucket.values() {
        ids.extend_from_slice(of_bucket);
        saved.extend_from_slice(&of_bucket[of_bucket.len().div_ceil(1000)..]);
    }
    ids.sort_unstable();
    saved.sort_unstable();
    let found = if any {
        !saved.is_empty()
    } else {
        n >= 20 && ctx.worth(&saved)
    };
    if found {
        out.push(
            info(
                p(
                    "obs.deletes",
                    &[
                        ("n", n.to_string()),
                        (
                            "prefix",
                            under.filter(|u| !u.is_empty()).unwrap_or("/".into()),
                        ),
                    ],
                ),
                ctx.of_records(&mut ids.iter().copied()),
            )
            .weigh(n, saved.len(), total)
            .saving_of(saved)
            .across(by_bucket.keys().copied()),
        );
    }
}

/// Whether the objects deleted one request each are inputs, each read and
/// then something written before its own delete: as many writes between the
/// first delete and the last as there are deletes, near enough.
fn in_turn(records: &[Record]) -> bool {
    let mut read: HashMap<(&str, &str), i64> = HashMap::new();
    let mut wrote: Vec<i64> = Vec::new();
    let mut gone: Vec<(i64, (&str, &str))> = Vec::new();
    for r in records.iter().filter(|r| !r.is_error()) {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        match r.kind.as_str() {
            "DeleteObject" => gone.push((crate::profile::start_us(r), (b, k))),
            "GetObject" => {}
            _ if crate::publish::writes_object(r) => wrote.push(crate::profile::end_us(r)),
            _ => {}
        }
    }
    let keys: HashSet<(&str, &str)> = gone.iter().map(|(_, at)| *at).collect();
    for r in records
        .iter()
        .filter(|r| r.kind == "GetObject" && !r.is_error())
    {
        if let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref())
            && keys.contains(&(b, k))
        {
            read.insert((b, k), crate::profile::end_us(r));
        }
    }
    wrote.sort_unstable();
    // a write between the read of it and its delete, and one for each
    let own = gone.iter().filter(|(at, key)| {
        read.get(key).is_some_and(|from| {
            let after = wrote.partition_point(|w| w <= from);
            wrote.get(after).is_some_and(|w| w <= at)
        })
    });
    let (Some(first), Some(last)) = (
        gone.iter().map(|(at, _)| *at).min(),
        gone.iter().map(|(at, _)| *at).max(),
    ) else {
        return false;
    };
    let between = wrote.partition_point(|w| *w <= last) - wrote.partition_point(|w| *w < first);
    own.count() * 10 >= gone.len() * 9 && between * 10 >= gone.len() * 8
}
