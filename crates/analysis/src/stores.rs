//! What a ready-made tool keeps in a bucket in a layout of its own: a
//! restic or kopia repository, a Litestream replica, a ClickHouse disk, a
//! DVC remote, an MLflow run's artifacts. Its requests are grouped as the
//! tool's own operations (a backup, a cleanup, a restore), each layout as
//! the tool's sources and a recording of it say it is.

use std::collections::{BTreeSet, HashMap};

use reqlog::Record;
use sonde_proxy::part::Format;

use crate::episode::{self, Episode, Shape, data_bytes, human, is_write, path_of};
use crate::phrase::{Phrase, p, plural};

/// The stores of a run whose layout is known only by what else is in it:
/// its bucket, whose it is, and its root with the trailing slash.
#[derive(Default)]
pub(crate) struct Stores {
    of: Vec<(Option<String>, Format, String)>,
    /// Whether any path may be MLflow's or DVC's, which each says itself:
    /// asked of every request of a run, most of which have none.
    by_path: bool,
}

/// A store: the tool, its bucket and its root.
pub(crate) type Store<'a> = (Format, Option<&'a str>, &'a str);

/// `n` hex digits, as every tool here writes them.
fn hex(s: &str, n: usize) -> bool {
    s.len() == n && (s.bytes()).all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

/// `path` without its last `n` segments, with its trailing slash.
fn above(path: &str, n: usize) -> &str {
    let mut end = path.len();
    for _ in 0..n {
        end = path[..end].rfind('/').unwrap_or(0);
    }
    if end == 0 { "" } else { &path[..=end] }
}

/// The folders of a restic repository (restic's `internal/backend/layout`).
const RESTIC: &[&str] = &["keys", "locks", "snapshots", "index", "data"];

/// What a file of a restic repository is, by its path in it: its folder,
/// where its name is the hash its data is held under.
fn restic(rest: &str) -> Option<&str> {
    let mut segs = rest.split('/');
    let kind = segs.next().filter(|k| RESTIC.contains(k))?;
    let mut name = segs.next()?;
    if kind == "data" && hex(name, 2) {
        name = segs.next().filter(|n| n.starts_with(name))?;
    }
    (hex(name, 64) && segs.next().is_none()).then_some(kind)
}

/// A Litestream file's level and transactions, by its path in the replica:
/// `<level>/<first>-<last>.ltx`, in hex (level 9: snapshots).
fn litestream(rest: &str) -> Option<(u8, u64, u64)> {
    let (level, name) = rest.split_once('/')?;
    let (first, last) = name.strip_suffix(".ltx")?.split_once('-')?;
    let n = |s: &str| {
        (hex(s, 16))
            .then(|| u64::from_str_radix(s, 16).ok())
            .flatten()
    };
    (level.len() == 4).then_some(())?;
    Some((level.parse().ok().filter(|l| *l < 10)?, n(first)?, n(last)?))
}

/// A blob of a ClickHouse disk: `<3 letters>/<29 letters>`, given by chance.
fn clickhouse(rest: &str) -> bool {
    let letters = |s: &str, n| s.len() == n && s.bytes().all(|b| b.is_ascii_lowercase());
    (rest.split_once('/')).is_some_and(|(a, b)| letters(a, 3) && letters(b, 29))
}

/// What a path of MLflow's artifacts has in it, and one of a DVC remote's.
const MLFLOW: &str = "/artifacts";
const DVC: &str = "files/md5";

/// The start of the run a path of MLflow's artifacts is of, with its slash:
/// `<experiment>/<run id>/artifacts/…`.
fn mlflow(path: &str) -> Option<&str> {
    let at = path.find(MLFLOW)?;
    let ends = matches!(path.as_bytes().get(at + 10), None | Some(b'/'));
    let run = path[..at].rsplit('/').next()?;
    (ends && hex(run, 32)).then(|| &path[..=at])
}

/// Where a DVC remote begins, of a path of its cache: `files/md5/…`.
fn dvc(path: &str) -> Option<&str> {
    let at = path.find(DVC)?;
    (at == 0 || path.as_bytes()[at - 1] == b'/').then(|| &path[..at])
}

/// A DVC remote's file, by its path in it: its hash, `.dir` where it lists
/// a folder.
fn dvc_file(rest: &str) -> Option<(&str, &str)> {
    let (two, name) = rest.strip_prefix("files/md5/")?.split_once('/')?;
    let hash = name.strip_suffix(".dir").unwrap_or(name);
    (hex(two, 2) && hex(hash, 30)).then_some((two, name))
}

impl Stores {
    /// Each store the requests are to: its root is where files only that
    /// tool names so are.
    pub(crate) fn of(records: &[&Record]) -> Self {
        // (a layout's two marks, each a guess alone)
        let mut seen: HashMap<(Option<&str>, Format, &str), (usize, bool)> = HashMap::new();
        let marks = [MLFLOW, DVC].map(memchr::memmem::Finder::new);
        let mut by_path = false;
        for r in records {
            by_path = by_path
                || path_of(r).is_some_and(|p| marks.iter().any(|m| m.find(p.as_bytes()).is_some()));
            let Some(key) = r.key.as_deref() else {
                continue;
            };
            let name = key.rsplit('/').next().unwrap_or(key);
            let bucket = r.bucket.as_deref();
            let mut mark = |tool, root, sure| {
                let e = seen.entry((bucket, tool, root)).or_default();
                (e.0, e.1) = (e.0 + 1, e.1 | sure);
            };
            match name.len() {
                64 if hex(name, 64) => {
                    // `data/07/0711…` is two folders down
                    let up = match above(key, 1).len() - above(key, 2).len() {
                        3 => 3,
                        _ => 2,
                    };
                    let root = above(key, up);
                    if let Some(kind) = restic(&key[root.len()..]) {
                        mark(Format::Restic, root, matches!(kind, "keys" | "locks"));
                    }
                }
                16 if name == "kopia.repository" => mark(Format::Kopia, above(key, 1), true),
                29 if clickhouse(&key[above(key, 2).len()..]) => {
                    let named = episode::header(r, "user-agent")
                        .is_some_and(|ua| ua.contains("ClickHouse") || ua.contains("clickhouse"));
                    mark(Format::ClickHouse, above(key, 2), named);
                }
                37 if name.ends_with(".ltx") => {
                    let root = above(key, 2);
                    if litestream(&key[root.len()..]).is_some() {
                        mark(Format::Litestream, root, true);
                    }
                }
                _ => {}
            }
        }
        let mut of: Vec<_> = (seen.into_iter())
            .filter(|((_, tool, _), (n, sure))| *sure || *tool == Format::ClickHouse && *n >= 3)
            .map(|((b, tool, root), _)| (b.map(String::from), tool, root.to_string()))
            .collect();
        // (the deepest first: one may be under another)
        of.sort_by(|a, b| (b.2.len(), &a.0, &a.2).cmp(&(a.2.len(), &b.0, &b.2)));
        Stores { of, by_path }
    }

    /// The tool whose store `path` (a key, or a listing's prefix) is in, and
    /// the store's root (without its slash where `path` is that root).
    pub(crate) fn root_of<'p>(
        &self,
        bucket: Option<&str>,
        path: &'p str,
    ) -> Option<(Format, &'p str)> {
        for (b, tool, root) in &self.of {
            if b.as_deref() != bucket {
                continue;
            }
            if !root.is_empty() && path == root.trim_end_matches('/') {
                return Some((*tool, path));
            }
            let Some(rest) = path.strip_prefix(root.as_str()) else {
                continue;
            };
            let own = match tool {
                Format::Restic => {
                    rest == "config"
                        || restic(rest).is_some()
                        || RESTIC.contains(&rest.split('/').next().unwrap_or(rest))
                            && !rest.contains('.')
                }
                Format::Kopia => !rest.contains('/') && !rest.is_empty(),
                Format::ClickHouse => clickhouse(rest),
                _ => {
                    rest == "generations"
                        || litestream(rest).is_some()
                        || rest.len() == 4 && rest.bytes().all(|b| b.is_ascii_digit())
                }
            };
            if own {
                return Some((*tool, &path[..root.len()]));
            }
        }
        if !self.by_path {
            return None;
        }
        if let Some(run) = mlflow(path) {
            return Some((Format::Mlflow, run));
        }
        let root = dvc(path)?;
        let rest = path[root.len() + DVC.len()..].trim_matches('/');
        // (its folder, one of its files, or the start of their names)
        let own = rest.bytes().all(|b| b.is_ascii_hexdigit() || b == b'/')
            || dvc_file(&path[root.len()..]).is_some();
        own.then_some((Format::Dvc, root))
    }
}

/// The requests to each store, in order: a completed upload and a write
/// with its tries again each together.
#[derive(Default)]
pub(crate) struct Work<'a> {
    at: HashMap<Store<'a>, usize>,
    of: Vec<(Store<'a>, Vec<Vec<&'a Record>>)>,
}

impl<'a> Work<'a> {
    pub(crate) fn add(&mut self, store: Store<'a>, unit: &[&'a Record]) {
        let at = *self.at.entry(store).or_insert_with(|| {
            self.of.push((store, Vec::new()));
            self.of.len() - 1
        });
        self.of[at].1.push(unit.to_vec());
    }

    /// Each store's requests as what its tool did.
    pub(crate) fn operations(self) -> Vec<Episode> {
        let mut out = Vec::new();
        for ((tool, _, root), units) in self.of {
            let ops = match tool {
                Format::Restic | Format::Kopia => sessions(tool, root, units),
                _ => runs(tool, root, units),
            };
            for op in ops {
                out.push(said(tool, root, op));
            }
        }
        out
    }
}

/// Quiet for so long, a tool is done with what it was doing.
const QUIET: i64 = 1_000;
/// And one that reads its own disk for a while between two requests (a
/// backup's hashing).
const AWAY: i64 = 30_000;

fn quiet(last: Option<&Record>, r: &Record, ms: i64) -> bool {
    last.is_some_and(|l| (r.time - episode::end_of(l)).num_milliseconds() > ms)
}

/// A command of a repository's tool, from its opening the repository to its
/// letting go of it: restic asks for `config` and holds a lock, kopia asks
/// for `.storageconfig`.
fn sessions<'a>(tool: Format, root: &str, units: Vec<Vec<&'a Record>>) -> Vec<Vec<&'a Record>> {
    let mut out: Vec<Vec<&Record>> = Vec::new();
    let mut now: Vec<&Record> = Vec::new();
    let mut held: BTreeSet<&str> = BTreeSet::new();
    for unit in units {
        let r = *unit.last().expect("units are not empty");
        let rest = r.key.as_deref().map_or("", |k| &k[root.len()..]);
        let opens = match tool {
            Format::Restic => r.method == "HEAD" && rest == "config",
            _ => rest == ".storageconfig",
        };
        // (a lock no one let go of is of a command that was killed)
        let last = now.last().copied();
        if opens && (held.is_empty() || quiet(last, r, QUIET))
            || held.is_empty() && quiet(last, r, AWAY)
        {
            out.push(std::mem::take(&mut now));
            held.clear();
        }
        now.extend(unit);
        if tool == Format::Restic && restic(rest) == Some("locks") && !r.is_error() {
            match r.method.as_str() {
                "PUT" => _ = held.insert(rest),
                "DELETE" => {
                    held.remove(rest);
                    if held.is_empty() {
                        out.push(std::mem::take(&mut now));
                    }
                }
                _ => {}
            }
        }
    }
    out.push(now);
    out.retain(|o| !o.is_empty());
    out
}

/// What a request does to a store, where a run of the same is one operation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Does {
    Writes(u8),
    Reads,
    Removes,
}

/// Requests of a store that do the same, one after another: the lookups
/// before them are theirs. ClickHouse reads some parts while it writes
/// others: each goes on beside the other.
fn runs<'a>(tool: Format, root: &str, units: Vec<Vec<&'a Record>>) -> Vec<Vec<&'a Record>> {
    let mut out: Vec<Vec<&Record>> = Vec::new();
    let mut open: Vec<(Does, Vec<&Record>)> = Vec::new();
    let mut looks: Vec<&Record> = Vec::new();
    for unit in units {
        let r = *unit.last().expect("units are not empty");
        // (Litestream writes at each interval of its own, 1 s by default)
        let ms = if tool == Format::Litestream {
            AWAY
        } else {
            QUIET
        };
        if quiet(looks.last().copied(), r, QUIET) {
            let of = std::mem::take(&mut looks);
            match open.last_mut() {
                Some((_, rs)) => rs.extend(of),
                None => out.push(of),
            }
        }
        let mut i = 0;
        while i < open.len() {
            match quiet(open[i].1.last().copied(), r, ms) {
                true => out.push(open.remove(i).1),
                false => i += 1,
            }
        }
        let does = match (r.method.as_str(), r.key.as_deref()) {
            ("DELETE", _) => Does::Removes,
            ("PUT" | "POST", k) => {
                let level = (k.and_then(|k| litestream(&k[root.len()..]))).map_or(0, |l| l.0);
                Does::Writes(level)
            }
            ("GET", Some(_)) if !crate::summary::is_miss(r) => Does::Reads,
            _ => {
                looks.extend(unit);
                continue;
            }
        };
        if tool != Format::ClickHouse {
            out.extend(open.extract_if(.., |o| o.0 != does).map(|o| o.1));
        }
        let at = open.iter().position(|o| o.0 == does).unwrap_or_else(|| {
            open.push((does, Vec::new()));
            open.len() - 1
        });
        open[at].1.append(&mut looks);
        open[at].1.extend(unit);
    }
    match open.last_mut() {
        Some((_, rs)) => rs.append(&mut looks),
        None if !looks.is_empty() => out.push(looks),
        None => {}
    }
    out.extend(open.into_iter().map(|o| o.1));
    out
}

/// The files of `rs` that `want` takes, once each, and what came or went of
/// them.
fn files<'a>(
    rs: &[&'a Record],
    root: &str,
    method: &str,
    want: impl Fn(&str) -> bool,
) -> (Vec<&'a str>, u64) {
    let mut keys = Vec::new();
    let mut bytes = 0;
    for r in rs {
        let does = match r.method.as_str() {
            "POST" => "PUT",
            m => m,
        };
        let Some(rest) = r.key.as_deref().and_then(|k| k.get(root.len()..)) else {
            continue;
        };
        if does != method || r.is_error() || !want(rest) {
            continue;
        }
        keys.push(rest);
        bytes += match is_write(r) {
            true => data_bytes(r),
            false => r.response_bytes.get().unwrap_or(0),
        };
    }
    keys.sort_unstable();
    keys.dedup();
    (keys, bytes)
}

/// A phrase that counts files: `n`, their plural, their size; and what more
/// it says.
fn counted(
    key: &'static str,
    (keys, bytes): &(Vec<&str>, u64),
    more: &[(&'static str, String)],
) -> Phrase {
    let n = keys.len();
    let mut args = vec![
        ("n", n.to_string()),
        ("s", plural(n)),
        ("size", human(*bytes)),
    ];
    args.extend_from_slice(more);
    p(key, &args)
}

/// One of a tool's operations, in its own words.
fn said(tool: Format, root: &str, rs: Vec<&Record>) -> Episode {
    if let [r] = rs[..]
        && (r.key.is_none() || r.is_error())
    {
        return episode::single(r);
    }
    let title = match tool {
        Format::Restic | Format::Kopia => repository(tool, root, &rs),
        Format::Litestream => replica(root, &rs),
        _ => blobs(tool, root, &rs),
    };
    // what failed and was never done after it: the operation's own end
    let mut undone: Vec<(&str, Option<&str>, String)> = Vec::new();
    for r in &rs {
        let what = (r.method.as_str(), path_of(r));
        undone.retain(|u| (u.0, u.1) != what);
        if let Some(why) = episode::failure(r) {
            undone.push((what.0, what.1, why));
        }
    }
    let mut e = episode::build(Shape::Step, Some(tool), title, rs);
    if let Some((_, _, why)) = undone.into_iter().next()
        && *e.outcome() == episode::Outcome::Ok
    {
        e.failed(why);
    }
    e
}

/// What a command did to a restic or kopia repository.
fn repository(tool: Format, root: &str, rs: &[&Record]) -> Vec<Phrase> {
    // (kopia's files begin with what they are: `p` a pack of data, `q` one
    // of metadata, `x…` an index)
    let of = |method: &str, kind: &str| {
        files(rs, root, method, |rest| match (tool, kind) {
            (Format::Restic, _) => restic(rest) == Some(kind),
            (_, "data") => rest.starts_with('p'),
            (_, "meta") => rest.starts_with('q'),
            (_, "index") => rest.starts_with('x'),
            _ => false,
        })
    };
    let wrote = |name: &str| !files(rs, root, "PUT", |rest| rest == name).0.is_empty();
    let packs = of("PUT", "data");
    let gone = of("DELETE", "data");
    let forgot = of("DELETE", "snapshots");
    let reads = of("GET", "data");
    if wrote("config") || wrote("kopia.repository") {
        return vec![p("store.made", &[])];
    }
    if let (Some(first), true) = (of("PUT", "snapshots").0.first(), forgot.0.is_empty()) {
        let name = first.rsplit('/').next().unwrap_or(first);
        return vec![
            p("store.backup.named", &[("name", name[..8].to_string())]),
            counted("store.packs", &packs, &[]),
        ];
    }
    let cleaned = !gone.0.is_empty()
        || !forgot.0.is_empty()
        || wrote("kopia.maintenance") && packs.0.is_empty();
    if cleaned {
        let mut t = vec![p("store.cleanup", &[])];
        if !forgot.0.is_empty() {
            t.push(counted("store.forgot", &forgot, &[]));
        }
        if !gone.0.is_empty() {
            t.push(counted("store.gone", &gone, &[]));
        }
        return t;
    }
    if !packs.0.is_empty() {
        // (kopia's snapshot is in a pack of metadata; restic's is a file)
        return vec![counted(
            match tool {
                Format::Restic => "store.unfinished",
                _ => "store.backup",
            },
            &packs,
            &[],
        )];
    }
    if !reads.0.is_empty() {
        return vec![counted("store.read", &reads, &[])];
    }
    let meta = of("PUT", "meta");
    match meta.0.is_empty() {
        false => vec![counted("store.meta", &meta, &[])],
        true => vec![p("store.opened", &[("n", rs.len().to_string())])],
    }
}

/// What Litestream did to a replica.
fn replica(root: &str, rs: &[&Record]) -> Vec<Phrase> {
    let of = |method| files(rs, root, method, |rest| litestream(rest).is_some());
    let span = |keys: &[&str]| {
        let all = || keys.iter().filter_map(|k| litestream(k));
        (
            all().map(|f| f.1).min().unwrap_or(0),
            all().map(|f| f.2).max().unwrap_or(0),
        )
    };
    let with = |key, of: &(Vec<&str>, u64)| {
        let (from, to) = span(&of.0);
        counted(
            key,
            of,
            &[("from", from.to_string()), ("to", to.to_string())],
        )
    };
    let puts = of("PUT");
    if let Some((level, ..)) = puts.0.first().and_then(|k| litestream(k)) {
        return vec![match level {
            0 if puts.0.len() == 1 => with("litestream.synced.one", &puts),
            0 => with("litestream.synced", &puts),
            9 => with("litestream.snapshot", &puts),
            _ => with("litestream.compacted", &puts),
        }];
    }
    let reads = of("GET");
    if !reads.0.is_empty() {
        return vec![with("litestream.restored", &reads)];
    }
    let gone = of("DELETE");
    match gone.0.is_empty() {
        false => vec![counted("litestream.removed", &gone, &[])],
        true => vec![p("store.looked", &[("n", rs.len().to_string())])],
    }
}

/// What was done to a store of files each on its own: ClickHouse's parts, a
/// DVC remote, an MLflow run's artifacts.
fn blobs(tool: Format, root: &str, rs: &[&Record]) -> Vec<Phrase> {
    let of = |method| files(rs, root, method, |_| true);
    let (puts, reads, gone) = (of("PUT"), of("GET"), of("DELETE"));
    let dir = |keys: &[&str]| {
        keys.iter().find_map(|k| {
            let (two, name) = dvc_file(k).filter(|f| f.1.ends_with(".dir"))?;
            Some(format!("{two}{}", &name[..6]))
        })
    };
    let run = || {
        let id = root.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        id.get(..8).unwrap_or(id).to_string()
    };
    let (keys, words) = match (puts.0.is_empty(), reads.0.is_empty(), gone.0.is_empty()) {
        (false, ..) => (&puts, ["clickhouse.wrote", "dvc.pushed", "mlflow.logged"]),
        (_, false, _) => (&reads, ["clickhouse.read", "dvc.pulled", "mlflow.read"]),
        (.., false) => (
            &gone,
            ["clickhouse.removed", "dvc.removed", "mlflow.removed"],
        ),
        _ => return vec![p("store.looked", &[("n", rs.len().to_string())])],
    };
    match tool {
        Format::ClickHouse => vec![counted(words[0], keys, &[])],
        Format::Dvc => match (dir(&keys.0), &keys.0[..]) {
            (Some(name), [_]) => vec![p("dvc.list", &[("name", name)])],
            (Some(name), _) => vec![
                counted(words[1], keys, &[]),
                p("dvc.dir", &[("name", name)]),
            ],
            (None, _) => vec![counted(words[1], keys, &[])],
        },
        _ => vec![counted(words[2], keys, &[("run", run())])],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone, Utc};

    const H: &str = "0711c75c6b0568b2ced2f5295e379c6665e4648faa59f14363fb362fbec94d76";
    const RUN: &str = "b10d678f0df4474294c681bc13f70738";

    /// Requests as `METHOD key` (`LIST prefix`; `!` first: not found), at
    /// `ms` one after another, a pause as `~ms`.
    fn sent(of: &[&str]) -> Vec<Record> {
        let t = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();
        let (mut at, mut out) = (0, Vec::new());
        for line in of {
            if let Some(ms) = line.strip_prefix('~') {
                at += ms.parse::<i64>().unwrap();
                continue;
            }
            let (method, key) = line.trim_start_matches('!').split_once(' ').unwrap();
            let list = method == "LIST";
            let mut r = Record {
                id: out.len() as u64 + 1,
                time: t + Duration::milliseconds(at),
                method: if list { "GET" } else { method }.into(),
                kind: match method {
                    "LIST" => "ListObjectsV2",
                    "PUT" => "PutObject",
                    "HEAD" => "HeadObject",
                    "DELETE" => "DeleteObject",
                    _ => "GetObject",
                }
                .into(),
                bucket: Some("b".into()),
                key: (!list).then(|| key.into()),
                status: Some(if line.starts_with('!') { 404 } else { 200 }),
                latency_ms: 1.0,
                ..Default::default()
            };
            if list {
                r.lists_mut().query = vec![("prefix".into(), key.into())];
            }
            if method == "PUT" {
                r.request_bytes = 1024u64.into();
            }
            out.push(r);
            at += 10;
        }
        out
    }

    fn ops(of: &[&str]) -> Vec<(Option<&'static str>, usize, String)> {
        crate::episode::episodes(&sent(of))
            .iter()
            .map(|e| (e.format.map(Format::name), e.records.len(), e.title()))
            .collect()
    }

    #[test]
    fn a_restic_commands_requests_are_one_operation() {
        let f = |s: &str| s.replace("#", H).replace("@", &H[..2]);
        let open = [
            "HEAD r/config",
            "LIST r/keys/",
            "GET r/keys/#",
            "GET r/config",
        ];
        let lines = |of: &[&str]| -> Vec<String> { open.iter().chain(of).map(|s| f(s)).collect() };
        let backup = lines(&[
            "PUT r/locks/#",
            "~5000",
            "PUT r/data/@/#",
            "PUT r/index/#",
            "PUT r/snapshots/#",
            "DELETE r/locks/#",
        ]);
        let prune = lines(&[
            "PUT r/locks/#",
            "DELETE r/snapshots/#",
            "DELETE r/data/@/#",
            "DELETE r/locks/#",
        ]);
        let killed = lines(&["PUT r/locks/#", "PUT r/data/@/#", "~5000"]);
        let look = lines(&["LIST r/snapshots/"]);
        let all: Vec<&str> = (backup.iter().chain(&prune).chain(&killed).chain(&look))
            .map(String::as_str)
            .collect();
        let of = Some("restic");
        assert_eq!(
            ops(&all),
            [
                (
                    of,
                    9,
                    "a backup: snapshot 0711c75c · 1 pack of data (1.0 KiB)".into()
                ),
                (
                    of,
                    8,
                    "a cleanup · 1 snapshot forgotten · 1 pack removed".into()
                ),
                (
                    of,
                    6,
                    "1 pack of data written, and no snapshot names them (1.0 KiB)".into()
                ),
                (
                    of,
                    5,
                    "opened the repository, and wrote nothing (5 requests)".into()
                ),
            ]
        );
    }

    #[test]
    fn litestream_dvc_mlflow_and_clickhouse_are_read_by_what_they_do() {
        let ltx = |l: &str, a: u32, b: u32| format!("PUT db/{l}/{a:016x}-{b:016x}.ltx");
        let (s, t2, t3, c) = (
            ltx("0009", 1, 1),
            ltx("0000", 2, 2),
            ltx("0000", 3, 3),
            ltx("0001", 2, 3),
        );
        let get = s.replace("PUT", "GET");
        let of = Some("Litestream");
        assert_eq!(
            ops(&[
                "LIST db/0009/",
                &s,
                &t2,
                "~900",
                &t3,
                &c,
                "LIST db/0000/",
                &get
            ]),
            [
                (
                    of,
                    2,
                    "a snapshot of the database, at transaction 1 (1.0 KiB)".into()
                ),
                (
                    of,
                    2,
                    "transactions 2 to 3 copied: 2 files (2.0 KiB)".into()
                ),
                (
                    of,
                    1,
                    "transactions 2 to 3 gathered into 1 file (1.0 KiB)".into()
                ),
                (
                    of,
                    2,
                    "a restore, to transaction 1: 1 file read (0 B)".into()
                ),
            ]
        );
        let dir = format!("files/md5/80/{}.dir", &H[..30]);
        let file = format!("files/md5/07/{}", &H[..30]);
        assert_eq!(
            ops(&[
                &format!("!HEAD {dir}"),
                &format!("PUT {file}"),
                &format!("PUT {dir}")
            ]),
            [(
                Some("DVC"),
                3,
                "a push: 2 files (2.0 KiB) · folder 800711c7".into()
            )]
        );
        let art = |m: &str, n: u8| format!("{m} e/{RUN}/artifacts/m/{n}.bin");
        assert_eq!(
            ops(&[
                &art("PUT", 1),
                &art("PUT", 2),
                &art("HEAD", 1),
                &art("GET", 1)
            ]),
            [
                (
                    Some("MLflow"),
                    2,
                    "artifacts of run b10d678f logged: 2 files (2.0 KiB)".into()
                ),
                (
                    Some("MLflow"),
                    2,
                    "artifacts of run b10d678f read: 1 file (0 B)".into()
                ),
            ]
        );
        let part = |m: &str, c: &str| format!("{m} ch/abc/{}", c.repeat(29));
        let (a, b, d, g) = (
            part("PUT", "a"),
            part("PUT", "b"),
            part("PUT", "d"),
            part("GET", "a"),
        );
        let of = Some("ClickHouse");
        assert_eq!(
            ops(&[&a, &g, &b, &d]),
            [
                (of, 3, "data parts written: 3 objects (3.0 KiB)".into()),
                (of, 1, "data parts read: 1 object (0 B)".into()),
            ]
        );
    }

    /// Names that only look like a tool's are no store.
    #[test]
    fn what_only_looks_like_a_tools_store_is_none() {
        let f = |s: &str| s.replace("#", H);
        for keys in [
            vec![f("PUT blobs/data/07/#"), f("GET app/config")],
            vec!["PUT app/config".into(), "LIST app/index/".into()],
            vec!["PUT site/files/md5sums.txt".into()],
            vec!["PUT x/abc/abcdefghijklmnopqrstuvwxyzabc".into()],
            vec![format!("PUT e/{}/artifacts/a", &RUN[1..])],
            vec!["PUT db/0000/1-2.ltx".into()],
        ] {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            assert!(ops(&keys).iter().all(|o| o.0.is_none()), "{keys:?}");
        }
    }
}
