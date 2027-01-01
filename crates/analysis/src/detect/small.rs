use super::ranges::{gets, place_of, ranged};
use super::*;
use crate::profile::{end_us, start_us};

/// How many small objects make a kind of them ([`puts`]): in one folder,
/// or of one shape of key.
const SMALL_KIND: usize = 10;

/// How many requests writing them, of every kind, make a finding: 50 PUTs,
/// or 17 uploads of one part (three requests each).
const SMALL_LEAST: usize = 50;

/// … or as many of a table's files: whoever reads the table opens each.
const TABLE_FILES: usize = 30;

/// The pause between two writes that says they were not all at hand.
const PACED_US: i64 = 20_000;

fn of_table(key: &str) -> bool {
    [".parquet", ".orc", ".avro", ".arrow", ".feather", ".sst"]
        .iter()
        .any(|x| key.ends_with(x))
}

/// Whether an object is one of its own by how it was written, not a record
/// of many (47.0): it has metadata of its own, or is a page's file, asked by
/// its URL. Packed with others, neither would work.
fn by_itself(r: &Record) -> bool {
    use crate::moved::said::{OWN, PAGE};
    crate::moved::said_of(r) & (OWN | PAGE) != 0
}

/// Those of `keys` that packing would not serve (47.0): gone again in the
/// same run (a job's scratch), or read each by the name another object gave
/// (a commit by its parent's).
fn apart<'a>(ctx: &Ctx<'a>, keys: HashSet<(&'a str, &'a str)>) -> HashSet<(&'a str, &'a str)> {
    let gone = crate::publish::deleted(ctx.records, ctx.batches());
    let gone = gone.iter().map(|&(_, b, k)| (b, k));
    // (a manifest names all the parts of a set, which packing does serve)
    let reads = (ctx.records.iter())
        .filter(|r| r.kind == "GetObject")
        .filter_map(|r| Some((r, r.header(reqlog::NAMED_HEADER)?)));
    let mut names: HashMap<&str, usize> = HashMap::new();
    for (_, by) in reads.clone() {
        *names.entry(by).or_default() += 1;
    }
    let named = reads
        .filter(|(_, by)| names[by] <= 2)
        .map(|(r, _)| super::ranges::place_of(r));
    gone.chain(named)
        .filter_map(|at| keys.get(&at).copied())
        .collect()
}

/// A name that is an id: of 16 hex digits or more, or a UUID. Who holds the
/// id asks for that object.
fn an_id(key: &str) -> bool {
    let name = key.rsplit('/').next().unwrap_or(key);
    let stem = name.split('.').next().unwrap_or(name);
    let bare = |w: &str| w.len() >= 16 && w.bytes().all(|b| b.is_ascii_hexdigit());
    // (a number written long is one of a series)
    let digits = |w: &str| w.bytes().all(|b| b.is_ascii_digit());
    let uuid = stem.len() == 36 && stem.split('-').map(str::len).eq([8, 4, 4, 4, 12]);
    uuid || (bare(stem) && !digits(stem))
}

/// A picture, a sound, a document: a file somebody opens by itself.
fn a_file(key: &str) -> bool {
    const FILES: [&str; 14] = [
        "jpg", "jpeg", "png", "gif", "webp", "avif", "svg", "ico", "mp3", "mp4", "webm", "pdf",
        "html", "woff2",
    ];
    let end = key.rsplit_once('.').map_or("", |(_, e)| e);
    FILES.iter().any(|f| end.eq_ignore_ascii_case(f))
}

/// The objects a run made one from one (51.0): `in/7.json` read, then
/// `out/7.json` written. Each is a file of its own, on both sides.
fn one_from_one<'a>(ctx: &Ctx<'a>) -> HashSet<(&'a str, &'a str)> {
    let stem = |k: &'a str| {
        let name = k.rsplit('/').next().unwrap_or(k);
        name.split('.').next().unwrap_or(name)
    };
    // what was read under each name, and when the read had ended
    let mut read: HashMap<(&str, &str), (&str, i64)> = HashMap::new();
    let mut pairs: Vec<[(&str, &str); 2]> = Vec::new();
    let mut in_time: Vec<&Record> = ctx.records.iter().filter(|r| !r.is_error()).collect();
    in_time.sort_by_key(|r| (r.time, r.id));
    for r in in_time {
        let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
            continue;
        };
        match r.kind.as_str() {
            "GetObject" => {
                read.insert((b, stem(k)), (k, crate::profile::end_us(r)));
            }
            "PutObject" => {
                if let Some((from, ended)) = read.get(&(b, stem(k)))
                    && *from != k
                    && *ended <= crate::profile::start_us(r)
                {
                    pairs.push([(b, from), (b, k)]);
                }
            }
            _ => {}
        }
    }
    pairs.into_iter().flatten().collect()
}

/// Whether the objects written came one at a time, as what they tell of
/// happened (51.0): most of the time none of them was on its way, for
/// [`PACED_US`] or more to each. There was never a batch to pack.
fn as_it_comes(ctx: &Ctx, firsts: &[u32]) -> bool {
    let Some(first) = firsts.first().map(|i| &ctx.records[*i as usize]) else {
        return false;
    };
    let paused = |of: &mut dyn Iterator<Item = &Record>| {
        let mut at: Vec<(i64, i64)> = of.map(|r| (start_us(r), end_us(r))).collect();
        at.sort_unstable();
        let (from, mut until) = at[0];
        let mut still = 0;
        for (start, end) in &at[1..] {
            still += (start - until).max(0);
            until = until.max(*end);
        }
        still * 2 >= until - from && still >= PACED_US * (firsts.len() as i64 - 1)
    };
    if !paused(&mut firsts.iter().map(|i| &ctx.records[*i as usize])) {
        return false;
    }
    // (nor was the writer at another request meanwhile: the read each came
    // of)
    let spans = |r: &Record| (start_us(r), end_us(r));
    let (from, to) = (firsts.iter().map(|i| spans(&ctx.records[*i as usize])))
        .fold((i64::MAX, i64::MIN), |(a, b), (s, e)| (a.min(s), b.max(e)));
    paused(&mut ctx.records.iter().filter(|r| {
        start_us(r) >= from && start_us(r) <= to && !sonde_proxy::callers::apart(r, first)
    }))
}

/// Small objects written one PUT each, many of a kind (`obs.small`).
pub(super) fn puts(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    let run_cost = ctx.run_cost;
    // small objects written one PUT each, many to a folder or of one shape
    // of key: the small-file problem (each a write's price, and a request to
    // read it back). Written as objects of [`SMALL`] or more, a group's PUTs
    // are as few as its bytes fill. One key written again and again is no
    // small file
    // (by key: each key's first write, its name beside it, sorted without
    // reaching into the records)
    let mut smalls: Vec<(&str, &str, u32)> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            r.kind == "PutObject"
                && !claims.table.contains(&r.id)
                && !r.is_error()
                && r.request_bytes.get().is_some_and(|b| b < SMALL)
        })
        .filter_map(|(i, r)| Some((r.bucket.as_deref()?, r.key.as_deref()?, i as u32)))
        // a directory marker is its own finding
        .filter(|(_, k, _)| !k.ends_with('/'))
        .collect();
    // one uploaded in parts, in one part of as little (Arrow's writers): its
    // part stands for it, its other requests beside
    let mut beside: HashMap<u64, Vec<u64>> = HashMap::new();
    for (parts, bytes, done, ids) in uploads(ctx) {
        if done && parts == 1 && bytes < SMALL && !ids.iter().any(|id| claims.table.contains(id)) {
            let part = |id: &&u64| ctx.by_id.get(id).is_some_and(|r| r.kind == "UploadPart");
            if let Some(at) = ids.iter().rev().find(part) {
                beside.insert(*at, ids.iter().copied().filter(|id| id != at).collect());
            }
        }
    }
    smalls.extend(
        records
            .iter()
            .enumerate()
            .filter(|(_, r)| beside.contains_key(&r.id))
            .filter_map(|(i, r)| Some((r.bucket.as_deref()?, r.key.as_deref()?, i as u32))),
    );
    smalls.sort_unstable();
    // each key's first write: the finding counts objects, not PUTs
    smalls.dedup_by(|a, b| (a.0, a.1) == (b.0, b.1));
    if !any && !smalls.is_empty() {
        let mut apart = apart(ctx, smalls.iter().map(|s| (s.0, s.1)).collect());
        // (one that is tagged, or whose tags are asked, is looked after alone)
        let tags = |r: &&Record| r.kind.ends_with("ObjectTagging");
        apart.extend(ctx.records.iter().filter(tags).map(place_of));
        // (nor one that holds nothing: all it says is its name)
        smalls.retain(|&(b, k, i)| {
            let r = &records[i as usize];
            !apart.contains(&(b, k))
                && !by_itself(r)
                && (of_table(k) || !(an_id(k) || a_file(k)))
                && (r.kind != "PutObject" || r.request_bytes.get() != Some(0))
        });
    }
    // of a kind: ten or more in one folder (`out/0001.json` …), or of one
    // shape of key once what changes from one to the next is taken out
    // (`out/part-{n}/rec.json`, a folder each); a few configuration files
    // side by side are no small-file problem
    let least = ctx.at(SMALL_KIND, 2);
    let shapes: Vec<String> = smalls.iter().map(|s| crate::profile::stable(s.1)).collect();
    let mut in_folder: HashMap<(&str, &str), usize> = HashMap::new();
    let mut of_shape: HashMap<(&str, &str), usize> = HashMap::new();
    for (s, shape) in smalls.iter().zip(&shapes) {
        *in_folder.entry((s.0, folder_of(s.1))).or_default() += 1;
        *of_shape.entry((s.0, shape.as_str())).or_default() += 1;
    }
    // a file of a name of its own beside the many of one shape (a
    // `_state.json` in a folder of parts) is not one of them
    let mut shaped: HashMap<(&str, &str, &str), usize> = HashMap::new();
    for (s, shape) in smalls.iter().zip(&shapes) {
        *shaped
            .entry((s.0, folder_of(s.1), shape.as_str()))
            .or_default() += 1;
    }
    let mut mostly: HashSet<(&str, &str)> = HashSet::new();
    for ((b, folder, _), n) in &shaped {
        if *n >= least && n * 2 > in_folder[&(*b, *folder)] {
            mostly.insert((b, folder));
        }
    }
    // each in its folder's group when the folder has enough, else its shape's
    let mut groups: std::collections::BTreeMap<(&str, bool, &str), Vec<u32>> = Default::default();
    for (s, shape) in smalls.iter().zip(&shapes) {
        let folder = (s.0, folder_of(s.1));
        if mostly.contains(&folder) && shaped[&(s.0, folder.1, shape.as_str())] == 1 {
            continue;
        }
        if in_folder[&folder] >= least {
            groups.entry((s.0, false, folder.1)).or_default().push(s.2);
        } else if of_shape[&(s.0, shape.as_str())] >= least {
            groups
                .entry((s.0, true, shape.as_str()))
                .or_default()
                .push(s.2);
        }
    }
    let (mut put_ids, mut put_saved, mut put_bytes) = (Vec::new(), Vec::new(), 0u64);
    let mut put_objects = 0usize;
    let mut table_files = 0usize;
    let mut written_to: Option<String> = None;
    let mut put_buckets: Vec<&str> = Vec::new();
    let paired = match any || groups.is_empty() {
        true => HashSet::new(),
        false => one_from_one(ctx),
    };
    for ((b, a_folder_each, _), mut firsts) in groups {
        firsts.sort_unstable();
        // records of one body, sent when they were all at hand: not files
        // that came one by one, nor each filed in a folder of its own
        if !any {
            let key = |i: &u32| records[*i as usize].key.as_deref().unwrap_or("");
            let table = firsts.iter().any(|i| of_table(key(i)));
            // (`claims/C-17/open/2.json`: under who it is of, by its number)
            let names: HashSet<&str> = (firsts.iter())
                .map(|i| key(i).rsplit('/').next().unwrap_or(""))
                .collect();
            let filed = a_folder_each && names.len() > 1;
            let pairs = firsts.iter().filter(|i| paired.contains(&(b, key(i))));
            let made = pairs.count() * 2 > firsts.len();
            if !table && (filed || made || as_it_comes(ctx, &firsts)) {
                continue;
            }
        }
        let keys = firsts.len();
        let bytes: u64 = firsts
            .iter()
            .filter_map(|i| records[*i as usize].request_bytes.get())
            .sum();
        let keep = (bytes.div_ceil(SMALL) as usize).max(1);
        if keys < 2 || keys <= keep {
            continue;
        }
        let ids: Vec<u64> = firsts.iter().map(|i| records[*i as usize].id).collect();
        put_objects += ids.len();
        table_files += firsts
            .iter()
            .filter(|i| of_table(records[**i as usize].key.as_deref().unwrap_or("")))
            .count();
        put_saved.extend_from_slice(&ids[keep..]);
        for (i, id) in ids.iter().enumerate() {
            let with = beside.get(id).into_iter().flatten().copied();
            if i >= keep {
                put_saved.extend(with.clone());
            }
            put_ids.extend(with);
        }
        put_ids.extend(ids);
        put_bytes += bytes;
        for i in &firsts {
            let k = records[*i as usize].key.as_deref().unwrap_or("");
            written_to = Some(common_folder(written_to, &format!("{b}/{}", folder_of(k))));
        }
        put_buckets.push(b);
    }
    drop(smalls);
    put_ids.sort_unstable();
    put_saved.sort_unstable();
    // many, a fifth of what the run's requests cost or more
    let puts_found = if any {
        !put_saved.is_empty()
    } else {
        (put_ids.len() >= SMALL_LEAST || table_files >= TABLE_FILES)
            && ctx.cost_of(&put_ids) * 5.0 >= run_cost
            && ctx.worth(&put_saved)
    };
    // two findings of one kind: each is fixed on its own
    if puts_found {
        let mut found = info(
            p(
                "obs.small",
                &[
                    ("n", put_objects.to_string()),
                    ("size", human(put_bytes)),
                    (
                        "prefix",
                        written_to.filter(|d| !d.is_empty()).unwrap_or("/".into()),
                    ),
                ],
            ),
            ctx.of_records(&mut put_ids.iter().copied()),
        );
        // stored in Intelligent-Tiering: under 128 KiB, never tiered down
        if let Some(how) = tiered(ctx, &put_ids) {
            found.phrases.push(p(how, &[]));
            found.text = crate::phrase::en(&found.phrases);
        }
        out.push(
            found
                .weigh(put_ids.len(), put_saved.len(), total)
                .saving_of(put_saved)
                // packed, the same bytes are uploaded in fewer writes
                .keeping_bytes()
                .across(put_buckets),
        );
    }
}

/// The class a write without `x-amz-storage-class` is stored in, by
/// bucket, where the run shows it (S3's bucket default storage class,
/// 2026-11-29): a `PutBucketDefaultStorageClass` the store took, or a read
/// whose answer named the class (none: STANDARD) of a key the run had
/// written without one. The last the run shows, for each bucket.
pub(super) fn default_classes(records: &[Record]) -> HashMap<&str, &str> {
    const CLASS: &str = "x-amz-storage-class";
    let mut in_time: Vec<&Record> = records.iter().filter(|r| !r.is_error()).collect();
    in_time.sort_by_key(|r| (r.time, r.id));
    let mut out: HashMap<&str, &str> = HashMap::new();
    // each key's last write, whether it named a class
    let mut written: HashMap<(&str, &str), bool> = HashMap::new();
    for r in in_time {
        let Some(b) = r.bucket.as_deref() else {
            continue;
        };
        match (r.kind.as_str(), r.key.as_deref()) {
            ("PutBucketDefaultStorageClass", _) => {
                let body = r.rare().request_body.as_deref().unwrap_or("");
                if body.contains("INTELLIGENT_TIERING") {
                    out.insert(b, "INTELLIGENT_TIERING");
                } else if body.contains("STANDARD") {
                    out.insert(b, "STANDARD");
                }
            }
            ("PutObject" | "CopyObject" | "CreateMultipartUpload", Some(k)) => {
                written.insert((b, k), header(r, CLASS).is_some());
            }
            ("GetObject" | "HeadObject", Some(k)) if written.get(&(b, k)) == Some(&false) => {
                let class = match response_header(r, CLASS) {
                    Some(c) if c.eq_ignore_ascii_case("INTELLIGENT_TIERING") => {
                        "INTELLIGENT_TIERING"
                    }
                    Some(c) if c.eq_ignore_ascii_case("STANDARD") => "STANDARD",
                    Some(_) => continue,
                    // S3 names no class of a Standard object
                    None => "STANDARD",
                };
                out.insert(b, class);
            }
            _ => {}
        }
    }
    out
}

/// Whether most of the small objects of `ids` (PUTs) went to
/// Intelligent-Tiering, which never moves an object under 128 KiB to a
/// cheaper tier: asked for (`x-amz-storage-class`), or the bucket's
/// default ([`default_classes`]). The note it adds to `obs.small`.
fn tiered(ctx: &Ctx, ids: &[u64]) -> Option<&'static str> {
    let defaults = default_classes(ctx.records);
    let (mut asked, mut by_default) = (0usize, 0usize);
    for r in ids.iter().filter_map(|id| ctx.by_id.get(id)) {
        match header(r, "x-amz-storage-class") {
            Some(c) if c.eq_ignore_ascii_case("INTELLIGENT_TIERING") => asked += 1,
            Some(_) => {}
            None => {
                let b = r.bucket.as_deref().unwrap_or("");
                by_default += (defaults.get(b) == Some(&"INTELLIGENT_TIERING")) as usize;
            }
        }
    }
    if (asked + by_default) * 2 < ids.len().max(1) {
        return None;
    }
    Some(if asked >= by_default {
        "obs.small.tiering.asked"
    } else {
        "obs.small.tiering.default"
    })
}

/// The run's uploads in parts: how many parts each stored, its bytes,
/// whether it completed, its requests.
pub(super) fn uploads(ctx: &Ctx) -> Vec<(usize, u64, bool, Vec<u64>)> {
    let records = ctx.records;
    let by_id = &ctx.by_id;
    // the uploads in parts, each by its upload id: its parts stored (a part
    // retried is one part, its bytes those of its last answered upload),
    // whether it completed, its requests
    type Upload<'a> = (HashMap<&'a str, u64>, bool, Vec<u64>);
    let mut uploads: HashMap<&str, Upload> = HashMap::new();
    for r in records {
        if let Some(id) = query(r, "uploadId") {
            let u = uploads.entry(id).or_default();
            if r.kind == "UploadPart" && !r.is_error() {
                u.0.insert(
                    query(r, "partNumber").unwrap_or(""),
                    r.request_bytes.get().unwrap_or(0),
                );
            }
            u.1 |= r.kind == "CompleteMultipartUpload" && !r.is_error();
            u.2.push(r.id);
        }
    }
    // each upload began with a CreateMultipartUpload (`?uploads`, no upload
    // id): the creates of a key go to its uploads in order, each the earliest
    // left before the upload's first part
    let mut uploads: Vec<(usize, u64, bool, Vec<u64>)> = uploads
        .into_values()
        .map(|(parts, done, ids)| (parts.len(), parts.values().sum(), done, ids))
        .collect();
    {
        use std::collections::VecDeque;
        let at = &by_id;
        let mut creates: HashMap<(Option<&str>, Option<&str>), VecDeque<&Record>> = HashMap::new();
        let mut sorted: Vec<&Record> = records
            .iter()
            .filter(|r| r.kind == "CreateMultipartUpload" && !r.is_error())
            .collect();
        sorted.sort_by_key(|r| (r.time, r.id));
        for r in sorted {
            creates
                .entry((r.bucket.as_deref(), r.key.as_deref()))
                .or_default()
                .push_back(r);
        }
        let mut order: Vec<(chrono::DateTime<chrono::Utc>, usize)> = uploads
            .iter()
            .enumerate()
            .filter_map(|(i, u)| {
                let first =
                    u.3.iter()
                        .filter_map(|id| at.get(id))
                        .min_by_key(|r| (r.time, r.id))?;
                Some((first.time, i))
            })
            .collect();
        order.sort();
        for (t, i) in order {
            let Some(first) = uploads[i]
                .3
                .iter()
                .filter_map(|id| at.get(id))
                .min_by_key(|r| (r.time, r.id))
            else {
                continue;
            };
            if let Some(q) = creates.get_mut(&(first.bucket.as_deref(), first.key.as_deref()))
                && q.front().is_some_and(|c| c.time <= t)
            {
                let c = q.pop_front().expect("a create in front");
                uploads[i].3.push(c.id);
            }
        }
    }
    uploads
}

/// Small files uploaded in parts (`obs.small.parts`).
pub(super) fn parts(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let total = ctx.total;
    let by_id = &ctx.by_id;
    let uploads = uploads(ctx);
    let small: Vec<&(usize, u64, bool, Vec<u64>)> = uploads
        .iter()
        .filter(|(parts, bytes, done, _)| *done && *parts == 1 && *bytes < 5 * 1024 * 1024)
        .filter(|u| !u.3.iter().any(|id| claims.table.contains(id)))
        .collect();
    // small files uploaded in parts: 3 requests where 1 PUT would do
    let parts_found = small.len() >= ctx.at(3, 1);
    let parts_ids: Vec<u64> = small.iter().flat_map(|u| u.3.iter().copied()).collect();
    // one PUT for each: the rest of each upload's requests go
    let parts_saved: Vec<u64> = parts_ids
        .iter()
        .copied()
        .filter(|id| by_id.get(id).is_some_and(|r| r.kind != "UploadPart"))
        .collect();
    if parts_found {
        out.push(
            info(
                p("obs.small.parts", &[("n", small.len().to_string())]),
                ctx.of_records(&mut parts_ids.iter().copied()),
            )
            .weigh(parts_ids.len(), parts_saved.len(), total)
            .saving_of(parts_saved),
        );
    }
}

/// Many small objects each read whole (`obs.smallreads`).
pub(super) fn reads(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let any = ctx.any;
    let total = ctx.total;
    // many small objects each read whole: an ML loader over images, one
    // GET a sample. Sharded into files of [`SHARD`], as many reads as
    // their bytes fill (a key read again is `obs.hot`'s: each key once)
    // (by index: a run's objects each read once are as many reads)
    let place = |i: &u32| place_of(&records[*i as usize]);
    let mut small: Vec<u32> = gets(records)
        .filter(|(_, r)| {
            !ranged(r)
                && query(r, "partNumber").is_none()
                && r.response_bytes.get().is_some_and(|b| b < SMALL_READ)
        })
        .map(|(i, _)| i as u32)
        .collect();
    // (of a log, those of each sender that reads them as a batch does: one
    // now and then is what somebody asked it for, and no pack's to answer)
    if !any && super::when::of_a_log(records) {
        let mut of: HashMap<Option<String>, (usize, i64, i64)> = HashMap::new();
        let who = |i: &u32| sonde_proxy::callers::caller(&records[*i as usize]);
        for i in &small {
            let at = start_us(&records[*i as usize]);
            let s = of.entry(who(i)).or_insert((0, at, at));
            *s = (s.0 + 1, s.1.min(at), s.2.max(at));
        }
        small.retain(|i| {
            let (n, from, to) = of[&who(i)];
            n as f64 >= (to - from) as f64 / 1e6
        });
    }
    small.sort_unstable_by_key(|i| (place(i), *i));
    small.dedup_by(|a, b| place(a) == place(b));
    let small_bytes: u64 = small
        .iter()
        .map(|&i| records[i as usize].response_bytes.get().unwrap_or(0))
        .sum();
    let keep = (small_bytes.div_ceil(SHARD) as usize).max(1);
    let found = if any {
        small.len() > keep
    } else {
        small.len() >= 500 && small.len() * 5 >= total && small.len() > keep
    };
    if found {
        let mut ids: Vec<u64> = small.iter().map(|&i| records[i as usize].id).collect();
        ids.sort_unstable();
        let saved = ids[keep..].to_vec();
        let under = small.iter().fold(None, |u, i| {
            let (b, k) = place(i);
            Some(common_folder(u, &format!("{b}/{k}")))
        });
        out.push(
            info(
                p(
                    "obs.smallreads",
                    &[
                        ("n", small.len().to_string()),
                        ("size", human(small_bytes)),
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
            // the shards hold every sample: as many bytes are read
            .keeping_bytes()
            .across(small.iter().map(|i| place(i).0)),
        );
    }
}
