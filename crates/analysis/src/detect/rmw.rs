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
/// before the read it writes back was answered, a read of it while another
/// waits for its write (two cycles overlapping, as threads of one process
/// do), reads of it from two places in the code or two processes before one
/// writes it back, or
/// writers of it of two processes, as their user agents or a log's
/// requesters say); with one writer it is safe, and said as such
/// (`obs.rmw.one`, info). A PUT, an upload completed onto it and a copy
/// onto it each write it back.
pub(super) fn rmw(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let records = ctx.records;
    let total = ctx.total;
    // a key read and then written back with no condition (If-Match): a write
    // by another between the read and this one is lost
    // (one of these for each key written back, a lake's every file: kept
    // small, who read and wrote it as places in `who`)
    #[derive(Default)]
    struct Key {
        /// The read of it since its last write, and when it ended.
        read: Option<(u64, i64)>,
        /// A read before that one no write has written back yet: two
        /// cycles of it overlap (threads of one process, one user agent).
        earlier: Option<u64>,
        /// Who read it since its last write, and from where in the code
        /// (`who`'s); `readers`: more than one did.
        reader: Option<u32>,
        readers: bool,
        /// The cycles found, the records taken as they were sent.
        ids: Vec<u64>,
        /// Who wrote it (`who`'s); `writers`: more than one did.
        writer: Option<u32>,
        writers: bool,
        /// A cycle of it overlapped another, or a read came between another
        /// read and its write.
        interleaved: bool,
    }
    /// A second one seen is "more than one".
    fn saw(one: &mut Option<u32>, many: &mut bool, who: u32) {
        match one {
            Some(w) if *w != who => *many = true,
            Some(_) => {}
            None => *one = Some(who),
        }
    }
    fn at(r: &Record) -> Option<(&str, &str)> {
        Some((r.bucket.as_deref()?, r.key.as_deref()?))
    }
    let mut readers: HashMap<((Option<&str>, Option<&str>), Option<String>), u32> = HashMap::new();
    let mut writers: HashMap<(Option<&str>, Option<&str>), u32> = HashMap::new();
    let mut of_key: HashMap<(&str, &str), Key> = records
        .iter()
        .filter(|r| writes_back(r) && !r.is_error())
        .filter_map(|r| Some(((r.bucket.as_deref()?, r.key.as_deref()?), Key::default())))
        .collect();
    if !of_key.is_empty() {
        let mut sent: Vec<&Record> = records
            .iter()
            .filter(|r| {
                !r.is_error()
                    && (r.kind == "GetObject" || writes_back(r))
                    && at(r).is_some_and(|k| of_key.contains_key(&k))
            })
            .collect();
        sent.sort_by_key(|r| (crate::profile::start_us(r), r.id));
        for r in sent {
            let get = r.kind == "GetObject";
            let Some(key) = at(r).and_then(|k| of_key.get_mut(&k)) else {
                continue;
            };
            if get {
                if header(r, "range").is_none() {
                    let n = readers.len() as u32;
                    let who = *readers
                        .entry((writer(r), sonde_proxy::callers::caller(r)))
                        .or_insert(n);
                    saw(&mut key.reader, &mut key.readers, who);
                    // a read while another waits for its write: whoever
                    // sent them, two cycles of the key overlap
                    if let Some((before, _)) = key.read {
                        key.interleaved = true;
                        key.earlier.get_or_insert(before);
                    }
                    key.read = Some((r.id, crate::profile::end_us(r)));
                }
                continue;
            }
            let n = writers.len() as u32;
            let who = *writers.entry(writer(r)).or_insert(n);
            saw(&mut key.writer, &mut key.writers, who);
            // (a copy's conditions on its source, `x-amz-copy-source-if-*`,
            // are not on what it writes over)
            // (the earliest read waiting is the one it writes back, as far as
            // the run tells; the later stays for the next write)
            let read = match key.earlier.take() {
                Some(got) => Some((got, i64::MIN)),
                None => key.read.take(),
            };
            if let Some((got, ended)) = read
                && header(r, "if-match").is_none()
                && header(r, "if-none-match").is_none()
            {
                // reads of it from two places since its last write, or the
                // write sent before the read it writes back ended
                if key.readers || crate::profile::start_us(r) < ended {
                    key.interleaved = true;
                }
                key.ids.extend([got, r.id]);
            }
            if key.read.is_none() {
                key.reader = None;
                key.readers = false;
            }
        }
    }
    let mut cycles: Vec<(String, Vec<u64>, bool)> = of_key
        .into_iter()
        .filter(|(_, key)| !key.ids.is_empty())
        .map(|((b, k), key)| {
            let several = key.interleaved || key.writers;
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
