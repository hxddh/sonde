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
