use super::*;

/// What [`scan`] finds: each HEAD and the GET after it (by id, side by
/// side), how many pairs, the folder all of them are in, and the HEADs of
/// the pairs when they are a finding (`obs.hot` counts those no more).
pub(crate) struct HeadGet {
    pub pairs: Vec<u64>,
    pub checked: usize,
    pub under: Option<String>,
    pub paired: HashSet<u64>,
    /// The HEADs of the same objects just before those: asked twice, then
    /// read (s3fs's `exists`, then its `cat`'s own; 45.0).
    pub again: Vec<u64>,
    /// The one object checked, when all of them are of one.
    pub object: Option<String>,
}

/// The HEADs of one object before its GET, one after another, up to which
/// all of them are the program's checks before a read: more are a key asked
/// again and again (`obs.hot`).
const CHECKS: usize = 3;

/// HEAD, then GET of the same object, found once ([`Ctx::headget`]): before
/// `obs.hot` counts a key's HEADs, said after `obs.crawl` ([`headget`]).
pub(super) fn scan(ctx: &Ctx) -> HeadGet {
    let records = ctx.records;
    let for_writes = ctx.for_writes();
    // HEAD, then GET of the same object: the GET's answer has the HEAD's.
    // Found before a key's HEADs asked again (`obs.hot`), which leaves the
    // HEADs paired here to this finding: each HEAD saved once
    let headget = {
        let mut read: HashMap<(&str, &str), HashSet<&str>> = HashMap::new();
        let mut found: Vec<(&Record, &Record)> = Vec::new();
        let mut headed: HashMap<(&str, &str), &Record> = HashMap::new();
        // the HEADs before the last one of a key, nothing written between
        let mut earlier: HashMap<(&str, &str), Vec<&Record>> = HashMap::new();
        let mut twice: HashMap<u64, Vec<u64>> = HashMap::new();
        let mut again: Vec<u64> = Vec::new();
        let near =
            |a: &Record, b: &Record| (0..=2_000).contains(&(b.time - a.time).num_milliseconds());
        let mut pairs: Vec<u64> = Vec::new();
        let mut checked = 0usize;
        let mut under: Option<String> = None;
        let mut objects: HashSet<(&str, &str)> = HashSet::new();
        for r in records {
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            match r.kind.as_str() {
                // (asked for the ETag a write then goes by, not before a read)
                "HeadObject" if !r.is_error() && !for_writes.contains(&r.id) => {
                    if let Some(before) = headed.insert((b, k), r) {
                        let of = earlier.entry((b, k)).or_default();
                        // (a key polled a million times is not held)
                        if of.len() < CHECKS {
                            of.push(before);
                        }
                    }
                }
                // a ranged or part read after a HEAD is the usual way to read in
                // parallel (the size first): not a request too many
                "GetObject" if header(r, "range").is_some() || query(r, "partNumber").is_some() => {
                    headed.remove(&(b, k));
                }
                // a part of an upload in progress (GetPart): not the object a HEAD sized
                "GetPart" => {
                    headed.remove(&(b, k));
                }
                "GetObject" => {
                    let before = earlier.remove(&(b, k)).unwrap_or_default();
                    if let Some(head) = headed.remove(&(b, k))
                        && near(head, r)
                    {
                        if !before.is_empty() && before.len() < CHECKS {
                            let ids = before.iter().filter(|h| near(h, r)).map(|h| h.id);
                            twice.insert(head.id, ids.collect());
                        }
                        found.push((head, r));
                        read.entry((b, folder_of(k))).or_default().insert(k);
                    }
                }
                _ if r.method != "GET" && r.method != "HEAD" => {
                    earlier.remove(&(b, k));
                }
                _ => {}
            }
        }
        // where most of the keys of a folder it HEADs are not then read, the program
        // asks for what they say (is it new, how large), and those that are
        // followed by one are the few it goes on with: no HEAD to drop
        let mut asked: HashMap<(&str, &str), HashSet<&str>> = HashMap::new();
        let mut heads: HashMap<(&str, &str), usize> = HashMap::new();
        let mut gets: HashMap<(&str, &str), usize> = HashMap::new();
        let mut held: HashSet<(&str, &str)> = HashSet::new();
        for (_, get) in &found {
            if let (Some(b), Some(k)) = (get.bucket.as_deref(), get.key.as_deref()) {
                *gets.entry((b, folder_of(k))).or_default() += 1;
                if header(get, "if-match").is_some() {
                    held.insert((b, folder_of(k)));
                }
            }
        }
        for r in records.iter().filter(|r| r.kind == "HeadObject") {
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            let folder = (b, folder_of(k));
            if !r.is_error() && read.contains_key(&folder) {
                asked.entry(folder).or_default().insert(k);
                *heads.entry(folder).or_default() += 1;
            }
        }
        for (head, get) in found {
            let (Some(b), Some(k)) = (get.bucket.as_deref(), get.key.as_deref()) else {
                continue;
            };
            let folder = (b, folder_of(k));
            if read[&folder].len() * 2 < asked[&folder].len() {
                continue;
            }
            // (asked at each use, and read when it had changed or for a use
            // not made yet: a check of its own)
            if held.contains(&folder) && heads[&folder] > gets[&folder] * 3 {
                continue;
            }
            pairs.extend([head.id, get.id]);
            again.extend(twice.remove(&head.id).unwrap_or_default());
            checked += 1;
            objects.insert((b, k));
            // the folder all of them are in: what the finding is about
            under = Some(common_folder(under, &format!("{b}/{k}")));
        }
        let object = (objects.len() == 1)
            .then(|| objects.iter().next().map(|(b, k)| format!("{b}/{k}")))
            .flatten();
        (pairs, checked, under, object, again)
    };
    // the HEAD of each pair, when they are a finding
    let paired: std::collections::HashSet<u64> = match headget.1 >= ctx.at(3, 1) {
        true => headget
            .0
            .iter()
            .step_by(2)
            .chain(&headget.4)
            .copied()
            .collect(),
        false => Default::default(),
    };
    let (pairs, checked, under, object, again) = headget;
    HeadGet {
        pairs,
        checked,
        under,
        paired,
        again,
        object,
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
        object,
        again,
        ..
    } = ctx.headget();
    let checked = *checked;
    if checked >= ctx.at(3, 1) {
        let prefix = under
            .clone()
            .filter(|u| !u.is_empty())
            .unwrap_or("/".into());
        // one object checked again and again is said as one, not as many
        let said = match object {
            Some(one) => p(
                "obs.headget.one",
                &[
                    ("n", checked.to_string()),
                    ("prefix", prefix),
                    ("object", one.clone()),
                ],
            ),
            None => p(
                "obs.headget",
                &[("n", checked.to_string()), ("prefix", prefix)],
            ),
        };
        out.push(
            info(
                said,
                ctx.of_records(&mut pairs.iter().chain(again).copied()),
            )
            .weigh(pairs.len() + again.len(), checked + again.len(), total)
            // every HEAD before each GET
            .saving_of(pairs.iter().step_by(2).chain(again).copied().collect()),
        );
    }
}
