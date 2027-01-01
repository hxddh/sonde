use std::collections::BTreeMap;

use super::said::{At, at, shared};
use super::when::{clock, of_a_log};
use super::*;
use crate::profile::{end_us, start_us};
use crate::publish::writes_object;

// a failure that happened (56.0): what the run asked the store to do, was
// refused for good, and was never done

/// A log's failures are the ones of many programs: a few are always there.
/// Those of one sender are said where an hour had this many...
const HOUR: usize = 5;
/// ...and they were this share of what it asked (one in so many).
const SHARE: usize = 20;
/// And at the least this many in the log.
const LOG: usize = 10;

/// Whether the store refused a request for what it is: sent again as it is,
/// or beside others, it is refused again.
pub(super) fn refused(r: &Record) -> bool {
    crate::summary::is_failure(r)
        && !sondes_fault(r)
        && !crate::episode::retryable(r)
        && r.status.is_some_and(|s| s >= 300)
}

/// Whether a failed request is an answer its sender asked for, or one that
/// leaves nothing undone: a condition not met, a bucket or an upload there
/// already or gone, a read past an object's end.
fn answered(r: &Record) -> bool {
    let code = crate::episode::code_of(r);
    match r.status {
        Some(412) | Some(416) => true,
        Some(409) => {
            r.kind == "CreateBucket"
                || header(r, "if-match").is_some()
                || header(r, "if-none-match").is_some()
        }
        Some(404) => match r.kind.as_str() {
            "DeleteObject" | "AbortMultipartUpload" | "DeleteBucket" => true,
            "UploadPart" | "UploadPartCopy" => code == Some("NoSuchUpload"),
            _ => false,
        },
        _ => false,
    }
}

fn reads(r: &Record) -> bool {
    r.kind == "GetObject" || reqlog::is_listing(&r.kind)
}

/// Whether it is one of those said: a read of an object or a listing, or
/// what changes the store. (What only asks about a bucket or an object, a
/// HEAD or its tags, is a question: its answer is no.)
fn of_kind(r: &Record) -> bool {
    reads(r) || (is_write(r) && r.kind != "AbortMultipartUpload")
}

/// What a request is about: an object, or a bucket.
fn about(r: &Record) -> At<'_> {
    (
        r.bucket.as_deref().unwrap_or(""),
        r.key.as_deref().unwrap_or(""),
    )
}

/// What a request of the same under another name would be: a read, or a
/// write of the same size, of an object of that name in another folder or
/// bucket; a copy of the same object.
fn elsewhere(r: &Record) -> Option<(bool, String, Option<u64>)> {
    if r.kind == "CopyObject" {
        return Some((false, header(r, "x-amz-copy-source")?.to_string(), None));
    }
    let k = r.key.as_deref()?;
    let name = k[folder_of(k).len()..].to_string();
    let bytes = r.request_bytes.get().filter(|_| !reads(r));
    (name.len() > 1).then_some((reads(r), name, bytes))
}

/// Who sent it: the program's function, or a log's requester.
fn who(r: &Record) -> Option<String> {
    sonde_proxy::callers::edit_place(r)
        .as_deref()
        .map(crate::detect::serial::unlined)
        .or_else(|| sonde_proxy::callers::caller(r))
}

/// The key a copy reads, where its header says it.
fn copied_from(r: &Record) -> Option<(String, String)> {
    let from = header(r, "x-amz-copy-source")?;
    let from = from.split('?').next()?.trim_start_matches('/');
    let (b, k) = from.split_once('/')?;
    Some((b.to_string(), sonde_proxy::callers::unescape(k)))
}

/// Whether a batch delete was answered 200 and left keys standing.
fn not_deleted(r: &Record) -> bool {
    r.kind == "DeleteObjects" && !r.is_error() && {
        let left = r.not_deleted();
        left.unnamed || !left.keys.is_empty()
    }
}

/// The last of three writes or more of one body refused by `If-Match` on
/// one ETag, each sent after the one before was refused (56.0): sent again
/// as it was, it can only be refused. (Two writers that lose to a third are
/// refused on one ETag too, once each.)
fn on_the_same_etag(records: &[Record]) -> HashSet<u64> {
    let mut asked: HashMap<(At, &str, Option<u64>), Vec<&Record>> = HashMap::new();
    for r in records.iter().filter(|r| r.status == Some(412)) {
        if is_write(r)
            && let Some(on) = header(r, "if-match")
        {
            let body = r.request_bytes.get();
            asked.entry((about(r), on, body)).or_default().push(r);
        }
    }
    let mut last = HashSet::new();
    for mut of in asked.into_values() {
        of.sort_unstable_by_key(|r| start_us(r));
        let after = of.windows(2).all(|w| end_us(w[0]) <= start_us(w[1]));
        if let (true, true, Some(r)) = (of.len() > 2, after, of.last()) {
            last.insert(r.id);
        }
    }
    last
}

/// Requests that failed for good while the program went on (`obs.failed`,
/// `obs.failed.read`): writes that were never made, reads never answered.
/// One that was made in the end is none (sent again, by any code, or under
/// another name or in another bucket), nor an answer ([`answered`]).
/// How the program ended, and that it said so itself, is the run's header's
/// ([`crate::episode::observations_of`]).
pub(super) fn failed(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let same = on_the_same_etag(records);
    let open = |r: &Record| {
        of_kind(r)
            && !sondes_fault(r)
            // (sonde's own policy, not the store)
            && !crate::episode::refused(r)
            && (not_deleted(r)
                || (crate::summary::is_failure(r) && (!answered(r) || same.contains(&r.id))))
    };
    if !records.iter().any(open) {
        return;
    }
    let gave_up = crate::signals::gave_up(records);
    let log = of_a_log(records);
    let mut lost: Vec<u32> = (0..records.len() as u32)
        .filter(|i| {
            let r = &records[*i as usize];
            (gave_up[*i as usize] || not_deleted(r)) && open(r)
        })
        .collect();
    if lost.is_empty() {
        return;
    }
    // done in the end: what it is about was written (or deleted, or read)
    // after it, by any request that does
    let mut done_at: HashMap<(At, u8), i64> = HashMap::new();
    let sort = |r: &Record| -> u8 {
        match r.kind.as_str() {
            _ if r.kind == "GetObject" => 0,
            _ if reqlog::is_listing(&r.kind) => 1,
            "PutObject"
            | "CopyObject"
            | "CompleteMultipartUpload"
            | "UploadPart"
            | "UploadPartCopy"
            | "CreateMultipartUpload" => 2,
            _ if r.method == "DELETE" || r.kind == "DeleteObjects" => 3,
            _ => 4,
        }
    };
    for i in &lost {
        let r = &records[*i as usize];
        done_at.insert((about(r), sort(r)), i64::MIN);
    }
    // the same under another name ([`elsewhere`]), and what a failed copy read
    let mut others: HashMap<_, i64> = HashMap::new();
    let mut sources: HashMap<(String, String), i64> = HashMap::new();
    for i in &lost {
        let r = &records[*i as usize];
        if let Some(e) = elsewhere(r) {
            others.insert(e, i64::MIN);
        }
        if r.status == Some(404)
            && let Some(from) = copied_from(r)
        {
            sources.insert(from, i64::MAX);
        }
    }
    for r in records.iter().filter(|r| !r.is_error() && !not_deleted(r)) {
        let (at, by) = (start_us(r), about(r));
        // (an upload begun, or a part of it, is no object yet)
        let whole = sort(r) != 2 || writes_object(r);
        if whole && let Some(t) = done_at.get_mut(&(by, sort(r))) {
            *t = (*t).max(at);
        }
        if (writes_object(r) || r.kind == "GetObject")
            && let Some(e) = elsewhere(r)
            && let Some(t) = others.get_mut(&e)
        {
            *t = (*t).max(at);
        }
        if !sources.is_empty() {
            let key = (by.0.to_string(), by.1.to_string());
            if let Some(t) = sources.get_mut(&key) {
                *t = (*t).min(at);
            }
        }
    }
    lost.retain(|i| {
        let r = &records[*i as usize];
        let (ended, by) = (end_us(r), about(r));
        // (of a log, another's read of it later is no answer to this one)
        if log && reads(r) {
            return true;
        }
        if done_at[&(by, sort(r))] >= ended {
            return false;
        }
        // (under another name, or from another bucket: a fallback)
        if sort(r) != 3 && elsewhere(r).is_some_and(|e| others.get(&e).is_some_and(|t| *t >= ended))
        {
            return false;
        }
        // a copy of what was there and is gone: another took it first. One
        // whose source is not known says nothing
        if r.kind == "CopyObject" && crate::episode::code_of(r) != Some("NoSuchBucket") {
            return r.status != Some(404)
                || copied_from(r)
                    .is_some_and(|from| sources.get(&from).is_none_or(|t| *t >= start_us(r)));
        }
        true
    });
    // one finding a sender, what it was about and why
    #[derive(Default)]
    struct Of<'a> {
        ids: Vec<u32>,
        keys: BTreeSet<At<'a>>,
    }
    let mut groups: BTreeMap<(bool, Option<String>, &str, String), Of> = BTreeMap::new();
    for i in lost {
        let r = &records[i as usize];
        let why = match not_deleted(r) {
            true => "200, with keys it did not delete".to_string(),
            false => crate::retried::failed_as(r),
        };
        let g = groups
            .entry((reads(r), who(r), r.bucket.as_deref().unwrap_or(""), why))
            .or_default();
        g.ids.push(i);
        match not_deleted(r) {
            true => (r.not_deleted().keys.iter()).for_each(|k| {
                g.keys.insert((r.bucket.as_deref().unwrap_or(""), k));
            }),
            false => g.keys.extend(at(r).or(Some(about(r)))),
        }
    }
    // all that each of those asked, of the same kind (one look at the records,
    // however many groups there are)
    let mut all: HashMap<(bool, Option<String>, &str), Vec<u32>> = (groups.keys())
        .map(|(read, by, bucket, _)| ((*read, by.clone(), *bucket), Vec::new()))
        .collect();
    let of_these: HashSet<(bool, &str)> = groups.keys().map(|g| (g.0, g.2)).collect();
    for (i, r) in records.iter().enumerate() {
        let bucket = about(r).0;
        if of_these.contains(&(reads(r), bucket))
            && of_kind(r)
            && !sondes_fault(r)
            && let Some(ids) = all.get_mut(&(reads(r), who(r), bucket))
        {
            ids.push(i as u32);
        }
    }
    for ((read, by, bucket, why), mut g) in groups {
        // (a log's throttling is `obs.throttled`'s, of every sender; a
        // request with no sender is a stranger's)
        if log && (why.starts_with("503") || by.is_none() || (!ctx.any && g.ids.len() < LOG)) {
            continue;
        }
        let prefix = shared(g.keys.iter().copied());
        // what of the same it asked there in all
        let under = prefix.trim_end_matches('/');
        let mut asked: Vec<u32> = (all.get(&(read, by.clone(), bucket)).into_iter().flatten())
            .copied()
            .filter(|i| is_under(about(&records[*i as usize]), under))
            .collect();
        let when = |i: &u32| start_us(&records[*i as usize]);
        asked.sort_by_key(when);
        g.ids.sort_by_key(when);
        if log && !ctx.any {
            keep_bad_hours(&mut g.ids, &asked, &when);
            if g.ids.len() < LOG {
                continue;
            }
        }
        let (Some(first), Some(last)) = (g.ids.first(), g.ids.last()) else {
            continue;
        };
        let n = g.ids.len();
        let failed: HashSet<u32> = g.ids.iter().copied().collect();
        let fine = |i: &&u32| !failed.contains(i) && !records[**i as usize].is_error();

        let before = asked.iter().filter(fine).any(|i| when(i) < when(first));
        let after = asked.iter().filter(fine).any(|i| when(i) > when(last));
        let between = (asked.iter().filter(fine))
            .filter(|i| when(i) > when(first) && when(i) < when(last))
            .count();
        let mut o = warn(
            p(
                if read {
                    "obs.failed.read"
                } else {
                    "obs.failed"
                },
                &[
                    ("n", n.to_string()),
                    ("of", asked.len().max(n).to_string()),
                    ("s", plural(asked.len().max(n))),
                    ("why", why),
                    ("prefix", prefix),
                    ("place", by.unwrap_or_default()),
                ],
            ),
            ctx.of_records(&mut g.ids.iter().map(|i| records[*i as usize].id)),
        )
        .weigh(n, 0, ctx.total)
        .across([bucket]);
        // from when, and whether it came back
        if n >= 3 && before && between * 10 <= n {
            let start = records.iter().map(start_us).min().unwrap_or(0);
            let said = |us: i64| match log {
                true => clock(us),
                false => sonde_fmt::duration((us - start) as f64 / 1000.0),
            };
            let (from, to) = (said(when(first)), said(when(last)));
            o.phrases.push(match after {
                true => p("obs.failed.until", &[("from", from), ("to", to)]),
                false => p("obs.failed.since", &[("from", from)]),
            });
            o.text = crate::phrase::en(&o.phrases);
        }
        out.push(o);
    }
}

/// A log's requests answered with an error of the store's own (500, 502,
/// 504) through an hour or more, of every sender (`obs.failed.store`): most
/// are sent again and answered, and none of them says it.
pub(super) fn of_the_store(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    if !of_a_log(records) {
        return;
    }
    let broke = |r: &Record| matches!(r.status, Some(500 | 502 | 504)) && !sondes_fault(r);
    let mut buckets: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    for (i, r) in records.iter().enumerate().filter(|(_, r)| broke(r)) {
        let b = r.bucket.as_deref().unwrap_or("");
        buckets.entry(b).or_default().push(i as u32);
    }
    for (bucket, mut ids) in buckets {
        let asked: Vec<u32> = (0..records.len() as u32)
            .filter(|i| records[*i as usize].bucket.as_deref().unwrap_or("") == bucket)
            .collect();
        let when = |i: &u32| start_us(&records[*i as usize]);
        keep_bad_hours(&mut ids, &asked, &when);
        if ids.len() < LOG {
            continue;
        }
        ids.sort_by_key(when);
        let (from, to) = (when(&ids[0]), when(&ids[ids.len() - 1]));
        let of = (asked.iter())
            .filter(|i| (from..=to).contains(&when(i)))
            .count();
        let after = asked.iter().any(|i| when(i) > to + 600_000_000);
        let who: BTreeSet<String> = (ids.iter())
            .filter_map(|i| sonde_proxy::callers::caller(&records[*i as usize]))
            .collect();
        let mut codes: BTreeMap<String, usize> = BTreeMap::new();
        for i in &ids {
            let code = crate::retried::failed_as(&records[*i as usize]);
            *codes.entry(code).or_default() += 1;
        }
        let why = codes.into_iter().max_by_key(|c| c.1).map(|c| c.0);
        let mut o = warn(
            p(
                "obs.failed.store",
                &[
                    ("n", ids.len().to_string()),
                    ("of", of.to_string()),
                    ("key", bucket.to_string()),
                    ("why", why.unwrap_or_default()),
                    ("who", who.len().to_string()),
                    ("s", plural(who.len())),
                ],
            ),
            ctx.of_records(&mut ids.iter().map(|i| records[*i as usize].id)),
        )
        .weigh(ids.len(), 0, ctx.total);
        o.phrases.push(match after {
            true => p(
                "obs.failed.until",
                &[("from", clock(from)), ("to", clock(to))],
            ),
            false => p("obs.failed.from", &[("from", clock(from))]),
        });
        o.text = crate::phrase::en(&o.phrases);
        out.push(o);
    }
}

/// Whether a bucket's key is under `prefix` (`bucket/folder`), as
/// [`place`] says them.
fn is_under((bucket, key): At, prefix: &str) -> bool {
    match prefix.strip_prefix(bucket) {
        Some("") => true,
        Some(rest) => (rest.strip_prefix('/')).is_some_and(|folder| key.starts_with(folder)),
        None => bucket.starts_with(prefix),
    }
}

/// Of a log's failures, those of the hours that had many: [`HOUR`], and one
/// in [`SHARE`] of what was asked.
fn keep_bad_hours(ids: &mut Vec<u32>, asked: &[u32], when: &dyn Fn(&u32) -> i64) {
    let hour = |i: &u32| when(i).div_euclid(3_600_000_000);
    let count = |of: &[u32]| {
        let mut n: HashMap<i64, usize> = HashMap::new();
        for i in of {
            *n.entry(hour(i)).or_default() += 1;
        }
        n
    };
    let (failed, all) = (count(ids), count(asked));
    ids.retain(|i| {
        let n = failed[&hour(i)];
        n >= HOUR && n * SHARE >= all.get(&hour(i)).copied().unwrap_or(0)
    });
}
