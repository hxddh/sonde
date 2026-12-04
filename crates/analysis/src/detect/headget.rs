use super::*;

/// What [`scan`] finds: each HEAD and the GET after it (by id, side by
/// side), how many pairs, the folder all of them are in, and the HEADs of
/// the pairs when they are a finding (`obs.hot` counts those no more).
pub(crate) struct HeadGet {
    pub pairs: Vec<u64>,
    pub checked: usize,
    pub under: Option<String>,
    pub paired: HashSet<u64>,
}

/// HEAD, then GET of the same object, found once ([`Ctx::headget`]): before
/// `obs.hot` counts a key's HEADs, said after `obs.crawl` ([`headget`]).
pub(super) fn scan(ctx: &Ctx) -> HeadGet {
    let records = ctx.records;
    // HEAD, then GET of the same object: the GET's answer has the HEAD's.
    // Found before a key's HEADs asked again (`obs.hot`), which leaves the
    // HEADs paired here to this finding: each HEAD saved once
    let headget = {
        let mut headed: HashMap<(&str, &str), (u64, chrono::DateTime<chrono::Utc>)> =
            HashMap::new();
        let mut pairs: Vec<u64> = Vec::new();
        let mut checked = 0usize;
        let mut under: Option<String> = None;
        for r in records {
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            match r.kind.as_str() {
                "HeadObject" if !r.is_error() => {
                    headed.insert((b, k), (r.id, r.time));
                }
                // a ranged or part read after a HEAD is the usual way to read in
                // parallel (the size first): not a request too many
                "GetObject" if header(r, "range").is_some() || query(r, "partNumber").is_some() => {
                    headed.remove(&(b, k));
                }
                "GetObject" => {
                    if let Some((head, at)) = headed.remove(&(b, k))
                        && (0..=2_000).contains(&(r.time - at).num_milliseconds())
                    {
                        pairs.extend([head, r.id]);
                        checked += 1;
                        // the folder all of them are in: what the finding is about
                        under = Some(common_folder(under, &format!("{b}/{k}")));
                    }
                }
                _ => {}
            }
        }
        (pairs, checked, under)
    };
    // the HEAD of each pair, when they are a finding
    let paired: std::collections::HashSet<u64> = match headget.1 >= ctx.at(3, 1) {
        true => headget.0.iter().step_by(2).copied().collect(),
        false => Default::default(),
    };
    let (pairs, checked, under) = headget;
    HeadGet {
        pairs,
        checked,
        under,
        paired,
    }
}

/// HEAD, then GET of the same object (`obs.headget`), as [`scan`] found it.
pub(super) fn headget(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let total = ctx.total;
    // HEAD, then GET of the same object, as found before `obs.hot` counted HEADs
    let HeadGet {
        pairs,
        checked,
        under,
        ..
    } = ctx.headget();
    let checked = *checked;
    if checked >= ctx.at(3, 1) {
        out.push(
            info(
                p(
                    "obs.headget",
                    &[
                        ("n", checked.to_string()),
                        (
                            "prefix",
                            under
                                .clone()
                                .filter(|u| !u.is_empty())
                                .unwrap_or("/".into()),
                        ),
                    ],
                ),
                ctx.of_records(&mut pairs.iter().copied()),
            )
            .weigh(pairs.len(), checked, total)
            // the HEAD of each pair
            .saving_of(pairs.iter().step_by(2).copied().collect()),
        );
    }
}
