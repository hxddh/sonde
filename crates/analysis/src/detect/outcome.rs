use super::*;
use crate::came::Fate;

// what a run came to, however it did (49.0): an object that came and was
// never read, though others that came later were; a folder listed again
// and again for a few of the names in it

/// The listings of each of `folders` (`bucket/prefix`) that were answered,
/// all of them in one reading of the run.
fn listings<'a>(
    records: &'a [Record],
    folders: impl Iterator<Item = &'a str>,
) -> impl Iterator<Item = (&'a str, u64)> {
    let of: HashMap<(&str, &str), &str> = folders
        .filter_map(|f| Some((f.split_once('/')?, f)))
        .collect();
    (records.iter())
        .filter(|r| reqlog::is_listing(&r.kind) && !r.is_error())
        .filter_map(move |r| {
            let at = (
                r.bucket.as_deref().unwrap_or(""),
                query(r, "prefix").unwrap_or(""),
            );
            Some((*of.get(&at)?, r.id))
        })
}

/// Objects that came to a folder the program lists, that a listing after
/// was to show, and that it never asked for though it read others that came
/// as late or later (`obs.neverread`). A finding that says how it missed
/// them (a cursor by name, a time taken late, …) is said in its place.
pub(super) fn never_read(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    const SAID: &[&str] = &[
        "obs.latekeys",
        "obs.passedover",
        "obs.nameorder",
        "obs.firstpage",
    ];
    if !ctx.any && (out.iter()).any(|o| o.phrases.first().is_some_and(|p| SAID.contains(&p.key))) {
        return;
    }
    let mut folders = crate::came::came(ctx.records, ctx.batches());
    folders.retain(|f| f.missed > 0);
    let n: usize = folders.iter().map(|f| f.missed).sum();
    if n < ctx.at(2, 1) {
        return;
    }
    folders.sort_by_key(|f| std::cmp::Reverse(f.missed));
    let Some((f, first)) = (folders.iter())
        .find_map(|f| Some((f, f.objects.iter().find(|o| o.fate == Fate::Missed)?)))
    else {
        return;
    };
    // where it looks for them: what goes by the names is there
    let ids: BTreeSet<u64> = listings(ctx.records, folders.iter().map(|f| f.name.as_str()))
        .map(|(_, id)| id)
        .collect();
    let bucket = |f: &crate::came::Folder| f.name.split('/').next().unwrap_or("").to_string();
    let buckets: BTreeSet<String> = folders.iter().map(bucket).collect();
    out.push(
        warn(
            p(
                "obs.neverread",
                &[
                    ("n", n.to_string()),
                    ("s", plural(n)),
                    ("prefix", f.name.clone()),
                    ("key", format!("{}/{}", bucket(f), first.key)),
                    ("came", f.objects.len().to_string()),
                    ("were", if n == 1 { "was" } else { "were" }.into()),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(buckets.iter().map(String::as_str)),
    );
}

/// Most of what a run downloaded, downloaded before (`obs.readagain`): by
/// ranges that overlap, a reader's read-ahead thrown away at each open.
/// The same range or the same object read again is another finding's.
pub(super) fn read_again(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    use crate::used::As;
    const SAID: &[&str] = &[
        "obs.rangeagain",
        "obs.hot",
        "obs.hot.many",
        "obs.hot.mixed",
        "obs.wholeread",
    ];
    if !ctx.any && (out.iter()).any(|o| o.phrases.first().is_some_and(|p| SAID.contains(&p.key))) {
        return;
    }
    let ranged =
        |r: &Record| r.kind == "GetObject" && header(r, "range").is_some() && !r.is_error();
    if ctx.records.iter().filter(|r| ranged(r)).count() < ctx.at(10, 2) {
        return;
    }
    let Some(u) = crate::used::used(ctx.records) else {
        return;
    };
    let again = (u.read.parts.iter())
        .find(|x| x.became == As::Again)
        .map_or(0, |x| x.bytes);
    let least = ctx.at(16 << 20, 1 << 20) as u64;
    if again < least || again * 4 < u.read.bytes * 3 {
        return;
    }
    let Some(way) = u
        .ways
        .iter()
        .filter(|w| w.became == As::Again)
        .max_by_key(|w| w.bytes)
    else {
        return;
    };
    let ids: Vec<u64> = ctx
        .records
        .iter()
        .filter(|r| ranged(r))
        .map(|r| r.id)
        .collect();
    let buckets: BTreeSet<&str> = (ctx.records.iter())
        .filter(|r| ranged(r))
        .filter_map(|r| r.bucket.as_deref())
        .collect();
    out.push(
        warn(
            p(
                "obs.readagain",
                &[
                    ("prefix", way.folder.clone().unwrap_or("/".into())),
                    ("again", human(again)),
                    ("all", human(u.read.bytes)),
                    ("n", ids.len().to_string()),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        )
        .weigh(ids.len(), 0, ctx.total)
        .across(buckets),
    );
}

/// A folder of many names listed whole again and again, a few of its
/// objects asked for in all (`obs.unusednames`): it is listed to see
/// whether one is there.
pub(super) fn unused_names(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    /// The names given, for each asked for.
    const EACH: u64 = 50;
    let Some(t) = crate::taken::taken(ctx.records, ctx.batches()) else {
        return;
    };
    let mut much: Vec<&crate::taken::Listed> = (t.folders.iter())
        .filter(|f| {
            f.requests >= ctx.at(10, 2)
                && f.names >= ctx.at(1000, 100) as u64
                && f.names / f.requests as u64 >= EACH
                && f.names >= f.asked.max(1) * EACH
        })
        .collect();
    // (nothing written under it: listed again and again, said already)
    let said: Vec<String> = (out.iter().flat_map(|o| &o.phrases))
        .filter(|p| p.key == "obs.listed")
        .filter_map(|p| p.args.iter().find(|(k, _)| *k == "prefix"))
        .map(|(_, v)| v.to_string())
        .collect();
    much.retain(|f| ctx.any || !said.contains(&f.folder));
    much.truncate(ctx.most());
    let mut each: HashMap<&str, Vec<u64>> = HashMap::new();
    for (f, id) in listings(ctx.records, much.iter().map(|f| f.folder.as_str())) {
        each.entry(f).or_default().push(id);
    }
    for f in &much {
        let ids = each.remove(f.folder.as_str()).unwrap_or_default();
        // (a table's log, a folder another finding speaks of)
        if ids.iter().any(|id| claims.table.contains(id)) {
            continue;
        }
        let again: Vec<u64> = ids.iter().copied().skip(1).collect();
        out.push(
            warn(
                p(
                    "obs.unusednames",
                    &[
                        ("prefix", f.folder.clone()),
                        ("n", f.requests.to_string()),
                        ("names", f.names.to_string()),
                        ("asked", f.asked.to_string()),
                    ],
                ),
                ctx.of_records(&mut ids.iter().copied()),
            )
            .weigh(ids.len(), again.len(), ctx.total)
            .saving_of(again),
        );
    }
}
