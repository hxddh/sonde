use super::*;

/// What [`scan`] finds: each HEAD and the GET after it (by id, side by
/// side), how many pairs, the folder all of them are in, and the HEADs of
/// the pairs when they are a finding (`obs.hot` counts those no more).
pub(crate) struct HeadGet {
    pub pairs: Vec<u64>,
    pub checked: usize,
    pub under: Option<String>,
    pub paired: HashSet<u64>,
    /// The one object checked, when all of them are of one.
    pub object: Option<String>,
}

/// HEAD, then GET of the same object, found once ([`Ctx::headget`]): before
/// `obs.hot` counts a key's HEADs, said after `obs.crawl` ([`headget`]).
pub(super) fn scan(ctx: &Ctx) -> HeadGet {
    let records = ctx.records;
    // HEAD, then GET of the same object: the GET's answer has the HEAD's.
    // Found before a key's HEADs asked again (`obs.hot`), which leaves the
    // HEADs paired here to this finding: each HEAD saved once
    let headget = {
        let mut read: HashMap<(&str, &str), HashSet<&str>> = HashMap::new();
        let mut found: Vec<(&Record, &Record)> = Vec::new();
        let mut headed: HashMap<(&str, &str), &Record> = HashMap::new();
        let mut pairs: Vec<u64> = Vec::new();
        let mut checked = 0usize;
        let mut under: Option<String> = None;
        let mut objects: HashSet<(&str, &str)> = HashSet::new();
        for r in records {
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            match r.kind.as_str() {
                "HeadObject" if !r.is_error() => {
                    headed.insert((b, k), r);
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
                    if let Some(head) = headed.remove(&(b, k))
                        && (0..=2_000).contains(&(r.time - head.time).num_milliseconds())
                    {
                        found.push((head, r));
                        read.entry((b, folder_of(k))).or_default().insert(k);
                    }
                }
                _ => {}
            }
        }
        // where most of the keys of a folder it HEADs are not then read, the program
        // asks for what they say (is it new, how large), and those that are
        // followed by one are the few it goes on with: no HEAD to drop
        let mut asked: HashMap<(&str, &str), HashSet<&str>> = HashMap::new();
        for r in records.iter().filter(|r| r.kind == "HeadObject") {
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            let folder = (b, folder_of(k));
            if !r.is_error() && read.contains_key(&folder) {
                asked.entry(folder).or_default().insert(k);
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
            pairs.extend([head.id, get.id]);
            checked += 1;
            objects.insert((b, k));
            // the folder all of them are in: what the finding is about
            under = Some(common_folder(under, &format!("{b}/{k}")));
        }
        let object = (objects.len() == 1)
            .then(|| objects.iter().next().map(|(b, k)| format!("{b}/{k}")))
            .flatten();
        (pairs, checked, under, object)
    };
    // the HEAD of each pair, when they are a finding
    let paired: std::collections::HashSet<u64> = match headget.1 >= ctx.at(3, 1) {
        true => headget.0.iter().step_by(2).copied().collect(),
        false => Default::default(),
    };
    let (pairs, checked, under, object) = headget;
    HeadGet {
        pairs,
        checked,
        under,
        paired,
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
            info(said, ctx.of_records(&mut pairs.iter().copied()))
                .weigh(pairs.len(), checked, total)
                // the HEAD of each pair
                .saving_of(pairs.iter().step_by(2).copied().collect()),
        );
    }
}
