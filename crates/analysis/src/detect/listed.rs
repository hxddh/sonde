use super::*;

/// The same prefix listed again and again (`obs.listed`).
pub(super) fn listed(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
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
        r.kind.starts_with("ListObjects")
            && !r.is_error()
            && !later_page(r)
            && !claims.table.contains(&r.id)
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
    // one prefix asked two ways again and again (is it a folder, what is in
    // it) is one finding; and with it, the prefix itself asked for as an
    // object that is not there ([`folder_probes`])
    // (side by side in one order, not held again by prefix: a run lists
    // hundreds of thousands of them, and a few are said)
    drop(asked);
    let mut lists: Vec<(Asks, Vec<&Record>)> = lists
        .into_iter()
        .zip(written)
        .filter_map(|(list, written)| (!written).then_some(list))
        .collect();
    fn prefix_of<'a>(l: &(Asks<'a>, Vec<&Record>)) -> (&'a str, &'a str) {
        (l.0.0, l.0.1)
    }
    lists.sort_unstable_by(|a, b| (prefix_of(a), a.1[0].id).cmp(&(prefix_of(b), b.1[0].id)));
    let mut probes: HashMap<(&str, &str), Vec<u64>> = HashMap::new();
    if !lists.is_empty() {
        for i in folder_probes(ctx) {
            let r = &records[i as usize];
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            let folder = format!("{}/", k.trim_end_matches('/'));
            if let Ok(at) = lists.binary_search_by(|l| prefix_of(l).cmp(&(b, folder.as_str()))) {
                probes.entry(prefix_of(&lists[at])).or_default().push(r.id);
            }
        }
    }
    let mut repeated: Vec<&[(Asks, Vec<&Record>)]> = lists
        .chunk_by(|a, b| prefix_of(a) == prefix_of(b))
        .collect();
    let listings = |of: &[(Asks, Vec<&Record>)]| of.iter().map(|l| l.1.len()).sum::<usize>();
    // (in the prefixes' order where as many)
    repeated.sort_by_key(|of| std::cmp::Reverse(listings(of)));
    for of in repeated.into_iter().take(ctx.most()) {
        let (b, prefix) = prefix_of(&of[0]);
        let prefix_name = format!("{b}/{prefix}");
        let ids: Vec<u64> = of.iter().flat_map(|l| &l.1).map(|r| r.id).collect();
        let mut again: Vec<u64> = of.iter().flat_map(|l| &l.1[1..]).map(|r| r.id).collect();
        again.extend(probes.remove(&(b, prefix)).unwrap_or_default());
        let n = ids.len();
        claims.listed.push(prefix_name.clone());
        out.push(
            info(
                p(
                    "obs.listed",
                    &[("prefix", prefix_name), ("n", n.to_string())],
                ),
                ctx.of_records(&mut ids.into_iter()),
            )
            .weigh(n, again.len(), total)
            .saving_of(again),
        );
    }
}

/// The requests for an object that is not there, by a name that is a folder
/// of others of the run: a library asking which it is (Arrow's, Hadoop's),
/// no wait for the object to appear. Each past the first of its name.
pub(super) fn folder_probes(ctx: &Ctx) -> Vec<u32> {
    let records = ctx.records;
    // asked for twice or more, by its name with no slash after
    let mut asked: HashMap<(&str, &str), (bool, Vec<u32>)> = HashMap::new();
    for (i, r) in records.iter().enumerate().filter(|(_, r)| is_miss(r)) {
        if let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) {
            let of = asked.entry((b, k.trim_end_matches('/'))).or_default();
            of.1.push(i as u32);
        }
    }
    asked.retain(|_, of| of.1.len() > 1);
    if asked.is_empty() {
        return Vec::new();
    }
    // the folders of what is there
    for r in records.iter().filter(|r| !is_miss(r) && !r.is_error()) {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        for (at, _) in k.match_indices('/') {
            if let Some(of) = asked.get_mut(&(b, &k[..at])) {
                of.0 = true;
            }
        }
    }
    let mut out: Vec<u32> = asked
        .into_values()
        .filter(|of| of.0)
        .flat_map(|of| of.1.into_iter().skip(1))
        .collect();
    out.sort_unstable();
    out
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
pub(super) fn crawl(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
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
    for r in records.iter().filter(|r| {
        r.kind.starts_with("ListObjects") && !r.is_error() && !claims.table.contains(&r.id)
    }) {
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

/// The keys S3 gives in a page unless asked for fewer.
const PAGE: u64 = 1000;

/// A listing gone through in pages smaller than S3 gives (`obs.pages`): a
/// `MaxKeys` or a page size of the program's. One that stopped at its first
/// page asked for no more than it wanted.
pub(super) fn pages(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    type Asks<'a> = (&'a str, &'a str, u64);
    let mut lists: HashMap<Asks, Vec<&Record>> = HashMap::new();
    for r in ctx.records.iter().filter(|r| {
        r.kind.starts_with("ListObject") && !r.is_error() && !claims.table.contains(&r.id)
    }) {
        let Some(keys) = query(r, "max-keys").and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        if (1..PAGE).contains(&keys) {
            let asks = (
                r.bucket.as_deref().unwrap_or(""),
                query(r, "prefix").unwrap_or(""),
                keys,
            );
            lists.entry(asks).or_default().push(r);
        }
    }
    let after: HashSet<&str> = (lists.values().flatten())
        .filter_map(|r| query(r, "start-after"))
        .collect();
    // of those, the names that a listing gave (empty: no recording of names)
    let mut given: HashSet<String> = HashSet::new();
    if !after.is_empty() {
        for l in ctx.records.iter() {
            if let Some(said) = l.header(reqlog::LISTED_HEADER) {
                given.extend(reqlog::named(said).map(|(k, ..)| k.into_owned()));
            }
        }
    }
    let mut found: Vec<(Asks, usize, Vec<u64>, Vec<u64>)> = Vec::new();
    for (asks, mut rs) in lists {
        rs.sort_by_key(|r| order_of(r));
        // (begun after a name no answer gave: a look from there, not the
        // page after another)
        let (later, first): (Vec<&Record>, Vec<&Record>) = rs.iter().copied().partition(|r| {
            later_page(r)
                && (query(r, "continuation-token").is_some()
                    || query(r, "start-after")
                        .is_none_or(|k| given.is_empty() || given.contains(k)))
        });
        // each time gone through, its pages at S3's own size
        let times = first.len().max(1);
        let each = (rs.len().div_ceil(times)) as u64;
        let need = (each * asks.2).div_ceil(PAGE).max(1) as usize * times;
        let saves = later.len().min(rs.len().saturating_sub(need));
        let saved: Vec<u64> = later[later.len() - saves..].iter().map(|r| r.id).collect();
        let enough = match ctx.any {
            true => !saved.is_empty(),
            false => saved.len() >= 10 && ctx.worth(&saved),
        };
        if enough {
            let gone: HashSet<u64> = saved.iter().copied().collect();
            let kept = rs.iter().map(|r| r.id).filter(|id| !gone.contains(id));
            found.push((asks, need, kept.collect(), saved));
        }
    }
    found.sort_by(|a, b| b.3.len().cmp(&a.3.len()).then(a.0.cmp(&b.0)));
    // (a prefix gone through at two sizes is one finding, the larger)
    let mut said: HashSet<(&str, &str)> = HashSet::new();
    found.retain(|(asks, ..)| said.insert((asks.0, asks.1)));
    for ((b, prefix, keys), need, kept, saved) in found.into_iter().take(ctx.most()) {
        let n = kept.len() + saved.len();
        let mut ids: Vec<u64> = kept.iter().chain(&saved).copied().collect();
        ids.sort_unstable();
        out.push(
            info(
                p(
                    "obs.pages",
                    &[
                        ("prefix", format!("{b}/{prefix}")),
                        ("n", n.to_string()),
                        ("keys", keys.to_string()),
                        ("ks", plural(keys as usize)),
                        ("need", need.to_string()),
                    ],
                ),
                ctx.of_records(&mut ids.into_iter()),
            )
            .weigh(n, saved.len(), ctx.total)
            .saving_of(saved)
            .keeping(kept),
        );
    }
}

/// The fewest HEADs of listed keys that are a loop over a listing.
const HEADS: usize = 10;

/// A HEAD of each key a listing had just named (`obs.headlisted`): the
/// listing said its size, time, ETag and class.
pub(super) fn head_listed(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    // when each prefix was first listed, by the prefix
    let mut listed: HashMap<(&str, &str), Order> = HashMap::new();
    let mut lengths: BTreeSet<usize> = BTreeSet::new();
    for r in records {
        if r.kind.starts_with("ListObjects")
            && !r.is_error()
            && r.header(reqlog::KEYS_HEADER).is_none_or(|n| n != "0")
            && let Some(b) = r.bucket.as_deref()
        {
            let prefix = query(r, "prefix").unwrap_or("");
            lengths.insert(prefix.len());
            let at = listed.entry((b, prefix)).or_insert(order_of(r));
            *at = (*at).min(order_of(r));
        }
    }
    if listed.is_empty() {
        return;
    }
    let paired = &ctx.headget().paired;
    // a folder some of whose keys were not there is asked about names the
    // program had of its own; one whose HEADs said metadata, for that
    let mut heads: HashMap<(&str, &str), (bool, Vec<&Record>)> = HashMap::new();
    for r in records.iter().filter(|r| r.kind == "HeadObject") {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        let of = heads.entry((b, folder_of(k))).or_default();
        let conditional = ["if-match", "if-none-match", "if-modified-since"]
            .iter()
            .any(|h| header(r, h).is_some());
        if r.is_error() || is_miss(r) || conditional || crate::moved::says_meta(r) {
            of.0 = true;
        } else if query(r, "versionId").is_none()
            && !paired.contains(&r.id)
            && !claims.table.contains(&r.id)
        {
            of.1.push(r);
        }
    }
    heads.retain(|_, (not, rs)| !*not && !rs.is_empty());
    if heads.is_empty() {
        return;
    }
    let writes = ctx.writes();
    let mut found: Vec<&Record> = Vec::new();
    let mut asked: HashSet<(&str, &str)> = HashSet::new();
    for ((b, _), (_, rs)) in heads {
        for r in rs {
            let k = r.key.as_deref().unwrap_or("");
            // (the first listing that named it, before the HEAD)
            let from = (lengths.iter().take_while(|n| **n <= k.len()))
                .filter(|n| k.is_char_boundary(**n))
                .filter_map(|n| listed.get(&(b, &k[..*n])))
                .min();
            // (written since: its size is what the program looks at)
            if from.is_some_and(|at| {
                *at < order_of(r) && !writes.key_written_between(b, k, *at, order_of(r))
            }) && asked.insert((b, k))
            {
                found.push(r);
            }
        }
    }
    // (read after: what a HEAD says before a GET is the GET's to say, or the
    // size a read in ranges starts from)
    if !found.is_empty() {
        let read: HashSet<(&str, &str)> = ranges::gets(records)
            .map(|(_, r)| ranges::place_of(r))
            .filter(|at| asked.contains(at))
            .collect();
        found.retain(|r| !read.contains(&ranges::place_of(r)));
    }
    let mut ids: Vec<u64> = found.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    if ids.len() < ctx.at(HEADS, 2) || !(ctx.any || ctx.worth(&ids)) {
        return;
    }
    let under = found
        .iter()
        .map(|r| ranges::place_of(r))
        .fold(None, |u, (b, k)| {
            Some(common_folder(u, &format!("{b}/{k}")))
        });
    let n = ids.len();
    out.push(
        info(
            p(
                "obs.headlisted",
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
        .weigh(n, n, ctx.total)
        .saving_of(ids)
        .across(found.iter().map(|r| ranges::place_of(r).0)),
    );
}
