use super::*;

/// Hadoop's s3a renames out of `_temporary/` (`obs.rename`).
pub(super) fn rename(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let total = ctx.total;
    // Hadoop's s3a: a rename is a copy and a delete, and FileOutputCommitter
    // commits by renaming out of _temporary/ (twice, with algorithm 1)
    let (copies, deletes) = ctx.renamed();
    if copies.len() >= ctx.at(3, 1) {
        let n = copies.len();
        let saved: Vec<u64> = copies.iter().chain(deletes).copied().collect();
        out.push(
            warn(
                p("obs.rename", &[("n", n.to_string()), ("s", plural(n))]),
                ctx.of_records(&mut saved.iter().copied()),
            )
            .weigh(saved.len(), saved.len(), total)
            .saving_of(saved),
        );
    }
}

/// s3a's directory markers (`obs.markers`).
pub(super) fn markers(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    // s3a's directory markers: empty objects named `…/`, and their deletes
    let markers: Vec<u64> = records
        .iter()
        .filter(|r| r.kind == "PutObject" && !r.is_error())
        .filter(|r| r.key.as_deref().is_some_and(|k| k.ends_with('/')))
        .filter(|r| r.request_bytes.get().unwrap_or(0) == 0)
        .map(|r| r.id)
        .collect();
    if markers.len() >= ctx.at(3, 1) {
        let unmarked: Vec<u64> = records
            .iter()
            .filter(|r| {
                (r.kind == "DeleteObject" && r.key.as_deref().is_some_and(|k| k.ends_with('/')))
                    // a batch of markers alone: one with data in it is sent
                    // for the data all the same
                    || (r.kind == "DeleteObjects"
                        && r.rare().request_body.as_deref().is_some_and(|b| {
                            let keys = reqlog::deleted_objects(b);
                            !keys.is_empty() && keys.iter().all(|(k, _)| k.ends_with('/'))
                        }))
            })
            .map(|r| r.id)
            .collect();
        let n = markers.len();
        let ids: Vec<u64> = markers.iter().chain(&unmarked).copied().collect();
        out.push(
            info(
                p(
                    "obs.markers",
                    &[
                        ("n", n.to_string()),
                        ("s", plural(n)),
                        ("m", unmarked.len().to_string()),
                    ],
                ),
                ctx.of_records(&mut ids.iter().copied()),
            )
            .weigh(ids.len(), unmarked.len(), total)
            .saving_of(unmarked),
        );
    }
}

/// Copies out of a `_temporary/` folder and the deletes of what they copied
/// (by id): a rename on S3, as Hadoop's FileOutputCommitter commits.
pub(super) fn renamed_from_temporary(records: &[Record]) -> (Vec<u64>, Vec<u64>) {
    use std::collections::HashSet;
    let mut sources: HashSet<(String, String)> = HashSet::new();
    let mut copies = Vec::new();
    for r in records
        .iter()
        .filter(|r| r.kind == "CopyObject" && !r.is_error())
    {
        let Some(src) = header(r, "x-amz-copy-source") else {
            continue;
        };
        let src = percent_encoding::percent_decode_str(src.split('?').next().unwrap_or(""))
            .decode_utf8_lossy()
            .into_owned();
        let src = src.trim_start_matches('/');
        let Some((bucket, key)) = src.split_once('/') else {
            continue;
        };
        if key.starts_with("_temporary/") || key.contains("/_temporary/") {
            copies.push(r.id);
            sources.insert((bucket.to_string(), key.to_string()));
        }
    }
    let deletes = records
        .iter()
        .filter(|r| r.kind == "DeleteObject")
        .filter(|r| match (&r.bucket, &r.key) {
            (Some(b), Some(k)) => sources.contains(&(b.to_string(), k.to_string())),
            _ => false,
        })
        .map(|r| r.id)
        .collect();
    (copies, deletes)
}
