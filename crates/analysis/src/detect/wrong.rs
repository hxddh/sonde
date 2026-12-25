use super::*;
use crate::publish;

// what makes a program's data wrong, not its run slow: an order of writes
// a crash or a reader falls into, two versions read as one, keys taken by
// a prefix that is longer names' too, a listing's first page taken for all

fn of(r: &Record) -> String {
    let (b, k) = ranges::place_of(r);
    format!("{b}/{k}")
}

fn shared(places: impl Iterator<Item = String>) -> String {
    places
        .fold(None, |u, at| Some(common_folder(u, &at)))
        .filter(|u| !u.is_empty())
        .unwrap_or("/".into())
}

/// Objects read, deleted, and only then replaced (`obs.deletedfirst`).
pub(super) fn deleted_first(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut gaps = publish::deleted_first(records, ctx.batches());
    gaps.retain(|g| (g.deletes.iter()).all(|i| !claims.table.contains(&records[*i].id)));
    let n: usize = gaps.iter().map(|g| g.objects).sum();
    if n < ctx.at(2, 1) {
        return;
    }
    let ids: BTreeSet<u64> = (gaps.iter())
        .flat_map(|g| g.reads.iter().chain(&g.deletes).chain(&g.writes))
        .map(|i| records[*i].id)
        .collect();
    out.push(
        warn(
            p(
                "obs.deletedfirst",
                &[
                    ("n", n.to_string()),
                    ("prefix", shared(gaps.iter().map(|g| g.folder.clone()))),
                    ("size", human(gaps.iter().map(|g| g.bytes).sum())),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(
            gaps.iter()
                .filter_map(|g| Some(g.folder.split_once('/')?.0)),
        ),
    );
}

/// A marker or a pointer written before the data beside it was
/// (`obs.earlymarker`).
pub(super) fn early_marker(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let mut early = publish::early(records);
    early.retain(|e| !claims.table.contains(&records[e.marker].id));
    let Some(first) = early.first() else { return };
    let late: BTreeSet<u64> = (early.iter())
        .flat_map(|e| e.late.iter().map(|i| records[*i].id))
        .collect();
    let markers = early.iter().map(|e| &records[e.marker]);
    let ids: BTreeSet<u64> = (markers.clone().map(|r| r.id))
        .chain(late.iter().copied())
        .collect();
    out.push(
        warn(
            p(
                "obs.earlymarker",
                &[
                    ("n", early.len().to_string()),
                    ("s", plural(early.len())),
                    ("key", of(&records[first.marker])),
                    ("m", late.len().to_string()),
                    ("ms", plural(late.len())),
                    ("folder", shared(markers.clone().map(of))),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(markers.filter_map(|r| r.bucket.as_deref())),
    );
}

/// An object read in ranges while it was replaced: ranges side by side of
/// two versions, with nothing (`If-Match`, a version) that holds them to
/// one (`obs.mixedread`).
pub(super) fn mixed_read(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    // only a key two of whose reads said two contents can be one
    let mut said: HashMap<(&str, &str), &str> = HashMap::new();
    let mut changed: HashSet<(&str, &str)> = HashSet::new();
    let free = |r: &Record| {
        ranges::ranged(r) && header(r, "if-match").is_none() && query(r, "versionId").is_none()
    };
    for (_, r) in ranges::gets(records).filter(|(_, r)| free(r)) {
        if let Some(c) = crate::run::content_of(r)
            && *said.entry(ranges::place_of(r)).or_insert(c) != c
        {
            changed.insert(ranges::place_of(r));
        }
    }
    if changed.is_empty() {
        return;
    }
    let mut of_key: HashMap<(&str, &str), Vec<&Record>> = HashMap::new();
    for (_, r) in ranges::gets(records).filter(|(_, r)| free(r)) {
        if changed.contains(&ranges::place_of(r)) {
            of_key.entry(ranges::place_of(r)).or_default().push(r);
        }
    }
    let mut found: Vec<(&Record, &Record)> = Vec::new();
    for reads in of_key.values() {
        // at each byte where one range ends and another begins, the reads on
        // either side
        type Sides<'a> = (Vec<&'a Record>, Vec<&'a Record>);
        let mut joins: HashMap<u64, Sides> = HashMap::new();
        for r in reads.iter().filter(|r| crate::run::content_of(r).is_some()) {
            let Some((a, b, size)) = ranges::absolute(r) else {
                continue;
            };
            // (one that ends where the object did is followed by what was
            // added since: a log followed as it grows)
            if size.is_none_or(|s| b + 1 < s) {
                joins.entry(b + 1).or_default().0.push(r);
            }
            if a > 0 {
                joins.entry(a).or_default().1.push(r);
            }
        }
        for (before, after) in joins.into_values() {
            found.extend(unlike(before, after));
        }
    }
    if found.is_empty() {
        return;
    }
    found.sort_by_key(|(_, r)| (crate::profile::start_us(r), r.id));
    let ids: BTreeSet<u64> = found.iter().flat_map(|(a, b)| [a.id, b.id]).collect();
    let objects: BTreeSet<(&str, &str)> = found.iter().map(|(_, r)| ranges::place_of(r)).collect();
    out.push(
        warn(
            p(
                "obs.mixedread",
                &[
                    ("n", found.len().to_string()),
                    ("s", plural(found.len())),
                    ("key", of(found[0].1)),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(objects.iter().map(|(b, _)| *b)),
    );
}

/// How far apart two ranges of one reading are sent, at most.
const ONE_READING_US: i64 = 10_000_000;

/// The reads that end where others begin (`before`, `after`), paired as one
/// reading's: those of one version with each other, and what is left, with
/// another's. A program that read each version whole leaves none.
fn unlike<'a>(before: Vec<&'a Record>, after: Vec<&'a Record>) -> Vec<(&'a Record, &'a Record)> {
    let at = |r: &Record| (crate::profile::start_us(r), r.id);
    // pairs those near in time, and gives them and the ones left alone
    type Paired<'a> = (
        Vec<(&'a Record, &'a Record)>,
        Vec<&'a Record>,
        Vec<&'a Record>,
    );
    let pair = |mut a: Vec<&'a Record>, mut b: Vec<&'a Record>| -> Paired<'a> {
        a.sort_by_key(|r| at(r));
        b.sort_by_key(|r| at(r));
        let (mut pairs, mut left, mut over) = (Vec::new(), Vec::new(), Vec::new());
        let (mut a, mut b) = (a.into_iter().peekable(), b.into_iter().peekable());
        while let (Some(x), Some(y)) = (a.peek(), b.peek()) {
            let apart = at(y).0 - at(x).0;
            if apart.abs() <= ONE_READING_US {
                pairs.extend(a.next().zip(b.next()));
            } else if apart > 0 {
                left.extend(a.next());
            } else {
                over.extend(b.next());
            }
        }
        left.extend(a);
        over.extend(b);
        (pairs, left, over)
    };
    type Sides<'a> = (Vec<&'a Record>, Vec<&'a Record>);
    let mut versions: HashMap<&str, Sides> = HashMap::new();
    for r in before {
        let v = versions.entry(crate::run::content_of(r).unwrap_or(""));
        v.or_default().0.push(r);
    }
    for r in after {
        let v = versions.entry(crate::run::content_of(r).unwrap_or(""));
        v.or_default().1.push(r);
    }
    let (mut left, mut over) = (Vec::new(), Vec::new());
    for (a, b) in versions.into_values() {
        let (_, a, b) = pair(a, b);
        left.extend(a);
        over.extend(b);
    }
    pair(left, over).0
}

/// Each key the run read, looked at or deleted, a batch's too: the request,
/// the bucket, the key, and whether it was a delete.
fn touched<'a>(ctx: &Ctx<'a>) -> impl Iterator<Item = (&'a Record, &'a str, &'a str, bool)> {
    let records = ctx.records;
    let alone = records
        .iter()
        .filter(|r| matches!(r.kind.as_str(), "GetObject" | "HeadObject" | "DeleteObject"))
        .filter_map(|r| {
            let deletes = r.kind == "DeleteObject";
            Some((r, r.bucket.as_deref()?, r.key.as_deref()?, deletes))
        });
    let batches = ctx.batches().iter().flat_map(move |(i, keys)| {
        let r = &records[*i];
        let b = r.bucket.as_deref().unwrap_or("");
        keys.iter().map(move |(k, _)| (r, b, k.as_str(), true))
    });
    alone.chain(batches).filter(|(r, ..)| !r.is_error())
}

/// What a listing's prefix was taken for: `job-1` lists `job-1/…` and
/// `job-10/…` too.
#[derive(Default)]
struct Taken<'a> {
    /// Requests for keys of the folder the prefix names, and for keys that
    /// only begin as it does, with one of those.
    own: usize,
    others: usize,
    other: Option<&'a str>,
    deletes: usize,
    ids: Vec<u64>,
}

/// Keys of other names read or deleted by a prefix that lacks its slash
/// (`obs.siblings`).
pub(super) fn siblings(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    // the prefixes listed that end in a letter or a digit, each with when
    let mut open: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    let mut listed: HashMap<(&str, &str), (i64, u64)> = HashMap::new();
    for r in records {
        if reqlog::is_listing(&r.kind)
            && !r.is_error()
            && let (Some(b), Some(prefix)) = (r.bucket.as_deref(), query(r, "prefix"))
            && prefix.ends_with(|c: char| c.is_alphanumeric())
        {
            open.entry(b).or_default().insert(prefix);
            let at = listed.entry((b, prefix)).or_insert((i64::MAX, r.id));
            if crate::profile::start_us(r) < at.0 {
                *at = (crate::profile::start_us(r), r.id);
            }
        }
    }
    if open.is_empty() {
        return;
    }
    let lengths: HashMap<&str, BTreeSet<usize>> = open
        .iter()
        .map(|(b, all)| (*b, all.iter().map(|p| p.len()).collect()))
        .collect();
    let mut taken: HashMap<(&str, &str), Taken> = HashMap::new();
    for (r, b, k, deletes) in touched(ctx).filter(|(r, ..)| r.kind != "HeadObject") {
        let Some(of) = lengths.get(b) else { continue };
        for n in of
            .iter()
            .filter(|n| **n < k.len() && k.is_char_boundary(**n))
        {
            let (prefix, rest) = k.split_at(*n);
            let Some((at, _)) = listed.get(&(b, prefix)) else {
                continue;
            };
            if crate::profile::start_us(r) < *at {
                continue;
            }
            let (last, next) = (prefix.chars().next_back(), rest.chars().next());
            // (`job-1` and `job-10`, `user` and `users`: the name goes on)
            let goes_on = last.zip(next).is_some_and(|(a, b)| {
                (a.is_ascii_digit() && b.is_ascii_digit())
                    || (a.is_alphabetic() && b.is_alphabetic())
                    || (deletes && matches!(b, '-' | '_' | '.'))
            });
            if next != Some('/') && !goes_on {
                continue;
            }
            let t = taken.entry((b, prefix)).or_default();
            if next == Some('/') {
                t.own += 1;
                continue;
            }
            t.others += 1;
            t.deletes += usize::from(deletes);
            t.ids.push(r.id);
            if t.other.is_none() {
                t.other = Some(&k[..rest.find('/').map_or(k.len(), |i| n + i)]);
            }
        }
    }
    // (every key goes on: the prefix is a stem the program means, `part-`
    // without its dash; a folder of its own says it means that one)
    let mut found: Vec<((&str, &str), Taken)> = taken
        .into_iter()
        .filter(|(_, t)| t.own > 0 && t.others > 0)
        .collect();
    if found.is_empty() {
        return;
    }
    found.sort_by_key(|(at, t)| (std::cmp::Reverse((t.deletes, t.others)), *at));
    let ids: BTreeSet<u64> = (found.iter())
        .flat_map(|(at, t)| t.ids.iter().copied().chain([listed[at].1]))
        .collect();
    let n: usize = found.iter().map(|(_, t)| t.others).sum();
    let ((b, prefix), first) = &found[0];
    let args = [
        ("prefix", format!("{b}/{prefix}")),
        ("n", n.to_string()),
        ("s", plural(n)),
        ("other", format!("{b}/{}/", first.other.unwrap_or(""))),
    ];
    let eps = ctx.of_records(&mut ids.iter().copied());
    // (what is read by a stem may be what the program means; what is deleted
    // by one is gone either way)
    let o = if first.deletes > 0 {
        warn(p("obs.siblings", &args), eps)
    } else {
        info(p("obs.siblings.read", &args), eps)
    };
    out.push(
        o.weigh(ids.len(), 0, ctx.total)
            .across(found.iter().map(|((b, _), _)| *b)),
    );
}

/// The largest page S3 answers.
const PAGE: u64 = 1000;
/// A page asked for smaller than this is a look (is there any, the first
/// few), not a listing.
const LOOK: u64 = 100;

/// A listing the store cut short, whose next page was never asked for, and
/// whose keys the program went on with as if they were all
/// (`obs.firstpage`).
pub(super) fn first_page(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    struct Cut {
        id: u64,
        at: i64,
        keys: u64,
        asked: Option<u64>,
        used: usize,
        taken: bool,
    }
    type Asks<'a> = (&'a str, &'a str, &'a str);
    let asks = |r: &'_ Record| -> bool {
        r.kind.starts_with("ListObjects") && r.kind != "ListObjectVersions" && !r.is_error()
    };
    // each question's last first page, when it was cut
    let mut cut: HashMap<Asks, Cut> = HashMap::new();
    for r in records.iter().filter(|r| asks(r)) {
        if r.header(reqlog::MORE_HEADER).is_none() || later_page(r) || claims.table.contains(&r.id)
        {
            continue;
        }
        let asked: Option<u64> = query(r, "max-keys").and_then(|n| n.parse().ok());
        let keys = (r.header(reqlog::KEYS_HEADER)).and_then(|n| n.parse().ok());
        if asked.is_some_and(|n| n < LOOK) {
            continue;
        }
        let at = (
            r.bucket.as_deref().unwrap_or(""),
            query(r, "prefix").unwrap_or(""),
            query(r, "delimiter").unwrap_or(""),
        );
        let this = Cut {
            id: r.id,
            at: crate::profile::start_us(r),
            keys: keys.unwrap_or(0),
            asked: asked.filter(|n| *n < PAGE),
            used: 0,
            taken: false,
        };
        let held = cut.entry(at);
        match held {
            std::collections::hash_map::Entry::Occupied(mut o) if o.get().at <= this.at => {
                o.insert(this);
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(this);
            }
            _ => {}
        }
    }
    if cut.is_empty() {
        return;
    }
    // gone on with, by its token or by a key, or asked again and whole
    for r in records.iter().filter(|r| asks(r)) {
        let at = (
            r.bucket.as_deref().unwrap_or(""),
            query(r, "prefix").unwrap_or(""),
            query(r, "delimiter").unwrap_or(""),
        );
        if let Some(c) = cut.get(&at)
            && (later_page(r)
                || (crate::profile::start_us(r) > c.at && r.header(reqlog::MORE_HEADER).is_none()))
        {
            cut.remove(&at);
        }
    }
    // what the program went on to do with the keys under each
    let lengths: BTreeSet<usize> = cut.keys().map(|(_, p, _)| p.len()).collect();
    let delimiters: BTreeSet<&str> = cut.keys().map(|(_, _, d)| *d).collect();
    for (r, b, k, takes) in touched(ctx).filter(|_| !lengths.is_empty()) {
        for n in lengths.iter().take_while(|n| **n <= k.len()) {
            if !k.is_char_boundary(*n) {
                continue;
            }
            for d in &delimiters {
                if let Some(c) = cut.get_mut(&(b, &k[..*n], *d))
                    && crate::profile::start_us(r) > c.at
                {
                    c.used += 1;
                    c.taken |= takes;
                }
            }
        }
    }
    let mut found: Vec<(Asks, Cut)> = cut
        .into_iter()
        // a page at a time, each taken away once done with, is a queue: what
        // is left is the next run's. (Of one that asked for whole pages, too.)
        .filter(|(_, c)| !(c.taken && c.asked.is_some()))
        // a page the program asked to be small is taken for all when it goes
        // on with most of it
        .filter(|(_, c)| c.asked.is_none() || c.used as u64 * 2 >= c.keys.max(1))
        .collect();
    if found.is_empty() {
        return;
    }
    found.sort_by_key(|(at, c)| (std::cmp::Reverse(c.used), *at));
    let ids: BTreeSet<u64> = found.iter().map(|(_, c)| c.id).collect();
    let ((b, prefix, _), first) = &found[0];
    let eps = ctx.of_records(&mut ids.iter().copied());
    let args = [
        ("prefix", format!("{b}/{prefix}")),
        ("keys", first.keys.to_string()),
        ("n", found.len().to_string()),
    ];
    // (a page's size the program chose, or a page it did nothing by a key
    // with, may be all it wants: said, not warned of)
    let o = match first.asked {
        None if first.used > 0 => warn(p("obs.firstpage", &args), eps),
        None => info(p("obs.firstpage", &args), eps),
        Some(_) => info(p("obs.firstpage.asked", &args), eps),
    };
    out.push(
        o.weigh(ids.len(), 0, ctx.total)
            .across(found.iter().map(|((b, ..), _)| *b)),
    );
}
