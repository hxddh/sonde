use super::*;

/// The writes a read of a key can be written back by: a PUT, an upload in
/// parts completed onto it, a copy onto it.
fn writes_back(r: &Record) -> bool {
    matches!(
        r.kind.as_str(),
        "PutObject" | "CompleteMultipartUpload" | "CopyObject"
    )
}

/// Who wrote a request, as far as a run tells writers apart: its process's
/// SDK and version (its user agent) and, from an imported log, who sent it.
fn writer(r: &Record) -> (Option<&str>, Option<&str>) {
    (header(r, "user-agent"), r.rare().requester.as_deref())
}

/// A key read and written back with no condition (`obs.rmw`): a warning
/// when the run shows more than one writer of a key so (a write-back sent
/// before the read it writes back was answered, reads of it from two
/// places in the code or two processes before one writes it back, or
/// writers of it of two processes, as their user agents or a log's
/// requesters say); with one writer it is safe, and said as such
/// (`obs.rmw.one`, info). A PUT, an upload completed onto it and a copy
/// onto it each write it back.
pub(super) fn rmw(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    // a key read and then written back with no condition (If-Match): a write
    // by another between the read and this one is lost
    #[derive(Default)]
    struct Key<'r> {
        /// The read of it since its last write, and when it ended.
        read: Option<(u64, i64)>,
        /// Who read it since its last write, and from where in the code.
        readers: HashSet<((Option<&'r str>, Option<&'r str>), Option<String>)>,
        /// The cycles found, the records taken as they were sent.
        ids: Vec<u64>,
        /// Its writes' writers.
        writers: HashSet<(Option<&'r str>, Option<&'r str>)>,
        /// A cycle of it overlapped another, or a read came between another
        /// read and its write.
        interleaved: bool,
    }
    let mut of_key: HashMap<(&str, &str), Key> = records
        .iter()
        .filter(|r| writes_back(r) && !r.is_error())
        .filter_map(|r| Some(((r.bucket.as_deref()?, r.key.as_deref()?), Key::default())))
        .collect();
    if !of_key.is_empty() {
        let mut sent: Vec<&Record> = records.iter().filter(|r| !r.is_error()).collect();
        sent.sort_by_key(|r| (crate::profile::start_us(r), r.id));
        for r in sent {
            let get = r.kind == "GetObject";
            if !get && !writes_back(r) {
                continue;
            }
            let (Some(b), Some(k)) = (r.bucket.as_deref(), r.key.as_deref()) else {
                continue;
            };
            let Some(key) = of_key.get_mut(&(b, k)) else {
                continue;
            };
            if get {
                if header(r, "range").is_none() {
                    key.readers
                        .insert((writer(r), sonde_proxy::callers::caller(r)));
                    key.read = Some((r.id, crate::profile::end_us(r)));
                }
                continue;
            }
            key.writers.insert(writer(r));
            // (a copy's conditions on its source, `x-amz-copy-source-if-*`,
            // are not on what it writes over)
            if let Some((got, ended)) = key.read.take()
                && header(r, "if-match").is_none()
                && header(r, "if-none-match").is_none()
            {
                // reads of it from two places since its last write, or the
                // write sent before the read it writes back ended
                if key.readers.len() > 1 || crate::profile::start_us(r) < ended {
                    key.interleaved = true;
                }
                key.ids.extend([got, r.id]);
            }
            key.readers.clear();
        }
    }
    let mut cycles: Vec<(String, Vec<u64>, bool)> = of_key
        .into_iter()
        .filter(|(_, key)| !key.ids.is_empty())
        .map(|((b, k), key)| {
            let several = key.interleaved || key.writers.len() > 1;
            (format!("{b}/{k}"), key.ids, several)
        })
        .collect();
    let n: usize = cycles.iter().map(|c| c.1.len() / 2).sum();
    if n >= ctx.at(3, 1) {
        // the key with more than one writer first, then the most written back
        cycles.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(b.1.len().cmp(&a.1.len()))
                .then(a.0.cmp(&b.0))
        });
        let key = cycles[0].0.clone();
        let several = cycles[0].2;
        // (the key read and written back the most is one bucket's this
        // run and another's the next: the finding is about all of them)
        let buckets: BTreeSet<String> = cycles
            .iter()
            .filter_map(|c| c.0.split_once('/').map(|(b, _)| b.to_string()))
            .collect();
        let mut ids: Vec<u64> = cycles.into_iter().flat_map(|c| c.1).collect();
        ids.sort_unstable();
        let t = p(
            if several { "obs.rmw" } else { "obs.rmw.one" },
            &[("key", key), ("n", n.to_string()), ("s", plural(n))],
        );
        let eps = ctx.of_records(&mut ids.iter().copied());
        // a warning when another writer's change is lost, which is wrong, not
        // slow; with one writer, safe as it is
        let o = if several { warn(t, eps) } else { info(t, eps) };
        out.push(
            o.weigh(ids.len(), 0, total)
                .across(buckets.iter().map(String::as_str)),
        );
    }
}
