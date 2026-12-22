use super::*;

/// The same prefix listed again and again (`obs.listed`).
pub(super) fn listed(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    let writes = ctx.writes();
    // the same prefix listed again and again, with nothing written under it
    // in between: a listing kept from the first would answer the same (one
    // written between is the program looking for what changed; one not
    // answered, retried, is no listing to keep)
    // One listing is its whole question: with a delimiter, or a page of one
    // key, it is another
    type Asks<'a> = (&'a str, &'a str, u64);
    let mut lists: HashMap<Asks, Vec<&Record>> = HashMap::new();
    for r in records.iter().filter(|r| {
        // a later page (ListObjectsV2's token, ListObjects' marker) is the
        // same listing going on
        r.kind.starts_with("ListObjects") && !r.is_error() && !later_page(r)
    }) {
        lists
            .entry((
                r.bucket.as_deref().unwrap_or(""),
                query(r, "prefix").unwrap_or(""),
                rest_of(r),
            ))
            .or_default()
            .push(r);
    }
    let lists: Vec<(Asks, Vec<&Record>)> = lists
        .into_iter()
        .filter(|(_, rs)| rs.len() >= ctx.at(5, 2) && !answers_differ(rs))
        .collect();
    // each prefix asked once of the run's writes: written under it between
    // its first listing and its last ([`Writes::under_written_between`])
    let asked: Vec<(&str, &str, Order, Order)> = lists
        .iter()
        .map(|((b, prefix, ..), rs)| {
            let first = rs.iter().map(|r| order_of(r)).min();
            let last = rs.iter().map(|r| order_of(r)).max();
            (
                *b,
                *prefix,
                first.unwrap_or_default(),
                last.unwrap_or_default(),
            )
        })
        .collect();
    let written = writes.under_written_between(&asked);
    let mut repeated: Vec<(String, Vec<u64>)> = lists
        .into_iter()
        .zip(written)
        .filter(|(_, written)| !written)
        .map(|(((b, prefix, ..), rs), _)| {
            (format!("{b}/{prefix}"), rs.iter().map(|r| r.id).collect())
        })
        .collect();
    repeated.sort_by(|a, b| {
        b.1.len()
            .cmp(&a.1.len())
            .then_with(|| (&a.0, a.1.first()).cmp(&(&b.0, b.1.first())))
    });
    for (prefix_name, ids) in repeated.into_iter().take(ctx.most()) {
        let n = ids.len();
        let again = ids[1..].to_vec();
        out.push(
            info(
                p(
                    "obs.listed",
                    &[("prefix", prefix_name), ("n", n.to_string())],
                ),
                ctx.of_records(&mut ids.into_iter()),
            )
            .weigh(n, n - 1, total)
            .saving_of(again),
        );
    }
}

/// What a listing asks beside its prefix (which listing, its delimiter, its
/// page), as a number: every listing of a run holds one while it is grouped.
fn rest_of(r: &Record) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut rest: Vec<(&str, &str)> = r
        .query()
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .filter(|(k, _)| !matches!(*k, "prefix" | "list-type" | "x-id"))
        .collect();
    rest.sort_unstable();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (r.kind.as_str(), rest).hash(&mut h);
    h.finish()
}

/// Whether listings of one question were answered differently, as far as
/// their records tell (how many keys, how many bytes): someone else writes
/// there, and what the program looks for is what changed.
fn answers_differ(rs: &[&Record]) -> bool {
    let two = |mut said: Vec<u64>| {
        said.sort_unstable();
        said.first() != said.last()
    };
    two(rs
        .iter()
        .filter_map(|r| r.header(reqlog::KEYS_HEADER)?.parse().ok())
        .collect())
        || two(rs.iter().filter_map(|r| r.response_bytes.get()).collect())
}

/// Many prefixes listed, each once or a few times (`obs.crawl`).
pub(super) fn crawl(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    let by_id = &ctx.by_id;
    // many prefixes listed, each once or a few times: discovering a
    // table's partitions (Hive, Spark), a tree walked folder by folder
    // (`rclone ls`). A manifest, or the table format's own metadata, says
    // what is there in one read (a prefix listed again and again is
    // `obs.listed`'s)
    let mut by_prefix: HashMap<(&str, &str), Vec<u64>> = HashMap::new();
    for r in records
        .iter()
        .filter(|r| r.kind.starts_with("ListObjects") && !r.is_error())
    {
        by_prefix
            .entry((
                r.bucket.as_deref().unwrap_or(""),
                query(r, "prefix").unwrap_or(""),
            ))
            .or_default()
            .push(r.id);
    }
    let first_pages = |ids: &[u64]| {
        ids.iter()
            .filter_map(|id| by_id.get(id))
            .filter(|r| !later_page(r))
            .count()
    };
    let mut crawled: Vec<(&(&str, &str), &Vec<u64>)> = by_prefix
        .iter()
        .filter(|(_, ids)| first_pages(ids) < 5)
        .collect();
    crawled.sort_unstable();
    let found = if any {
        crawled.len() >= 2
    } else {
        crawled.len() >= CRAWL
    };
    let mut ids: Vec<u64> = crawled
        .iter()
        .flat_map(|(_, ids)| ids.iter().copied())
        .collect();
    ids.sort_unstable();
    if found && (any || ctx.worth(&ids[1..])) {
        let under = crawled.iter().fold(None, |u, ((b, prefix), _)| {
            Some(common_folder(u, &format!("{b}/{prefix}")))
        });
        let saved = ids[1..].to_vec();
        out.push(
            info(
                p(
                    "obs.crawl",
                    &[
                        ("n", crawled.len().to_string()),
                        ("m", ids.len().to_string()),
                        (
                            "prefix",
                            under.filter(|u| !u.is_empty()).unwrap_or("/".into()),
                        ),
                    ],
                ),
                ctx.of_records(&mut ids.iter().copied()),
            )
            .weigh(ids.len(), saved.len(), total)
            .saving_of(saved)
            .keeping(vec![ids[0]])
            .across(crawled.iter().map(|((b, _), _)| *b)),
        );
    }
}
