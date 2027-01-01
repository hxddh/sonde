//! From requests to operations.
//!
//! A recorded run is grouped into [`Episode`]s: a multipart upload, a
//! retried request, a burst of lookups, a paged listing, or a step of a
//! storage format — a SlateDB manifest or WAL write, an Iceberg, Delta or
//! Hudi commit, a Paimon snapshot — with the reads and file writes that led
//! to it.
//!
//! The model per format is one idea: some writes are *commit points*. Other
//! requests of the format wait in a buffer and are folded into the next commit
//! point; a buffer that sits idle is flushed on its own (reads, or files
//! written without a commit — which [`observations`] reports).

use chrono::{DateTime, Duration, Utc};
use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, p, p_shared, plural};
use crate::summary::is_miss;
use sonde_proxy::part::{Format, Part, data_of, may_be_data, part_of};

/// The format a listing belongs to, from its prefix (`…/manifest/`,
/// `…/_delta_log/`, …), with the directory's name.
pub fn listed_format(prefix: &str) -> Option<(Format, &str)> {
    let trimmed = prefix.trim_end_matches('/');
    if let Some(p) = part_of(trimmed) {
        // a listing of a file path: a client asking whether it is a directory
        return Some((p.format(), parent(trimmed).rsplit('/').next().unwrap_or("")));
    }
    let dir = trimmed.rsplit('/').next()?;
    // (Hudi's metadata table is a folder `metadata/` as Iceberg's log is)
    if trimmed.split('/').any(|s| s == ".hoodie") {
        return Some((Format::Hudi, dir));
    }
    let f = match dir {
        "manifest" | "wal" | "compacted" | "compactions" | "checkpoints" => Format::SlateDB,
        "_delta_log" => Format::Delta,
        "metadata" => Format::Iceberg,
        "_versions" | "_transactions" | "_indices" | "_deletions" => Format::Lance,
        "snapshot" => Format::Paimon,
        "tags" | "branches" if parent(trimmed).ends_with("_refs") => Format::Lance,
        _ => return None,
    };
    Some((f, dir))
}

/// The tables a run touched the log of: a `_delta_log/` key or listing
/// (Delta), a `metadata/` file or listing (Iceberg). A Parquet file's name
/// alone says nothing: Spark, Hive, Hudi and DuckDB write `part-*.parquet`
/// and `…/data/*.parquet` too.
#[derive(Default)]
pub(crate) struct Tables {
    /// (bucket, format, the table's root with its trailing slash; empty at the bucket's root)
    roots: Vec<(Option<String>, Format, String)>,
    stores: crate::stores::Stores,
}

/// The table root a log key or log listing names: what precedes `/<dir>/`.
fn root_before<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    if path == dir || path.starts_with(&format!("{dir}/")) {
        return Some("");
    }
    let at = path.find(&format!("/{dir}/")).or_else(|| {
        path.ends_with(&format!("/{dir}"))
            .then(|| path.len() - dir.len() - 1)
    })?;
    Some(&path[..=at])
}

/// The root of the table a log's file (`part`) or a listing of a log's
/// folder (no part) is of, with its trailing slash: what is above the
/// log's folder. Two tables of one format are told apart by it.
fn log_root<'a>(path: &'a str, format: Format, part: Option<&Part>) -> Option<&'a str> {
    let above = |path: &'a str| &path[..path.rfind('/').map_or(0, |i| i + 1)];
    match (format, part) {
        // any depth under .hoodie/: the timeline, markers; its metadata table
        // is a table of its own there, with a timeline and files
        (Format::Hudi, _) => {
            let root = root_before(path, ".hoodie")?;
            let inner = root.len() + ".hoodie/metadata/".len();
            match path[root.len()..].starts_with(".hoodie/metadata/") {
                true => Some(&path[..inner]),
                false => Some(root),
            }
        }
        // an index's files are a folder deeper, as a Delta log's own folders are
        (_, Some(Part::LanceIndex)) => root_before(path, "_indices"),
        (_, Some(Part::DeltaSidecar | Part::DeltaStagedCommit(_))) => {
            root_before(path, "_delta_log")
        }
        // two folders down: `_refs/tags/<name>.json`, `data/<file>/<id>.blob`
        (_, Some(Part::LanceTag | Part::LanceBranch | Part::LanceBlob | Part::IcechunkRef)) => {
            let folder = above(path).trim_end_matches('/');
            Some(above(above(folder).trim_end_matches('/')))
        }
        (Format::Lance, None) if path.contains("_refs/") => root_before(path, "_refs"),
        (_, Some(Part::IcechunkRepo)) => Some(above(path)),
        // a table's folder, and those of its partitions
        (Format::DuckLake, _) => {
            let mut root = above(path);
            while root.trim_end_matches('/').rsplit('/').next()?.contains('=') {
                root = above(root.trim_end_matches('/'));
            }
            Some(root)
        }
        // a file in its log's folder
        (_, Some(_)) => Some(above(above(path).trim_end_matches('/'))),
        // the log's folder itself, listed
        (_, None) => Some(above(path)),
    }
}

/// [`Tables::log_of`].
pub(crate) fn log_of(r: &Record) -> Option<(Format, &str)> {
    Tables::log_of(r)
}

/// A request's key, or the prefix it lists (without its last slash).
pub(crate) fn path_of(r: &Record) -> Option<&str> {
    r.key.as_deref().or_else(|| {
        r.kind
            .starts_with("ListObjects")
            .then(|| query(r, "prefix").unwrap_or("").trim_end_matches('/'))
    })
}

impl Tables {
    pub(crate) fn of(records: &[&Record]) -> Self {
        let mut roots = Vec::new();
        for r in records {
            let Some((format, root)) = Self::log_of(r) else {
                continue;
            };
            // the formats whose data files' names do not say whose they are
            if !matches!(
                format,
                Format::Delta | Format::Iceberg | Format::Hudi | Format::Paimon | Format::Icechunk
            ) {
                continue;
            }
            let entry = (r.bucket.as_deref().map(String::from), format, root.into());
            if !roots.contains(&entry) {
                roots.push(entry);
            }
        }
        let stores = crate::stores::Stores::of(records);
        Tables { roots, stores }
    }

    /// Each table's root, `bucket/folder/`.
    pub(crate) fn places(&self) -> impl Iterator<Item = String> {
        (self.roots.iter()).map(|(b, _, root)| format!("{}/{root}", b.as_deref().unwrap_or("")))
    }

    /// The table whose log a request reads, writes or lists: its format and
    /// its root. None for a data file, whose name does not say.
    fn log_of(r: &Record) -> Option<(Format, &str)> {
        let path = path_of(r)?;
        let part = part_of(path).filter(|p| !p.is_guess());
        let format = match &part {
            Some(p) => p.format(),
            None if r.key.is_none() && !may_be_data(path) => listed_format(path)?.0,
            None => return None,
        };
        Some((format, log_root(path, format, part.as_ref())?))
    }

    /// The part a request's key names, when the run gives a reason to
    /// believe it: a data file counts only beside its table's log.
    pub(crate) fn part(&self, r: &Record) -> Option<Part> {
        let key = r.key.as_deref()?;
        match part_of(key) {
            Some(part) if !part.is_guess() => Some(part),
            _ if may_be_data(key) => self.data_part(r.bucket.as_deref(), key).map(|t| t.0),
            _ => None,
        }
    }

    /// Whose data file a Parquet file is, and that table's root: the
    /// table's whose log the run touched, the deepest when one table is
    /// under another. The path alone does not say: a Delta table under
    /// `…/data/` has its files there too.
    fn data_part<'k>(&self, bucket: Option<&str>, key: &'k str) -> Option<(Part, &'k str)> {
        self.roots
            .iter()
            .filter(|(b, _, root)| b.as_deref() == bucket && key.starts_with(root.as_str()))
            .max_by_key(|(_, _, root)| root.len())
            .and_then(|(_, f, root)| {
                let root = &key[..root.len()];
                let part = match f {
                    Format::Icechunk => {
                        (key[root.len()..] == *"repo").then_some(Part::IcechunkRepo)
                    }
                    f => data_of(*f),
                };
                Some((part?, root))
            })
    }

    /// The table a request is of, its format and its root: from its key, or
    /// from a listing's prefix.
    pub(crate) fn table_of<'r>(&self, r: &'r Record) -> Option<(Format, &'r str)> {
        if let Some(t) = Self::log_of(r) {
            return Some(t);
        }
        let path = path_of(r)?;
        // a data file, or a listing of its path, is of a table only when the table is
        may_be_data(path)
            .then(|| self.data_part(r.bucket.as_deref(), path))
            .flatten()
            .map(|(p, root)| (p.format(), root))
    }

    /// Whether a request reads the data of a table, not its log.
    fn reads_data(&self, r: &Record) -> bool {
        r.method == "GET"
            && !r.is_error()
            && !is_miss(r)
            && self.part(r).is_some_and(|p| p.is_content())
    }

    /// Where each read of the table begins among a format's requests, in
    /// time order: a look at the head of its log (its newest version, its
    /// first file) after the data the read before it asked for came whole.
    /// The first begins at 0; none when they read no data.
    fn reads_of(&self, f: Format, rs: &[&Record]) -> Vec<usize> {
        let head = |r: &Record| match r.key.as_deref().and_then(part_of) {
            Some(p) => matches!(
                p,
                Part::DeltaCommit(_)
                    | Part::DeltaLastCheckpoint
                    | Part::DeltaCheckpoint
                    | Part::IcebergMetadata(_)
                    | Part::IcebergVersionHint
                    | Part::IcebergManifestList
                    | Part::LanceManifest(_)
                    | Part::HudiInstant { .. }
                    | Part::HudiProperties
                    | Part::PaimonSnapshot(_)
                    | Part::PaimonHint
                    | Part::LanceTag
                    | Part::LanceBranch
                    | Part::IcechunkRepo
                    | Part::IcechunkRef
            ),
            None => r.key.is_none(),
        };
        if f == Format::SlateDB {
            return Vec::new();
        }
        let mut from = Vec::new();
        // when the data read so far has all come
        let mut came: Option<DateTime<Utc>> = None;
        for (i, r) in rs.iter().enumerate() {
            if self.reads_data(r) {
                if from.is_empty() {
                    from.push(0);
                }
                came = came.max(Some(end_of(r)));
            } else if came.is_some_and(|t| r.time >= t) && head(r) {
                from.push(i);
                came = None;
            }
        }
        from
    }

    /// What a read of a table read: its data files, and the requests its
    /// log took. None when it read no data (Lance's says its version).
    fn read_title(&self, f: Format, rs: &[&Record]) -> Option<Vec<Phrase>> {
        if f == Format::SlateDB {
            return None;
        }
        let data: Vec<&&Record> = rs.iter().filter(|r| self.reads_data(r)).collect();
        let mut files: Vec<&str> = data.iter().filter_map(|r| r.key.as_deref()).collect();
        files.sort_unstable();
        files.dedup();
        if files.is_empty() {
            return None;
        }
        let of_data = rs
            .iter()
            .filter(|r| {
                r.key
                    .as_deref()
                    .is_some_and(|k| files.binary_search(&k).is_ok())
            })
            .count();
        let bytes = data
            .iter()
            .map(|r| r.response_bytes.get().unwrap_or(0))
            .sum();
        let mut title = vec![p(
            "read.table",
            &[
                ("n", files.len().to_string()),
                ("s", plural(files.len())),
                ("size", human(bytes)),
            ],
        )];
        if rs.len() > of_data {
            title.push(p("read.log", &[("n", (rs.len() - of_data).to_string())]));
        }
        Some(title)
    }

    /// The tool whose own store a request is to, and the store's root;
    /// none of a table's in it.
    pub(crate) fn store_of<'r>(&self, r: &'r Record) -> Option<(Format, &'r str)> {
        let found = self.stores.root_of(r.bucket.as_deref(), path_of(r)?)?;
        self.table_of(r).is_none().then_some(found)
    }

    /// The format of a request ([`Tables::table_of`], [`Tables::store_of`]).
    fn format_of(&self, r: &Record) -> Option<Format> {
        self.table_of(r).or_else(|| self.store_of(r)).map(|t| t.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    /// One request that is nothing more.
    Request,
    Multipart,
    Retry,
    /// Lookups that found nothing.
    Probe,
    /// A listing over several pages.
    Listing,
    /// A step of a storage format.
    Step,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "detail")]
pub enum Outcome {
    Ok,
    /// The step failed: the last request's status and S3 code.
    Failed(String),
    /// The proxy's policy refused it.
    Refused,
}

/// One operation: requests that belong together. Its title is its phrases
/// ([`Episode::title_text`], and [`Episode::title`] the English of them),
/// made when they are asked for: a run may have a million operations,
/// most of them one request, and each is held in 88 bytes ([`Ids`] and
/// [`Said::Request`] hold one request's in place).
#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub shape: Shape,
    pub format: Option<Format>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// Record ids, in time order.
    pub records: Ids,
    pub bytes_up: u64,
    pub bytes_down: u64,
    /// Its lookups (GET, HEAD) answered 404: not errors, and worth telling apart.
    pub not_found: u32,
    said: Said,
}

/// What an operation says: its title, its notes and how it ended.
#[derive(Debug, Clone, PartialEq)]
enum Said {
    /// One request that went through and says nothing more: `{op}
    /// {bucket}/{key}`, of its record's own names, and the size it wrote
    /// (the operation's bytes up) when `sized`. A listing of a bucket under
    /// a prefix (`listed`) holds the prefix in `key`, and says it after:
    /// a run of many prefixes each listed is an operation a listing, held
    /// in place as a GET is (35.0: before, its two phrases a KiB each).
    Request {
        op: reqlog::Name,
        bucket: Option<reqlog::Text>,
        key: Option<reqlog::Text>,
        sized: bool,
        listed: bool,
    },
    /// Any other, behind a pointer.
    More(Box<More>),
}

#[derive(Debug, Clone, PartialEq)]
struct More {
    title: Box<[Phrase]>,
    notes: Vec<Phrase>,
    outcome: Outcome,
}

/// An operation's record ids: one is held in place, more in a list of their own.
#[derive(Clone, PartialEq, Eq)]
pub enum Ids {
    One(u64),
    Many(Box<[u64]>),
}

impl std::ops::Deref for Ids {
    type Target = [u64];
    fn deref(&self) -> &[u64] {
        match self {
            Ids::One(id) => std::slice::from_ref(id),
            Ids::Many(ids) => ids,
        }
    }
}

impl From<Vec<u64>> for Ids {
    fn from(ids: Vec<u64>) -> Self {
        match ids[..] {
            [id] => Ids::One(id),
            _ => Ids::Many(ids.into()),
        }
    }
}

impl<'a> IntoIterator for &'a Ids {
    type Item = &'a u64;
    type IntoIter = std::slice::Iter<'a, u64>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<const N: usize> PartialEq<[u64; N]> for Ids {
    fn eq(&self, other: &[u64; N]) -> bool {
        **self == other[..]
    }
}

impl PartialEq<Vec<u64>> for Ids {
    fn eq(&self, other: &Vec<u64>) -> bool {
        **self == other[..]
    }
}

impl std::fmt::Debug for Ids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl Serialize for Ids {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(s)
    }
}

impl Serialize for Episode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        /// The operation as it is written: its title and notes in English too.
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Written<'a> {
            shape: &'a Shape,
            format: &'a Option<Format>,
            title: String,
            start: &'a DateTime<Utc>,
            end: &'a DateTime<Utc>,
            records: &'a [u64],
            bytes_up: u64,
            bytes_down: u64,
            outcome: &'a Outcome,
            notes: Vec<String>,
            not_found: u32,
            title_text: Vec<Phrase>,
            notes_text: &'a [Phrase],
        }
        let title_text = self.title_text();
        Written {
            shape: &self.shape,
            format: &self.format,
            title: crate::phrase::en(&title_text),
            start: &self.start,
            end: &self.end,
            records: &self.records,
            bytes_up: self.bytes_up,
            bytes_down: self.bytes_down,
            outcome: self.outcome(),
            notes: self.notes(),
            not_found: self.not_found,
            title_text,
            notes_text: self.notes_text(),
        }
        .serialize(s)
    }
}

impl Episode {
    /// Ends as failed, for what of it was never done.
    pub(crate) fn failed(&mut self, why: String) {
        self.more().outcome = Outcome::Failed(why);
    }

    /// The key of its title's first phrase.
    pub(crate) fn title_key(&self) -> &'static str {
        match &self.said {
            Said::Request { .. } => "",
            Said::More(m) => m.title.first().map_or("", |t| t.key),
        }
    }

    /// Its title, as phrases.
    pub fn title_text(&self) -> Vec<Phrase> {
        match &self.said {
            Said::Request {
                op,
                bucket,
                key,
                sized,
                listed: false,
            } => {
                let mut t = vec![request_phrase(*op, bucket.as_deref(), key.as_deref())];
                if *sized {
                    t.push(p("size", &[("size", human(self.bytes_up))]));
                }
                t
            }
            Said::Request {
                op,
                bucket,
                key,
                sized,
                listed: true,
            } => {
                let mut t = vec![
                    request_phrase(*op, bucket.as_deref(), None),
                    p(
                        "request.prefix",
                        &[("prefix", key.as_deref().unwrap_or("").to_string())],
                    ),
                ];
                if *sized {
                    t.push(p("size", &[("size", human(self.bytes_up))]));
                }
                t
            }
            Said::More(m) => m.title.to_vec(),
        }
    }

    /// Whether its title says the phrase `key` (asked without making it).
    pub fn title_says(&self, key: &str) -> bool {
        match &self.said {
            Said::Request { listed: false, .. } => key == "request",
            Said::Request { sized, .. } => {
                key == "request" || key == "request.prefix" || (*sized && key == "size")
            }
            Said::More(m) => m.title.iter().any(|p| p.key == key),
        }
    }

    /// Its title in English.
    pub fn title(&self) -> String {
        crate::phrase::en(&self.title_text())
    }

    /// How it ended.
    pub fn outcome(&self) -> &Outcome {
        match &self.said {
            Said::Request { .. } => &Outcome::Ok,
            Said::More(m) => &m.outcome,
        }
    }

    /// Its notes, as phrases.
    pub fn notes_text(&self) -> &[Phrase] {
        match &self.said {
            Said::Request { .. } => &[],
            Said::More(m) => &m.notes,
        }
    }

    /// Its notes in English.
    pub fn notes(&self) -> Vec<String> {
        self.notes_text().iter().map(Phrase::en).collect()
    }

    /// What it says, to change: behind its pointer.
    fn more(&mut self) -> &mut More {
        if let Said::Request { .. } = self.said {
            let title = self.title_text().into();
            self.said = Said::More(Box::new(More {
                title,
                notes: Vec::new(),
                outcome: Outcome::Ok,
            }));
        }
        match &mut self.said {
            Said::More(m) => m,
            Said::Request { .. } => unreachable!("made above"),
        }
    }

    /// Adds a note.
    fn note(&mut self, phrase: Phrase) {
        self.more().notes.push(phrase);
    }

    pub fn requests(&self) -> usize {
        self.records.len()
    }

    pub fn millis(&self) -> f64 {
        (self.end - self.start).num_microseconds().unwrap_or(0) as f64 / 1000.0
    }
}

pub(crate) fn end_of(r: &Record) -> DateTime<Utc> {
    r.time + Duration::microseconds(r.latency_us())
}

pub(crate) fn refused(r: &Record) -> bool {
    r.response_headers()
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("x-sonde-proxy"))
}

/// S3's code in an error body, as it stands there (nothing is copied:
/// [`retryable`] asks of every record).
fn s3_code(r: &Record) -> Option<&str> {
    let b = r.rare().error_body.as_deref()?;
    let start = b.find("<Code>")? + 6;
    Some(&b[start..start + b[start..].find("</Code>")?])
}

pub(crate) fn failure(r: &Record) -> Option<String> {
    if r.rare().transport_error.is_some() {
        return Some("no response".into());
    }
    if !r.is_error() || is_miss(r) {
        return None;
    }
    Some(match (r.status, s3_code(r)) {
        (Some(s), Some(c)) => format!("{s} {c}"),
        (Some(s), None) => s.to_string(),
        (None, _) => "no response".into(),
    })
}

pub(crate) fn is_write(r: &Record) -> bool {
    matches!(r.method.as_str(), "PUT" | "POST" | "DELETE")
}

/// Whether what a key holds is another object once `r` is done: a part of an
/// upload is none.
fn writes_whole(r: &Record) -> bool {
    matches!(
        r.kind.as_str(),
        "PutObject" | "CopyObject" | "CompleteMultipartUpload" | "DeleteObject"
    )
}

pub(crate) fn header<'a>(r: &'a Record, name: &str) -> Option<&'a str> {
    r.request_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

pub(crate) fn response_header<'a>(r: &'a Record, name: &str) -> Option<&'a str> {
    r.response_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

/// Whether a listing is a page after the first: it carries, not empty,
/// where the page before ended (V2's token or `start-after`, ListObjects'
/// `marker`, ListObjectVersions' `key-marker`). An empty one (`?marker=`)
/// is a first page, as the store reads it. One rule for every reader.
pub(crate) fn later_page(r: &Record) -> bool {
    ["continuation-token", "marker", "start-after", "key-marker"]
        .iter()
        .any(|q| query(r, q).is_some_and(|v| !v.is_empty()))
}

pub(crate) fn query<'a>(r: &'a Record, name: &str) -> Option<&'a str> {
    r.query()
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

pub(crate) fn human(b: u64) -> String {
    human_bytes(b)
}

/// A size as it is written everywhere ([`sonde_fmt::bytes`]).
pub(crate) fn human_bytes(b: u64) -> String {
    sonde_fmt::bytes(b)
}

/// Payload bytes a request uploads (not the XML of Create / Complete).
pub(crate) fn data_bytes(r: &Record) -> u64 {
    match r.kind.as_str() {
        "PutObject" | "UploadPart" => r.request_bytes.get().unwrap_or(0),
        _ => 0,
    }
}

/// Files written by requests (keys, once each, in order) and their bytes.
fn written<'a>(rs: &[&'a Record], except: Option<&str>) -> (Vec<&'a str>, u64) {
    let mut keys: Vec<&str> = Vec::new();
    let mut bytes = 0;
    for r in rs
        .iter()
        .filter(|r| matches!(r.method.as_str(), "PUT" | "POST"))
    {
        let Some(k) = r.key.as_deref() else { continue };
        if Some(k) == except {
            continue;
        }
        bytes += data_bytes(r);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    (keys, bytes)
}

fn file_name(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

fn parent(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(p, _)| p)
}

/// Builds an episode from records (any order).
pub(crate) fn build(
    shape: Shape,
    format: Option<Format>,
    title: Vec<Phrase>,
    rs: Vec<&Record>,
) -> Episode {
    built(shape, format, Said::phrases(title), rs)
}

fn built(shape: Shape, format: Option<Format>, said: Said, mut rs: Vec<&Record>) -> Episode {
    rs.sort_by_key(|r| (r.time, r.id));
    let start = rs.first().map(|r| r.time).unwrap_or_default();
    let end = rs.iter().map(|r| end_of(r)).max().unwrap_or(start);
    let last = rs.last().copied();
    let outcome = match last {
        Some(r) if refused(r) => Outcome::Refused,
        Some(r) => failure(r).map_or(Outcome::Ok, Outcome::Failed),
        None => Outcome::Ok,
    };
    let mut e = Episode {
        shape,
        format,
        said,
        start,
        end,
        records: rs.iter().map(|r| r.id).collect::<Vec<u64>>().into(),
        bytes_up: rs.iter().map(|r| r.request_bytes.get().unwrap_or(0)).sum(),
        bytes_down: rs
            .iter()
            .filter(|r| !r.is_error())
            .map(|r| r.response_bytes.get().unwrap_or(0))
            .sum(),
        not_found: rs.iter().filter(|r| crate::summary::is_miss(r)).count() as u32,
    };
    if outcome != Outcome::Ok {
        e.more().outcome = outcome;
    }
    e
}

impl Said {
    fn phrases(title: Vec<Phrase>) -> Said {
        Said::More(Box::new(More {
            title: title.into(),
            notes: Vec::new(),
            outcome: Outcome::Ok,
        }))
    }
}

/// How long a format's buffer waits for its commit point.
pub(crate) const IDLE: i64 = 2_000;
/// Lookups closer than this belong to one burst.
const BURST: i64 = 250;

/// Groups records into episodes, in time order.
pub fn episodes(records: &[Record]) -> Vec<Episode> {
    let mut sorted: Vec<&Record> = records.iter().collect();
    sorted.sort_unstable_by_key(|r| (r.time, r.id));
    let mut used = vec![false; sorted.len()];
    // (room for an operation a request, the most there can be: what is not
    // used is never touched, and given back at the end without a copy)
    let mut out = Vec::with_capacity(records.len());

    // a completed multipart upload of a format's file is one write of it
    let tables = Tables::of(&sorted);
    let mut units = multipart(&sorted, &tables, &mut used, &mut out);
    // a format's write retried is still that write: its attempts go with it to the step
    units.extend(retries(&sorted, &tables, &mut used, &mut out));

    // what is left, in order: format steps, bursts of lookups, listings, single requests
    // (a unit by its place: of the units, or a request on its own)
    enum Item {
        Unit(u32),
        One(u32),
    }
    let unit_of = |item: &Item| -> &[&Record] {
        match *item {
            Item::Unit(u) => &units[u as usize],
            Item::One(i) => std::slice::from_ref(&sorted[i as usize]),
        }
    };
    let mut items: Vec<Item> = (0..units.len() as u32).map(Item::Unit).collect();
    items.extend(
        (0..sorted.len())
            .filter(|i| !used[*i])
            .map(|i| Item::One(i as u32)),
    );
    drop(used);
    items.sort_unstable_by_key(|item| {
        let first = unit_of(item)[0];
        (first.time, first.id)
    });
    // one buffer a table (its bucket, root and format): two tables of a
    // format written at once are each their own steps
    let mut buffers: Vec<(Table, Vec<&Record>)> = Vec::new();
    // files flushed with no commit yet, by table: a later one may take them
    let mut waiting = Waiting::default();
    let mut probe: Vec<&Record> = Vec::new();
    let mut listing: Vec<&Record> = Vec::new();
    // requests that are nothing more: most of a large run, made into
    // operations together once the rest is placed
    let mut alone: Vec<&Record> = Vec::new();
    // those to a tool's own store, by store: cut into its operations together
    let mut stores = crate::stores::Work::default();
    for item in &items {
        let unit = unit_of(item);
        // a unit's last record stands for it: the Complete of an upload
        let r = *unit.last().expect("units are not empty");
        // idle buffers flush before anything newer is placed
        flush_idle(&mut buffers, r.time, &tables, &mut out, &mut waiting);
        if !probe.is_empty() && (r.time - probe.last().unwrap().time).num_milliseconds() > BURST {
            out.extend(flush_probe(std::mem::take(&mut probe)));
        }
        if let Some((f, root)) = tables.table_of(r) {
            let part = tables.part(r);
            let table = (f, r.bucket.as_deref(), root);
            let pos = match buffers.iter().position(|(t, _)| *t == table) {
                Some(p) => p,
                None => {
                    buffers.push((table, Vec::new()));
                    buffers.len() - 1
                }
            };
            buffers[pos].1.extend(unit.iter());
            if is_write(r) && part.as_ref().is_some_and(Part::commits) {
                let (_, mut rs) = buffers.remove(pos);
                waiting.committed(table, r, &rs, &mut out);
                let others = waiting.others(table, r, &mut rs);
                if !others.is_empty() {
                    buffers.push((table, others));
                }
                out.extend(step(f, rs, &tables));
            }
            continue;
        }
        if let Some((tool, root)) = tables.store_of(r) {
            stores.add((tool, r.bucket.as_deref(), root), unit);
            continue;
        }
        if r.kind == "ListObjectsV2" || r.kind == "ListObjects" {
            let same = listing.last().is_some_and(|l: &&Record| {
                l.bucket == r.bucket && query(l, "prefix") == query(r, "prefix")
            });
            let continued = later_page(r);
            if same && continued {
                listing.push(r);
                continue;
            }
            if !listing.is_empty() {
                out.push(flush_listing(std::mem::take(&mut listing)));
            }
            listing.push(r);
            continue;
        }
        if is_miss(r) {
            probe.push(r);
            continue;
        }
        alone.push(r);
    }
    // (let go before what is made of them: 20 MB at a million)
    drop((items, units, sorted));
    out.extend(alone.iter().map(|r| single(r)));
    drop(alone);
    for (table, rs) in buffers {
        waiting.flush(table, rs, &tables, &mut out);
    }
    waiting.settle(records, &mut out);
    out.extend(stores.operations());
    if !probe.is_empty() {
        out.extend(flush_probe(probe));
    }
    if !listing.is_empty() {
        out.push(flush_listing(listing));
    }
    // (an operation's first request is its own: no two are equal)
    out.sort_unstable_by_key(|e| (e.start, e.records.first().copied()));
    out.shrink_to_fit();
    out
}

/// A table a run reads or writes: its format, its bucket and its root.
type Table<'a> = (Format, Option<&'a str>, &'a str);

fn flush_idle<'a>(
    buffers: &mut Vec<(Table<'a>, Vec<&'a Record>)>,
    now: DateTime<Utc>,
    tables: &Tables,
    out: &mut Vec<Episode>,
    waiting: &mut Waiting<'a>,
) {
    let mut i = 0;
    while i < buffers.len() {
        let last = buffers[i].1.last().map(|r| r.time).unwrap_or(now);
        if (now - last).num_milliseconds() > IDLE {
            let (table, rs) = buffers.remove(i);
            waiting.flush(table, rs, tables, out);
        } else {
            i += 1;
        }
    }
}

/// `{op} {bucket}/{key}`: a request's title.
fn request_phrase(op: reqlog::Name, bucket: Option<&str>, key: Option<&str>) -> Phrase {
    let target = match (bucket, key) {
        (Some(b), Some(k)) => format!("{b}/{k}"),
        (Some(b), None) => format!("{b}/"),
        _ => "/".into(),
    };
    p_shared(
        "request",
        &[("op", op.as_str().into()), ("target", target.into())],
    )
}

/// A request that is nothing more, an operation of its own: most of a large
/// run, so its title is held as the request's own words
/// ([`Said::Request`]) when they are all it says.
pub(crate) fn single(r: &Record) -> Episode {
    let sized =
        matches!(r.method.as_str(), "PUT" | "POST") && r.request_bytes.get().unwrap_or(0) > 0;
    let mut title = Said::Request {
        op: r.kind,
        bucket: r.bucket.clone(),
        key: r.key.clone(),
        sized,
        listed: false,
    };
    let prefix = r
        .query()
        .iter()
        .find(|(k, _)| k == "prefix")
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty());
    if let (Some(x), None) = (prefix, &r.key) {
        title = Said::Request {
            op: r.kind,
            bucket: r.bucket.clone(),
            key: Some(x.clone()),
            sized,
            listed: true,
        };
    } else if let Some(x) = prefix {
        let mut said = vec![
            request_phrase(r.kind, r.bucket.as_deref(), r.key.as_deref()),
            p("request.prefix", &[("prefix", x.to_string())]),
        ];
        if sized {
            said.push(p(
                "size",
                &[("size", human(r.request_bytes.get().unwrap_or(0)))],
            ));
        }
        title = Said::phrases(said);
    }
    let mut e = built(Shape::Request, None, title, vec![r]);
    conditional_note(&mut e, &[r]);
    e
}

fn conditional_note(e: &mut Episode, rs: &[&Record]) {
    if rs.iter().any(|r| header(r, "if-none-match") == Some("*")) {
        e.note(p("cond.create", &[]));
    } else if rs
        .iter()
        .any(|r| is_write(r) && header(r, "if-match").is_some())
    {
        e.note(p("cond.write", &[]));
    }
    if rs.iter().any(|r| r.status == Some(412)) {
        e.note(p("race", &[]));
    }
}

fn flush_probe(rs: Vec<&Record>) -> Vec<Episode> {
    if rs.len() < 3 {
        return rs.into_iter().map(single).collect();
    }
    let bucket = rs[0].bucket.clone().unwrap_or_default();
    let dirs: Vec<&str> = rs
        .iter()
        .map(|r| parent(r.key.as_deref().unwrap_or("")))
        .collect();
    let dir = if dirs.iter().all(|d| *d == dirs[0]) {
        format!("{bucket}/{}/", dirs[0])
    } else {
        format!("{bucket}/")
    };
    let n = rs.len();
    vec![build(
        Shape::Probe,
        None,
        vec![p("probe", &[("n", n.to_string()), ("dir", dir)])],
        rs,
    )]
}

fn flush_listing(rs: Vec<&Record>) -> Episode {
    if rs.len() == 1 {
        return single(rs[0]);
    }
    let prefix = query(rs[0], "prefix").unwrap_or("");
    let bucket = rs[0].bucket.as_deref().unwrap_or_default().to_string();
    let n = rs.len();
    build(
        Shape::Listing,
        None,
        vec![p(
            "listing",
            &[
                ("bucket", bucket),
                ("prefix", prefix.to_string()),
                ("n", n.to_string()),
            ],
        )],
        rs,
    )
}

/// CreateMultipartUpload, its parts and Complete or Abort, by upload id.
/// Completed uploads of a format's files are returned as units (they become
/// writes of a step); every other upload is an episode.
fn multipart<'a>(
    sorted: &[&'a Record],
    tables: &Tables,
    used: &mut [bool],
    out: &mut Vec<Episode>,
) -> Vec<Vec<&'a Record>> {
    let mut units = Vec::new();
    use std::collections::{HashMap, VecDeque};
    // upload id → record indexes; creates wait for the first upload id seen on their key
    let mut groups: Vec<(Option<String>, String, Vec<usize>)> = Vec::new();
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    // by key, the uploads no part has named yet: the one whose creates have
    // all failed so far (a create tried again joins it; there is one at
    // most), and those a create began, oldest first
    #[derive(Default)]
    struct Waiting {
        failed: Option<usize>,
        begun: VecDeque<usize>,
    }
    let mut waiting: HashMap<String, Waiting> = HashMap::new();
    let key_of = |r: &Record| {
        format!(
            "{}/{}",
            r.bucket.as_deref().unwrap_or(""),
            r.key.as_deref().unwrap_or("")
        )
    };
    for (i, r) in sorted.iter().enumerate() {
        match r.kind.as_str() {
            // a Create that failed and was tried again is part of the upload that followed
            "CreateMultipartUpload" => {
                let key = key_of(r);
                let w = waiting.entry(key.clone()).or_default();
                let g = match w.failed.take() {
                    Some(g) => {
                        groups[g].2.push(i);
                        g
                    }
                    None => {
                        groups.push((None, key, vec![i]));
                        groups.len() - 1
                    }
                };
                if r.is_error() {
                    w.failed = Some(g);
                } else {
                    w.begun.push_back(g);
                }
            }
            "UploadPart"
            | "UploadPartCopy"
            | "CompleteMultipartUpload"
            | "AbortMultipartUpload"
            | "ListParts"
            | "GetPart" => {
                let Some(id) = query(r, "uploadId") else {
                    continue;
                };
                let g = match by_id.get(id) {
                    Some(&g) => g,
                    None => {
                        let key = key_of(r);
                        // the upload a successful Create began
                        let pending = waiting.get_mut(&key).and_then(|w| w.begun.pop_front());
                        let g = match pending {
                            Some(g) => g,
                            None => {
                                groups.push((None, key, Vec::new()));
                                groups.len() - 1
                            }
                        };
                        groups[g].0 = Some(id.to_string());
                        by_id.insert(id, g);
                        g
                    }
                };
                groups[g].2.push(i);
            }
            _ => {}
        }
    }
    for (_, key, idx) in groups {
        // Creates that failed and were never tried again began nothing: single requests
        if idx
            .iter()
            .all(|&i| sorted[i].is_error() && sorted[i].kind == "CreateMultipartUpload")
        {
            continue;
        }
        for &i in &idx {
            used[i] = true;
        }
        let rs: Vec<&Record> = idx.iter().map(|&i| sorted[i]).collect();
        let parts = rs
            .iter()
            .filter(|r| r.kind.starts_with("UploadPart"))
            .count();
        let bytes: u64 = rs
            .iter()
            .filter(|r| r.kind == "UploadPart")
            .map(|r| r.request_bytes.get().unwrap_or(0))
            .sum();
        let completed = rs.iter().any(completes);
        let aborted = rs.iter().any(|r| r.kind == "AbortMultipartUpload");
        // parts with no create: begun before the recording (an imported
        // log's window), so whether it completed is not known
        let begun = rs.iter().any(|r| r.kind == "CreateMultipartUpload");
        let formatted = tables.part(rs[0]).is_some() || tables.store_of(rs[0]).is_some();
        if completed && formatted {
            let mut unit = rs;
            unit.sort_by_key(|r| (r.kind == "CompleteMultipartUpload", r.time, r.id));
            units.push(unit);
            continue;
        }
        let mut title = vec![p(
            "mpu",
            &[
                ("key", key),
                ("n", parts.to_string()),
                ("s", plural(parts)),
                ("size", human(bytes)),
            ],
        )];
        if aborted && !completed {
            title.push(p("mpu.aborted", &[]));
        } else if !completed && begun {
            title.push(p("mpu.open", &[]));
        }
        let mut e = build(Shape::Multipart, None, title, rs);
        if !completed && !aborted && begun {
            e.note(p("mpu.billed", &[]));
        }
        out.push(e);
    }
    units
}

/// Whether a request completed its upload in the store: a Complete the
/// store answered well, the program told so or not (a trial that loses the
/// answer says what the store's was, in `x-sonde-store-status`).
fn completes(r: &&Record) -> bool {
    r.kind == "CompleteMultipartUpload"
        && (!r.is_error()
            || response_header(r, "x-sonde-store-status").is_some_and(|s| s.starts_with('2')))
}

/// Whether sonde failed the request in the store's place.
pub(crate) fn sondes_fault(r: &Record) -> bool {
    r.rare().injected.is_some() && response_header(r, "x-sonde-fault").is_some()
}

/// The statuses a retry is owed for: the ones the AWS SDKs send again. A 501
/// or a 505 is the store's answer however often it is asked, like a 404.
/// Asked only through [`retryable`], which reads the code as well.
fn status_owes_retry(status: u16) -> bool {
    matches!(status, 408 | 429 | 500 | 502 | 503 | 504)
}

/// The S3 codes a retry is owed for, whatever status they come with: S3
/// sends `RequestTimeout` as a 400, and `RequestTimeTooSkewed` as a 403 to
/// a request an SDK signs again, its clock set by the answer's `Date`; and
/// `ExpiredToken` (400 or 403), which an SDK sends again with credentials
/// it fetches anew (every AWS SDK but Kotlin's, from December 2026's
/// versions: [`REFRESHES_FROM`]): one retried into an answer is the
/// credentials' turn coming, no failure of the run's.
const CODES_OWE_RETRY: &[&str] = &[
    "SlowDown",
    "RequestTimeout",
    "RequestTimeTooSkewed",
    "ExpiredToken",
];

/// The SDKs that, answered `ExpiredToken`, fetch credentials anew and send
/// the request again themselves, by their user agent's product, and from
/// which version (the AWS SDKs and Tools reference, "credential refresh",
/// December 2026). Rust's says no version of its own in its agent.
const REFRESHES_FROM: &[(&str, [u32; 3])] = &[
    ("aws-cli", [2, 44, 0]),
    ("botocore", [1, 45, 0]),
    ("boto3", [1, 45, 0]),
    ("aws-sdk-java", [2, 61, 0]),
    ("aws-sdk-go-v2", [1, 50, 0]),
    ("aws-sdk-js", [3, 1190, 0]),
    ("aws-sdk-dotnet", [4, 1, 23]),
    ("aws-sdk-php", [3, 414, 0]),
    ("aws-sdk-ruby", [3, 276, 0]),
    ("aws-sdk-cpp", [1, 11, 950]),
];

/// What to do of requests given up on `ExpiredToken`, of a log the program
/// signed itself (an import; in a recorded run sonde signs each request
/// again, and the keys refused are its own): an SDK older than the one
/// that refreshes them ([`REFRESHES_FROM`]) is to be upgraded; else the
/// credentials came expired from their source. None when none was given up.
pub(crate) fn expired_note(records: &[Record], header: &crate::run::RunHeader) -> Option<Phrase> {
    if !header.url.is_empty() {
        return None;
    }
    let given = crate::signals::gave_up(records);
    let expired: Vec<&Record> = records
        .iter()
        .zip(given)
        .filter(|(r, g)| *g && code_of(r) == Some("ExpiredToken"))
        .map(|(r, _)| r)
        .collect();
    let first = *expired.first()?;
    let n = expired.len();
    let older = REFRESHES_FROM.iter().find_map(|(product, from)| {
        let v = sonde_proxy::callers::version_of(first, product)?;
        // (the AWS CLI v1's agent names botocore, which it is)
        if *product == "aws-cli" && v[0] < 2 {
            return None;
        }
        Some((v < *from).then(|| from.map(|x| x.to_string()).join(".")))
    });
    Some(match (older.flatten(), sonde_proxy::callers::sdk(first)) {
        (Some(min), Some(sdk)) => p(
            "limit.expired.upgrade",
            &[
                ("n", n.to_string()),
                ("s", plural(n)),
                ("sdk", sdk),
                ("min", min),
            ],
        ),
        _ => p(
            "limit.expired.source",
            &[("n", n.to_string()), ("s", plural(n))],
        ),
    })
}

/// S3's code of an answer: in its error document, or, for an answer sonde
/// gave in the store's place, at the head of what the record keeps
/// (`SlowDown: sonde answered …`).
pub(crate) fn code_of(r: &Record) -> Option<&str> {
    if let Some(c) = s3_code(r) {
        return Some(c);
    }
    let (code, _) = r.rare().error_body.as_deref()?.split_once(": ")?;
    (r.rare().injected.is_some()
        && !code.is_empty()
        && code.chars().all(|c| c.is_ascii_alphanumeric()))
    .then_some(code)
}

/// Whether a client is expected to send the request again: no answer (or
/// one cut short), a status that says so (408, 429, 500, 502, 503, 504), or
/// a code that does ([`CODES_OWE_RETRY`]). The one rule: the trial's
/// verdict, the retries read from a run and the signals all ask this.
pub(crate) fn retryable(r: &Record) -> bool {
    r.rare().transport_error.is_some()
        || r.status.is_some_and(status_owes_retry)
        || code_of(r).is_some_and(|c| CODES_OWE_RETRY.contains(&c))
        // the SDKs send a Complete or a copy again on an InternalError
        || a_5xx_in_2xx(r)
}

/// Whether a 2xx whose body is an `<Error>` stands for a 5xx: its code is
/// InternalError or ServiceUnavailable, or it named none (D-453). The
/// retries and the bill ([`crate::profile::billed`]) both ask this.
pub(crate) fn a_5xx_in_2xx(r: &Record) -> bool {
    r.is_error_in_2xx()
        && code_of(r).is_none_or(|c| c == "InternalError" || c == "ServiceUnavailable")
}

/// A request repeated after a retryable failure. A retried write of a
/// format's file (a commit, a manifest) is returned as a unit, so the step it
/// belongs to keeps it, attempts and all.
fn retries<'a>(
    sorted: &[&'a Record],
    tables: &Tables,
    used: &mut [bool],
    out: &mut Vec<Episode>,
) -> Vec<Vec<&'a Record>> {
    let mut units = Vec::new();
    // a request's identity: what a retry of it repeats
    type Identity<'r> = (
        &'r str,
        Option<&'r str>,
        Option<&'r str>,
        &'r [(reqlog::Text, reqlog::Text)],
    );
    fn identity<'r>(r: &'r Record) -> Identity<'r> {
        (
            r.method.as_str(),
            r.bucket.as_deref(),
            r.key.as_deref(),
            r.query(),
        )
    }
    // the records of each identity a retryable failure has, in time order: a
    // failure looks for its retry among them, not among every later request
    // (an outage is thousands of failures, each of a key of its own)
    let mut of: std::collections::HashMap<Identity, Vec<usize>> = Default::default();
    for (i, r) in sorted.iter().enumerate() {
        if !used[i] && retryable(r) {
            of.entry(identity(r)).or_default();
        }
    }
    if of.is_empty() {
        return units;
    }
    for (i, r) in sorted.iter().enumerate() {
        if let Some(same) = of.get_mut(&identity(r)) {
            same.push(i);
        }
    }
    for i in 0..sorted.len() {
        if used[i] || !retryable(sorted[i]) {
            continue;
        }
        let same = &of[&identity(sorted[i])];
        let mut chain = vec![i];
        for &j in &same[same.partition_point(|&j| j <= i)..] {
            let last = sorted[*chain.last().unwrap()];
            if (sorted[j].time - last.time).num_seconds() > 60 {
                break;
            }
            if !used[j] {
                chain.push(j);
                if !retryable(sorted[j]) {
                    break;
                }
            }
        }
        if chain.len() > 1 {
            for &c in &chain {
                used[c] = true;
            }
            let rs: Vec<&Record> = chain.iter().map(|&c| sorted[c]).collect();
            let last = *rs.last().expect("a chain has records");
            if tables.format_of(last).is_some() && is_write(last) && !retryable(last) {
                units.push(rs);
                continue;
            }
            let first = failure(rs[0]).unwrap_or_default();
            let n = rs.len() - 1;
            let target = rs[0].key.as_deref().unwrap_or_default().to_string();
            let mut e = build(
                Shape::Retry,
                None,
                vec![p(
                    "retry",
                    &[
                        ("op", rs[0].kind.to_string()),
                        ("target", target),
                        ("n", n.to_string()),
                        ("first", first),
                    ],
                )],
                rs,
            );
            let wait = e.millis();
            e.note(p("retry.wait", &[("ms", format!("{wait:.0}"))]));
            out.push(e);
        }
    }
    units
}

/// The directory of a request: its key's parent, or a listing's prefix.
fn dir_of(r: &Record) -> String {
    match &r.key {
        Some(k) => parent(k).to_string(),
        None => query(r, "prefix")
            .unwrap_or("")
            .trim_end_matches('/')
            .to_string(),
    }
}

/// A commit point with what led to it. Bursts of lookups in another
/// directory (SlateDB probing for the newest WAL while writing a manifest)
/// are steps of their own.
fn step(f: Format, mut rs: Vec<&Record>, tables: &Tables) -> Vec<Episode> {
    let mut out = Vec::new();
    // reads of the table one after another before it are operations of their
    // own; the last may be what the commit is made of (a merge)
    // (what was written before is the commit's: no read parts them)
    let wrote = (rs.iter().position(|r| awaits(r, tables))).unwrap_or(rs.len());
    let from = tables.reads_of(f, &rs);
    let (_, before) = from.split_last().unwrap_or((&0, &[]));
    if let Some(last) = before.iter().copied().rfind(|at| *at > 0 && *at <= wrote) {
        let commits = rs.split_off(last);
        out.extend(loose(f, rs, tables));
        rs = commits;
    }
    let commit = *rs.last().expect("a step has its commit");
    let home = dir_of(commit);
    let mut by_dir: Vec<(String, Vec<&Record>)> = Vec::new();
    for r in &rs[..rs.len() - 1] {
        let d = dir_of(r);
        match by_dir.iter_mut().find(|(x, _)| *x == d) {
            Some((_, v)) => v.push(r),
            None => by_dir.push((d, vec![r])),
        }
    }
    let mut kept: Vec<&Record> = Vec::new();
    for (d, group) in by_dir {
        // a search: misses on 3+ different numbered files (WAL ids, commits)
        let mut ids: Vec<u64> = group
            .iter()
            .filter(|r| is_miss(r))
            .filter_map(|r| match r.key.as_deref().and_then(part_of) {
                Some(Part::SlateWal(n) | Part::SlateManifest(n) | Part::DeltaCommit(n)) => Some(n),
                _ => None,
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if d != home && ids.len() >= 3 && group.iter().all(|r| !is_write(r)) {
            out.extend(loose(f, group, tables));
        } else {
            kept.extend(group);
        }
    }
    kept.push(commit);
    out.push(commit_step(f, kept));
    out
}

fn commit_step(f: Format, mut rs: Vec<&Record>) -> Episode {
    rs.sort_by_key(|r| (r.time, r.id));
    let commit = *rs
        .iter()
        .rev()
        .find(|r| {
            is_write(r)
                && r.key
                    .as_deref()
                    .and_then(part_of)
                    .is_some_and(|p| p.commits())
        })
        .expect("a step has its commit");
    let part = commit
        .key
        .as_deref()
        .and_then(part_of)
        .expect("a commit has a part");
    let commit_key = commit.key.as_deref();
    // the commit file and how it was written (one PUT, or an upload's parts)
    let size: u64 = rs
        .iter()
        .filter(|r| r.key.as_deref() == commit_key)
        .map(|r| data_bytes(r))
        .sum();
    let before: Vec<&Record> = rs
        .iter()
        .copied()
        .filter(|r| r.key.as_deref() != commit_key || !is_write(r))
        .filter(|r| r.id != commit.id)
        .collect();
    let deleted = commit.method == "DELETE";
    let mut title = vec![match (&part, deleted) {
        (_, true) => p(
            "step.deleted",
            &[(
                "file",
                file_name(commit.key.as_deref().unwrap_or("")).to_string(),
            )],
        ),
        (Part::SlateManifest(n), _) => p("slate.manifest", &[("n", n.to_string())]),
        (Part::SlateWal(n), _) if size == 0 => p("slate.wal.empty", &[("n", n.to_string())]),
        (Part::SlateWal(n), _) => p("slate.wal", &[("n", n.to_string()), ("size", human(size))]),
        (Part::SlateSst, _) => p("slate.sst", &[("size", human(size))]),
        (Part::SlateCompactions(n), _) => p("slate.compactions", &[("n", n.to_string())]),
        (Part::IcebergMetadata(Some(v)), _) => p("iceberg.metadata.v", &[("v", v.to_string())]),
        (Part::IcebergMetadata(None), _) | (Part::IcebergVersionHint, _) => {
            p("iceberg.metadata", &[])
        }
        (Part::DeltaCommit(n), _) => p("delta.commit", &[("n", n.to_string())]),
        (Part::DeltaCheckpoint, _) => p("delta.checkpoint", &[]),
        (Part::DeltaLastCheckpoint, _) => p("delta.last", &[]),
        (Part::DeltaStagedCommit(n), _) => p("delta.staged", &[("n", n.to_string())]),
        (Part::LanceManifest(v), _) => p("lance.commit", &[("v", v.to_string())]),
        (
            Part::HudiInstant {
                instant,
                action,
                metadata,
                ..
            },
            _,
        ) => p(
            if *metadata {
                "hudi.metadata"
            } else {
                "hudi.instant"
            },
            &[("action", action.clone()), ("instant", instant.clone())],
        ),
        (Part::HudiProperties, _) => p("hudi.properties", &[]),
        (Part::LanceTag | Part::LanceBranch, _) => {
            let file = file_name(commit.key.as_deref().unwrap_or(""));
            let name = file.trim_end_matches(".json").to_string();
            p(
                match part {
                    Part::LanceTag => "lance.tag",
                    _ => "lance.branch",
                },
                &[("name", name)],
            )
        }
        (Part::IcechunkRepo, _) => p("icechunk.commit", &[]),
        (Part::IcechunkRef, _) => {
            let dir = parent(commit.key.as_deref().unwrap_or(""));
            p("icechunk.ref", &[("name", file_name(dir).to_string())])
        }
        (Part::PaimonSnapshot(n), _) => p("paimon.snapshot", &[("n", n.to_string())]),
        (Part::PaimonHint, _) => p(
            "paimon.hint",
            &[(
                "file",
                file_name(commit.key.as_deref().unwrap_or("")).to_string(),
            )],
        ),
        (Part::PaimonSchema(n), _) => p("paimon.schema", &[("n", n.to_string())]),
        _ => p(
            "step.other",
            &[
                ("op", commit.kind.to_string()),
                ("key", commit.key.as_deref().unwrap_or_default().to_string()),
            ],
        ),
    }];
    // files written on the way to the commit (data files, manifests)
    let (files, bytes) = written(&before, commit_key);
    let listed = before
        .iter()
        .filter(|r| r.key.is_none())
        .filter_map(|r| listed_format(query(r, "prefix").unwrap_or("")).map(|(_, d)| d))
        .next();
    if f == Format::Lance {
        // what the commit brought, by what its files are (the transaction
        // file says it too, but its body is not kept)
        let of = |want: fn(&Part) -> bool| {
            let mut keys: Vec<&str> = before
                .iter()
                .filter(|r| is_write(r) && !r.is_error())
                .filter(|r| r.key.as_deref().and_then(part_of).is_some_and(|p| want(&p)))
                .filter_map(|r| r.key.as_deref())
                .collect();
            keys.sort_unstable();
            keys.dedup();
            let bytes: u64 = before
                .iter()
                .filter(|r| is_write(r) && r.key.as_deref().is_some_and(|k| keys.contains(&k)))
                .map(|r| data_bytes(r))
                .sum();
            (keys.len(), bytes)
        };
        let (data, data_bytes) = of(|p| matches!(p, Part::LanceData));
        let (blobs, blob_bytes) = of(|p| matches!(p, Part::LanceBlob));
        let (index, index_bytes) = of(|p| matches!(p, Part::LanceIndex));
        let (deletions, _) = of(|p| matches!(p, Part::LanceDeletion));
        if data > 0 {
            title.push(p(
                "lance.data",
                &[
                    ("n", data.to_string()),
                    ("s", plural(data)),
                    ("size", human(data_bytes)),
                ],
            ));
        }
        if blobs > 0 {
            title.push(p(
                "lance.blobs",
                &[
                    ("n", blobs.to_string()),
                    ("s", plural(blobs)),
                    ("size", human(blob_bytes)),
                ],
            ));
        }
        if index > 0 {
            title.push(p("lance.index", &[("size", human(index_bytes))]));
        }
        if deletions > 0 {
            title.push(p("lance.deletions", &[]));
        }
    } else if matches!(f, Format::Hudi | Format::Paimon | Format::Icechunk) {
        // the data files alone: an instant's own states, markers and
        // manifests are how it commits, not what it brought
        let data: Vec<&str> = files
            .iter()
            .copied()
            .filter(|k| part_of(k).is_some_and(|p| p.is_content()))
            .collect();
        let bytes: u64 = before
            .iter()
            .filter(|r| r.key.as_deref().is_some_and(|k| data.contains(&k)))
            .map(|r| data_bytes(r))
            .sum();
        if !data.is_empty() {
            title.push(p(
                "step.files",
                &[
                    ("n", data.len().to_string()),
                    ("s", plural(data.len())),
                    ("size", human(bytes)),
                ],
            ));
        }
    } else if !files.is_empty() {
        title.push(p(
            "step.files",
            &[
                ("n", files.len().to_string()),
                ("s", plural(files.len())),
                ("size", human(bytes)),
            ],
        ));
    }
    let mut e = build(Shape::Step, Some(f), title, rs.clone());
    conditional_note(&mut e, &[commit]);
    if let Some(d) = listed {
        e.note(p("after.listing", &[("dir", d.to_string())]));
    }
    let lookups = before
        .iter()
        .filter(|r| !is_write(r) && r.key.is_some())
        .count();
    if lookups > 0 {
        let misses = before.iter().filter(|r| is_miss(r)).count();
        let n = lookups.to_string();
        e.note(match misses {
            0 => p("after.reads", &[("n", n), ("s", plural(lookups))]),
            m if m == lookups => p("after.misses", &[("n", n), ("s", plural(lookups))]),
            m => p("after.mixed", &[("n", n), ("m", m.to_string())]),
        });
    }
    e
}

/// Whether a request wrote a file a commit has to name for anyone to read
/// it: data, an index, a manifest. A log's checksum, a marker, an instant
/// asked for or begun is none.
pub(crate) fn awaits(r: &Record, tables: &Tables) -> bool {
    use Part::*;
    matches!(r.method.as_str(), "PUT" | "POST")
        && tables.part(r).is_some_and(|p| {
            !matches!(
                p,
                DeltaChecksum(_)
                    | DeltaCompacted
                    | HudiMarker
                    | HudiProperties
                    | HudiInstant { .. }
                    | SlateGcBoundary
                    | IcechunkOld
            )
        })
}

/// The instant in a Hudi data file's name, and whether it is sure to be the
/// commit the file is of: a base file's is, a log file's may be its base's.
pub(crate) fn instant_of(key: &str) -> Option<(&str, bool)> {
    if part_of(key) != Some(Part::HudiData) {
        return None;
    }
    let name = file_name(key);
    match name.strip_prefix('.') {
        // (`.<file>_<instant>.log.<n>_<token>`)
        Some(log) => Some((log.split_once(".log.")?.0.rsplit_once('_')?.1, false)),
        None => Some((name.rsplit_once('_')?.1.split('.').next()?, true)),
    }
}

/// Files of tables written more than [`IDLE`] before anything committed
/// them: what became of each group is known once a commit of its table
/// comes, or the run ends.
#[derive(Default)]
struct Waiting<'a> {
    of: std::collections::HashMap<Table<'a>, Vec<Group<'a>>>,
    /// Those a commit came after that may or may not name them.
    unsure: Vec<Group<'a>>,
    /// The tables whose metadata the run wrote itself.
    own: std::collections::HashSet<Table<'a>>,
    /// The Hudi instants completed of each table, and when.
    done: std::collections::HashMap<Table<'a>, std::collections::HashMap<String, DateTime<Utc>>>,
}

struct Group<'a> {
    /// Its operation, by its place.
    at: usize,
    rs: Vec<&'a Record>,
    /// When a commit came after it.
    committed: Option<DateTime<Utc>>,
}

impl<'a> Waiting<'a> {
    /// A buffer let go with no commit in it: operations of their own.
    fn flush(
        &mut self,
        table: Table<'a>,
        rs: Vec<&'a Record>,
        tables: &Tables,
        out: &mut Vec<Episode>,
    ) {
        let wrote: Vec<&Record> = (rs.iter().copied())
            .filter(|r| awaits(r, tables) && !r.is_error())
            .collect();
        out.extend(loose(table.0, rs, tables));
        if !wrote.is_empty() {
            // (a buffer that wrote is one operation)
            self.of.entry(table).or_default().push(Group {
                at: out.len() - 1,
                rs: wrote,
                committed: None,
            });
        }
    }

    /// A commit point of `table` was written, with what led to it.
    fn committed(
        &mut self,
        table: Table<'a>,
        commit: &'a Record,
        step: &[&'a Record],
        out: &mut [Episode],
    ) {
        let part = commit.key.as_deref().and_then(part_of);
        if matches!(part, Some(Part::IcebergMetadata(_))) {
            self.own.insert(table);
        }
        let names = part.as_ref().is_some_and(Part::names_files);
        if commit.is_error() || commit.method == "DELETE" || !names {
            return;
        }
        let hudi = if let Some(Part::HudiInstant { instant, .. }) = &part {
            let done = self.done.entry(table).or_default();
            done.entry(instant.clone()).or_insert(commit.time);
            true
        } else {
            false
        };
        let mut left = self.of.remove(&table).unwrap_or_default().into_iter();
        let mut stay = Vec::new();
        while let Some(mut g) = left.next() {
            if hudi {
                // the files' names say whose they are
                let done = &self.done[&table];
                let of = |r: &Record| {
                    r.key.as_deref().and_then(instant_of).map(|(i, sure)| {
                        // (a log file written once its instant was done has its base's)
                        (done.get(i).is_some_and(|at| sure || r.time < *at), sure)
                    })
                };
                if g.rs.iter().any(|r| of(r) == Some((false, true))) {
                    stay.push(g);
                    continue;
                }
                if g.rs.iter().all(|r| of(r).is_some_and(|(there, _)| there)) {
                    g.say("loose.committed", commit.time, out);
                    continue;
                }
            }
            let later = left.as_slice().iter().flat_map(|g| &g.rs).chain(step);
            if written_again(&g.rs, later) {
                g.say("loose.again", commit.time, out);
            } else {
                g.say("loose.later", commit.time, out);
                g.committed = Some(commit.time);
                self.unsure.push(g);
            }
        }
        if !stay.is_empty() {
            self.of.insert(table, stay);
        }
    }

    /// The files among a Hudi commit's that another instant's name is on,
    /// one not completed: a second writer's, that wait for their own.
    fn others(
        &self,
        table: Table<'a>,
        commit: &Record,
        rs: &mut Vec<&'a Record>,
    ) -> Vec<&'a Record> {
        let Some(Part::HudiInstant { instant, .. }) = commit.key.as_deref().and_then(part_of)
        else {
            return Vec::new();
        };
        let done = self.done.get(&table);
        let theirs = |r: &&Record| {
            is_write(r)
                && r.method != "DELETE"
                && (r.key.as_deref().and_then(instant_of))
                    .is_some_and(|(i, _)| i != instant && !done.is_some_and(|d| d.contains_key(i)))
        };
        let (others, own) = std::mem::take(rs).into_iter().partition(theirs);
        *rs = own;
        others
    }

    /// The run is over: what no commit came after, and which of the others
    /// the run read once a commit was there.
    fn settle(mut self, records: &'a [Record], out: &mut [Episode]) {
        for (table, groups) in std::mem::take(&mut self.of) {
            // a catalog's commit is a request to the catalog: the run wrote
            // the list of its files and never the table's metadata
            let catalog = table.0 == Format::Iceberg && !self.own.contains(&table);
            let database = table.0 == Format::DuckLake;
            for g in groups {
                let listed = g
                    .rs
                    .iter()
                    .any(|r| r.key.as_deref().and_then(part_of) == Some(Part::IcebergManifestList));
                if database || catalog && listed {
                    g.say("loose.catalog", g.rs[0].time, out);
                }
            }
        }
        if self.unsure.is_empty() {
            return;
        }
        // each file's writes and reads, in order: a read is of the write
        // before it, which may be another group's
        let place = |r: &'a Record| Some((r.bucket.as_deref(), r.key.as_deref()?));
        let mut uses: std::collections::HashMap<_, Vec<&Record>> =
            (self.unsure.iter().flat_map(|g| &g.rs))
                .filter_map(|r| Some((place(r)?, Vec::new())))
                .collect();
        for r in records.iter().filter(|r| !r.is_error()) {
            if (r.method == "GET" || writes_whole(r))
                && let Some(of) = place(r).and_then(|k| uses.get_mut(&k))
            {
                of.push(r);
            }
        }
        for of in uses.values_mut() {
            of.sort_by_key(|r| (r.time, r.id));
        }
        for g in &self.unsure {
            let Some(at) = g.committed else { continue };
            // (its manifests aside: they are the commit's own)
            let mut data = (g.rs.iter())
                .filter(|r| {
                    r.key.as_deref().is_some_and(|k| {
                        may_be_data(k) || part_of(k).is_some_and(|p| p.is_content())
                    })
                })
                .peekable();
            let known = data.peek().is_some()
                && data.all(|r| {
                    let Some(of) = place(r).and_then(|k| uses.get(&k)) else {
                        return false;
                    };
                    let then = of.iter().skip_while(|u| (u.time, u.id) <= (r.time, r.id));
                    then.take_while(|u| u.method == "GET" || g.rs.iter().any(|w| w.id == u.id))
                        .any(|u| u.method == "GET" && u.time > at)
                });
            if known {
                g.say("loose.committed", at, out);
            }
        }
    }
}

impl Group<'_> {
    /// What its operation is said to be, now that it is known: `at` is when
    /// the commit came.
    fn say(&self, key: &'static str, at: DateTime<Utc>, out: &mut [Episode]) {
        let e = &mut out[self.at];
        let gap = (at - e.end).num_microseconds().unwrap_or(0).max(0) as f64 / 1000.0;
        let more = e.more();
        // (its own words stay when it says no more than files written)
        let Some(said) = more
            .title
            .first_mut()
            .filter(|t| t.key.starts_with("loose."))
        else {
            return;
        };
        let arg = |name: &str| said.args.get(name).map(|v| v.to_string());
        let (Some(n), Some(s), Some(size)) = (arg("n"), arg("s"), arg("size")) else {
            return;
        };
        let mut args = vec![("n", n), ("s", s), ("size", size)];
        if matches!(key, "loose.committed" | "loose.later") {
            args.push(("gap", sonde_fmt::duration(gap)));
        }
        *said = p(key, &args);
    }
}

/// Whether every file of `rs` was written again later, the same bytes (by
/// the store's ETag) in the same folder under another name.
fn written_again<'r, 'a: 'r>(rs: &[&Record], later: impl Iterator<Item = &'r &'a Record>) -> bool {
    let etag = |r: &Record| {
        (r.request_bytes.get().unwrap_or(0) > 0)
            .then(|| response_header(r, "etag").map(str::to_string))
            .flatten()
    };
    let later: Vec<(String, &str)> = later
        .filter(|r| is_write(r) && !r.is_error())
        .filter_map(|r| Some((etag(r)?, r.key.as_deref()?)))
        .collect();
    !later.is_empty()
        && rs.iter().all(|r| {
            let (Some(tag), Some(k)) = (etag(r), r.key.as_deref()) else {
                return false;
            };
            (later.iter()).any(|(t, l)| *t == tag && *l != k && parent(l) == parent(k))
        })
}

/// A format's requests with no commit point: each read of the table one
/// operation ([`Tables::reads_of`]), or files left uncommitted.
fn loose(f: Format, mut rs: Vec<&Record>, tables: &Tables) -> Vec<Episode> {
    let mut from = match rs.iter().any(|r| awaits(r, tables)) {
        true => Vec::new(),
        false => tables.reads_of(f, &rs),
    };
    // a last look at the log that reads nothing after it is no read
    if from
        .last()
        .is_some_and(|at| !rs[*at..].iter().any(|r| tables.reads_data(r)))
    {
        from.pop();
    }
    let mut out = Vec::new();
    for at in from.into_iter().rev() {
        out.push(loose_one(f, rs.split_off(at), tables));
    }
    if !rs.is_empty() {
        out.push(loose_one(f, rs, tables));
    }
    out
}

fn loose_one(f: Format, rs: Vec<&Record>, tables: &Tables) -> Episode {
    let (writes, bytes) = written(&rs, None);
    let awaited = rs.iter().any(|r| awaits(r, tables));
    if !writes.is_empty() && !awaited && rs.iter().all(|r| is_write(r)) {
        // what a format keeps beside its commits, and none names
        return build(
            Shape::Step,
            Some(f),
            vec![p(
                "loose.beside",
                &[
                    ("n", writes.len().to_string()),
                    ("s", plural(writes.len())),
                    ("size", human(bytes)),
                ],
            )],
            rs,
        );
    }
    if awaited {
        // (those a commit has to name: no marker beside them)
        let of: Vec<&Record> = (rs.iter().copied()).filter(|r| awaits(r, tables)).collect();
        let (writes, bytes) = written(&of, None);
        return build(
            Shape::Step,
            Some(f),
            vec![p(
                "loose.uncommitted",
                &[
                    ("n", writes.len().to_string()),
                    ("s", plural(writes.len())),
                    ("size", human(bytes)),
                ],
            )],
            rs,
        );
    }
    let misses = rs.iter().filter(|r| is_miss(r)).count();
    let n = rs.len();
    // what a commit leaves to clear away afterwards (Hudi's markers)
    if rs
        .iter()
        .all(|r| r.method == "DELETE" || r.kind == "DeleteObjects")
    {
        return build(
            Shape::Step,
            Some(f),
            vec![p(
                "loose.deletes",
                &[("n", n.to_string()), ("s", plural(n))],
            )],
            rs,
        );
    }
    let wal_probe: Vec<u64> = rs
        .iter()
        .filter(|r| is_miss(r))
        .filter_map(|r| match r.key.as_deref().and_then(part_of) {
            Some(Part::SlateWal(n)) => Some(n),
            _ => None,
        })
        .collect();
    let lists: Vec<&str> = rs
        .iter()
        .filter(|r| r.key.is_none())
        .filter_map(|r| listed_format(query(r, "prefix").unwrap_or("")).map(|(_, d)| d))
        .collect();
    // a Lance read: ranges of its data and index files, after the version was found
    let lance_reads: Vec<&&Record> = rs
        .iter()
        .filter(|r| r.method == "GET" && !r.is_error())
        .filter(|r| {
            matches!(
                r.key.as_deref().and_then(part_of),
                Some(Part::LanceData | Part::LanceIndex | Part::LanceDeletion | Part::LanceBlob)
            )
        })
        .collect();
    let title = if f == Format::Lance && !lance_reads.is_empty() {
        let mut files: Vec<&str> = lance_reads
            .iter()
            .filter_map(|r| r.key.as_deref())
            .collect();
        files.sort_unstable();
        files.dedup();
        let bytes: u64 = lance_reads
            .iter()
            .map(|r| r.response_bytes.get().unwrap_or(0))
            .sum();
        let version = rs
            .iter()
            .rev()
            .find_map(|r| match r.key.as_deref().and_then(part_of) {
                Some(Part::LanceManifest(v)) if r.method == "GET" && !r.is_error() => Some(v),
                _ => None,
            });
        let mut t = vec![match version {
            Some(v) => p("lance.read.v", &[("v", v.to_string())]),
            None => p("lance.read", &[]),
        }];
        t.push(p(
            "lance.ranges",
            &[
                ("n", lance_reads.len().to_string()),
                ("files", files.len().to_string()),
                ("s", plural(files.len())),
                ("size", human(bytes)),
            ],
        ));
        t
    } else if wal_probe.len() >= 3 {
        let lo = wal_probe.iter().min().unwrap();
        let hi = wal_probe.iter().max().unwrap();
        vec![p(
            "slate.walprobe",
            &[("lo", lo.to_string()), ("hi", hi.to_string())],
        )]
    } else if let Some(t) = tables.read_title(f, &rs) {
        t
    } else if let Some(r) = rs
        .iter()
        .rev()
        .find(|r| !r.is_error() && r.method == "GET" && r.key.is_some())
    {
        let what = match r.key.as_deref().and_then(part_of) {
            Some(Part::SlateManifest(m)) => p("read.manifest", &[("n", m.to_string())]),
            Some(Part::SlateCompactions(c)) => p("read.compactions", &[("n", c.to_string())]),
            Some(Part::IcebergMetadata(Some(v))) => p("read.metadata", &[("v", v.to_string())]),
            Some(Part::DeltaCommit(c)) => p("read.commit", &[("n", c.to_string())]),
            Some(Part::LanceManifest(v)) => p("lance.read.v", &[("v", v.to_string())]),
            _ => p(
                "read.file",
                &[(
                    "file",
                    file_name(r.key.as_deref().unwrap_or("")).to_string(),
                )],
            ),
        };
        if n > 1 {
            vec![what, p("read.count", &[("n", n.to_string())])]
        } else {
            vec![what]
        }
    } else if !lists.is_empty() && lists.len() == n {
        vec![p("loose.listed", &[("dir", lists[0].to_string())])]
    } else if misses == n {
        vec![p("loose.misses", &[("n", n.to_string()), ("s", plural(n))])]
    } else {
        vec![p("loose.reads", &[("n", n.to_string())])]
    };
    build(Shape::Step, Some(f), title, rs)
}

/// Who can make a finding's change ([`Observation::mend`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mend {
    /// `code`, `setting` or `library`.
    pub who: &'static str,
    /// Whose setting, or whose requests: `Hadoop s3a`, `Iceberg`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
}

/// Something worth knowing about a run.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    /// `warn` (likely a problem) or `info`.
    pub level: &'static str,
    pub text: String,
    /// The text as phrases, for saying it in other languages.
    pub phrases: Vec<Phrase>,
    /// The operations it is about (indexes, ascending), for showing them.
    #[serde(rename = "operations")]
    pub episodes: Vec<usize>,
    /// The requests it bears on: findings are ranked by it, warnings first.
    pub impact: usize,
    /// What acting on it would save, when that can be counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saving: Option<Phrase>,
    /// The saving in English.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saving_text: Option<String>,
    /// The saving, counted: requests acting on it would not send …
    #[serde(default, skip_serializing_if = "is_zero")]
    pub saves_requests: usize,
    /// … and time the program would not wait, in ms.
    #[serde(default, skip_serializing_if = "is_zero_ms")]
    pub saves_ms: f64,
    /// … and bytes it would not read out of the store.
    #[serde(default, skip_serializing_if = "is_zero_bytes")]
    pub saves_bytes: u64,
    /// The requests acting on it would not send, by id: what "acting on N
    /// findings" takes away (their own waiting, their own price).
    #[serde(skip)]
    pub saved_ids: Vec<u64>,
    /// The requests acting on it keeps in place of those it saves (a cache's
    /// first read of each stretch): another finding's saving does not take
    /// them away too ([`crate::fixes::what_if`]).
    #[serde(skip)]
    pub kept_ids: Vec<u64>,
    /// The requests it saves move their bytes still, in fewer and larger
    /// ones (small objects read from shards): acting on it saves their
    /// price as requests, not their bytes out nor its egress.
    #[serde(skip)]
    pub keeps_bytes: bool,
    /// The requests a saving of time alone is about (those sent one after
    /// another), by id.
    #[serde(skip)]
    pub timed_ids: Vec<u64>,
    /// What to change in the program, by SDK.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<crate::fixes::Fix>,
    /// Who can make its change: `code` (the program's own), `setting` (of
    /// the table, the engine or the bucket), or `library`: the requests are an
    /// engine's or a table format's own, and no change to the code or a setting is
    /// known to leave them out (54.0). None where the change is not told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mend: Option<Mend>,
    /// Where in the program its requests were sent from, most first, when
    /// the program says (`x-sonde-caller`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callers: Vec<sonde_proxy::callers::Caller>,
    /// The SDK that sent them, from their user agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<String>,
    /// The same finding across runs (`sonde.toml`'s `[check.findings]` names it so).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identity: String,
    /// What kind of finding it is, as its identity begins (`obs.headget`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Of a fault: `happened` in this run, or `could` once `needs` does
    /// ([`crate::program::seen_of`], 50.0). None of what costs time or money.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Phrase>,
    /// Such a fault as a picture: its objects, and what was done to them.
    #[serde(default, rename = "picture", skip_serializing_if = "Option::is_none")]
    pub evidence: Option<crate::evidence::Evidence>,
    /// What the requests it would save cost, in the run's currency.
    #[serde(default, skip_serializing_if = "is_zero_ms")]
    pub saves_cost: f64,
    /// Why the project keeps it on purpose (`sonde.toml`'s `[check]
    /// expect`): leave it ([`crate::program::mark_expected`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    /// The time the run replayed without its requests is shorter by, the
    /// least and the most, its chains of requests timed again: modelled
    /// ([`crate::depth::Chains`]). None when it saves no time, or the
    /// chains cannot be told (`saves_ms`, attributed, stands alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulated: Option<crate::depth::Range>,
    /// Its share of what its diagnosis saves, as the plan says it (the
    /// time attributed and the replayed range): the diagnoses' savings
    /// shared out among their findings by what each saves on its own, so
    /// two findings never claim one request's time
    /// ([`crate::fixes::share_out`]). What a fix is predicted to save.
    #[serde(skip)]
    pub planned: Option<(f64, Option<crate::depth::Range>)>,
    /// Made of the run's timing, and near the threshold it is found at:
    /// saves under twice it, or under it and found because the program's
    /// run before had it ([`crate::run::RunHeader::held_findings`]). Such
    /// a finding comes and goes between runs of the same code: `check`
    /// fails no run for it (38.0).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub near_threshold: bool,
    /// Under its threshold, past half of it: a finding only when the
    /// program's run before had it (hysteresis), else none.
    #[serde(skip)]
    pub hold_only: bool,
}

/// `n` of `total` as a whole percent, rounded: one rule for every share a
/// finding says (29 of 1,500 is 2%, as the 30 reads they are of). Never 0%
/// for some, nor 100% for less than all.
pub(crate) fn share_pct(n: usize, total: usize) -> usize {
    let total = total.max(1);
    let pct = (n * 100 + total / 2) / total;
    match n {
        0 => 0,
        _ if n < total => pct.clamp(1, 99),
        _ => pct,
    }
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_zero_bytes(n: &u64) -> bool {
    *n == 0
}

fn is_zero_ms(n: &f64) -> bool {
    *n == 0.0
}

impl Observation {
    /// Names the requests acting on it would not send.
    pub(crate) fn saving_of(mut self, ids: Vec<u64>) -> Self {
        self.saved_ids = ids;
        self
    }

    /// Names the requests acting on it keeps in their place.
    pub(crate) fn keeping(mut self, ids: Vec<u64>) -> Self {
        self.kept_ids = ids;
        self
    }

    /// Says the requests it saves move their bytes still, in fewer ones.
    pub(crate) fn keeping_bytes(mut self) -> Self {
        self.keeps_bytes = true;
        self
    }

    /// Names the buckets its objects are in, when they are in several
    /// (`buckets`, sorted, beside what its words say): what a finding about
    /// its bucket is about then ([`crate::profile::finding_identity`]), the
    /// folder they share being none (`/`).
    pub(crate) fn across<'b>(mut self, buckets: impl IntoIterator<Item = &'b str>) -> Self {
        let all: std::collections::BTreeSet<&str> =
            buckets.into_iter().filter(|b| !b.is_empty()).collect();
        if all.len() > 1
            && let Some(said) = self.phrases.first_mut()
        {
            let names = all.into_iter().collect::<Vec<_>>().join(",");
            *said = said.clone().with(crate::profile::BUCKETS, names);
        }
        self
    }

    /// Weighs a finding: the requests it bears on and those acting on it would
    /// save (out of `total`).
    pub(crate) fn weigh(mut self, impact: usize, saves: usize, total: usize) -> Self {
        self.impact = impact;
        self.saves_requests = saves;
        if saves > 0 {
            let saving = p(
                "obs.saves",
                &[
                    ("n", saves.to_string()),
                    ("s", plural(saves)),
                    ("pct", share_pct(saves, total).to_string()),
                ],
            );
            self.saving_text = Some(saving.en());
            self.saving = Some(saving);
        }
        self
    }
}

/// Notes that hold for (nearly) every step of a format: said once for the
/// run rather than on each line. Returns (format, note, steps with it,
/// steps of the format).
pub fn shared_notes(episodes: &[Episode]) -> Vec<(Format, String, usize, usize)> {
    let mut out = Vec::new();
    for f in [
        Format::SlateDB,
        Format::Iceberg,
        Format::Delta,
        Format::Lance,
        Format::Hudi,
        Format::Paimon,
        Format::Icechunk,
        Format::DuckLake,
    ] {
        let of_f: Vec<&Episode> = episodes.iter().filter(|e| e.format == Some(f)).collect();
        let each: Vec<Vec<String>> = of_f.iter().map(|e| e.notes()).collect();
        let mut notes: Vec<&String> = each.iter().flatten().collect();
        notes.sort();
        notes.dedup();
        // writes only: reads never carry a write's note
        let writes = each.iter().filter(|n| !n.is_empty()).count();
        for n in notes {
            let with = each.iter().filter(|e| e.contains(n)).count();
            if with >= 3 && with * 10 >= writes * 8 && !n.starts_with("after ") {
                out.push((f, n.clone(), with, of_f.len()));
            }
        }
    }
    out
}

/// Something for each request, by its id. A run's ids are 1 to n (or
/// near it): a table by id then, with no hashing; a map when they are not.
pub(crate) enum ById<V> {
    Table(u64, Vec<Option<V>>),
    Map(std::collections::HashMap<u64, V>),
}

/// Which operation each request belongs to, by its id (a request two
/// operations claim is the later's): a table when the ids are about 1 to n
/// (a recording's), sorted pairs when not (a map's buckets would cost twice
/// as much a request).
pub(crate) enum Owners {
    Table { first: u64, of: Vec<u32> },
    Pairs(Vec<(u64, u32)>),
}

impl Owners {
    pub(crate) fn of(episodes: &[Episode]) -> Owners {
        let ids = || {
            episodes
                .iter()
                .enumerate()
                .flat_map(|(i, e)| e.records.iter().map(move |id| (*id, i as u32)))
        };
        let (n, first, last) = ids().fold((0u64, u64::MAX, 0), |(n, lo, hi), (id, _)| {
            (n + 1, lo.min(id), hi.max(id))
        });
        if n > 0 && last - first <= 2 * n {
            let mut of = vec![u32::MAX; (last - first + 1) as usize];
            for (id, i) in ids() {
                of[(id - first) as usize] = i;
            }
            return Owners::Table { first, of };
        }
        let mut pairs: Vec<(u64, u32)> = ids().collect();
        pairs.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        pairs.dedup_by_key(|(id, _)| *id);
        Owners::Pairs(pairs)
    }

    pub(crate) fn get(&self, id: u64) -> Option<u32> {
        match self {
            Owners::Table { first, of } => of
                .get(id.checked_sub(*first)? as usize)
                .copied()
                .filter(|i| *i != u32::MAX),
            Owners::Pairs(pairs) => {
                let at = pairs.binary_search_by_key(&id, |(id, _)| *id).ok()?;
                Some(pairs[at].1)
            }
        }
    }
}

/// Each record by its id: looked up in place when the records are in the
/// order of their ids (a recording's are), else through a [`ById`] of places.
pub(crate) enum RecordsById<'a> {
    InOrder(&'a [Record]),
    Table(&'a [Record], ById<u32>),
}

impl<'a> RecordsById<'a> {
    pub(crate) fn of(records: &'a [Record]) -> RecordsById<'a> {
        if records.is_sorted_by(|a, b| a.id < b.id) {
            return RecordsById::InOrder(records);
        }
        RecordsById::Table(
            records,
            ById::of(records.len(), || {
                records.iter().enumerate().map(|(i, r)| (r.id, i as u32))
            }),
        )
    }

    /// Its place in the records.
    pub(crate) fn place(&self, id: &u64) -> Option<usize> {
        match self {
            RecordsById::InOrder(records) => records.binary_search_by_key(id, |r| r.id).ok(),
            RecordsById::Table(_, t) => t.get(id).map(|&i| i as usize),
        }
    }

    pub(crate) fn get(&self, id: &u64) -> Option<&'a Record> {
        let records = match self {
            RecordsById::InOrder(r) | RecordsById::Table(r, _) => *r,
        };
        self.place(id).map(|i| &records[i])
    }
}

impl<V> ById<V> {
    /// Of `n` ids or so, given twice over (once to see how they lie).
    fn of<I: Iterator<Item = (u64, V)>>(n: usize, pairs: impl Fn() -> I) -> ById<V> {
        let (mut low, mut high) = (u64::MAX, 0);
        for (id, _) in pairs() {
            (low, high) = (low.min(id), high.max(id));
        }
        if low > high {
            return ById::Table(0, Vec::new());
        }
        let span = high - low;
        if span > 4 * n as u64 + 1024 {
            return ById::Map(pairs().collect());
        }
        let mut table: Vec<Option<V>> = Vec::new();
        table.resize_with(span as usize + 1, || None);
        for (id, v) in pairs() {
            table[(id - low) as usize] = Some(v);
        }
        ById::Table(low, table)
    }

    fn get(&self, id: &u64) -> Option<&V> {
        match self {
            ById::Table(low, table) => table.get(id.checked_sub(*low)? as usize)?.as_ref(),
            ById::Map(map) => map.get(id),
        }
    }
}

/// What stands out across a run's requests and episodes.
/// The share of a run's requests throttled from which throttling is a
/// warning even when every throttled request was retried and got through:
/// the retries alone then add as many requests as `sonde check` lets a run
/// grow past its baseline by default ([`crate::program::DEFAULT_TOLERANCE`]).
pub const THROTTLED_SHARE: f64 = crate::program::DEFAULT_TOLERANCE;

/// The size under which an object written alone is a small file: written
/// together, 64 KiB or more is what one PUT's price is worth.
pub const SMALL: u64 = 64 * 1024;

/// The size under which an object read whole is a small read: an image, a
/// sample, a record (`obs.smallreads`).
pub const SMALL_READ: u64 = 1024 * 1024;

/// The size small objects are sharded into (a tar, a WebDataset shard):
/// what reading them takes, one read a shard.
pub const SHARD: u64 = 64 * 1024 * 1024;

/// The size from which an object read whole that is also read by range
/// is a whole read (`obs.wholeread`); 16 of it saved is a finding.
pub const WHOLE_READ: u64 = 1024 * 1024;

/// The prefixes listed one by one that are a crawl (`obs.crawl`).
pub const CRAWL: usize = 20;

/// Ranges of one object nearer than this to the next, each smaller than
/// it, are read in one request by a reader that coalesces them
/// (`obs.nearranges`): object_store's `get_ranges` merges ranges less than
/// 1 MiB apart (`OBJECT_STORE_COALESCE_DEFAULT`).
pub const NEAR: u64 = 1024 * 1024;

/// The most one request of ranges read together spans (`obs.nearranges`):
/// a group of near ranges ends there, as a reader that coalesces caps it.
pub const COALESCED: u64 = 8 * 1024 * 1024;

/// The fewest requests of near ranges a finding is about, and of one
/// group of them (`obs.nearranges`).
pub const NEAR_READS: usize = 10;
pub const NEAR_GROUP: usize = 3;

/// A key's folder: all of it to its last `/` (`""` at the top).
pub(crate) fn folder_of(key: &str) -> &str {
    &key[..key.rfind('/').map_or(0, |i| i + 1)]
}

/// The folder `place` and every place before it (`under`) are in: what a
/// finding about many objects is about.
pub(crate) fn common_folder(under: Option<String>, place: &str) -> String {
    match under {
        None => folder_of(place).to_string(),
        Some(u) => {
            let same = u
                .char_indices()
                .zip(place.chars())
                .take_while(|((_, x), y)| x == y)
                .last()
                .map_or(0, |((i, x), _)| i + x.len_utf8());
            folder_of(&u[..same]).to_string()
        }
    }
}

/// How many of `n` tries for a key that is not there a program backing off
/// (a second, doubling to a minute) makes over `span_s` seconds.
pub(crate) fn backoff_tries(span_s: f64, n: usize) -> usize {
    let (mut t, mut wait, mut tries) = (0.0, 1.0, 1);
    while tries < n && t + wait <= span_s {
        t += wait;
        tries += 1;
        wait = (wait * 2.0f64).min(60.0);
    }
    tries.min(n)
}

/// The fewest requests a run has for its connections to be a finding
/// (`obs.connections`): four in five of them each the first its connection
/// carried.
pub const MANY_CONNECTIONS: usize = 20;

/// A pause after which a connection may have been closed idle (sonde's own
/// with `--allow-remote`, after 30 s; an SDK's pool, a load balancer's):
/// the program had to open another, whatever its client.
const IDLE_CLOSE_US: i64 = 30_000_000;

/// The requests, by id, that opened a connection ([`Record::opened_connection`])
/// not after a pause of [`IDLE_CLOSE_US`] with none in flight: those the
/// program opened for want of one kept open. None for a run recorded before
/// 34.6.0.
pub(crate) fn opened_alone(records: &[Record]) -> Vec<u64> {
    if !records.iter().any(Record::opened_connection) {
        return Vec::new();
    }
    let mut in_time: Vec<&Record> = records.iter().collect();
    in_time.sort_by_key(|r| (r.time, r.id));
    let mut out = Vec::new();
    let mut last_end: Option<i64> = None;
    // the requests in flight (their ends), the most seen at once, and the
    // connections opened while others were in flight taken as a pool's
    let mut flying: std::collections::BinaryHeap<std::cmp::Reverse<i64>> = Default::default();
    let (mut most, mut grown) = (0usize, 0usize);
    for r in in_time {
        let start = r.time.timestamp_micros();
        while flying.peek().is_some_and(|e| e.0 <= start) {
            flying.pop();
        }
        let busy = !flying.is_empty();
        most = most.max(flying.len() + 1);
        let idle = last_end.is_some_and(|e| start - e >= IDLE_CLOSE_US);
        // one opened while another request was in flight is a pool growing,
        // to as many as ever ran at once; past that a client made again (a
        // thread pool that makes a client for each request)
        let growing = busy && grown + 1 < most;
        if r.opened_connection() && !idle {
            if growing {
                grown += 1;
            } else {
                out.push(r.id);
            }
        }
        let end = start + r.latency_us();
        flying.push(std::cmp::Reverse(end));
        last_end = Some(last_end.map_or(end, |e| e.max(end)));
    }
    out
}

/// Whether most of `records` that name their client were sent by an SDK
/// (or a library on one), not by a command such as curl or the AWS CLI.
pub(crate) fn sent_by_sdk(records: &[Record]) -> bool {
    const SDKS: &[&str] = &[
        "boto3",
        "object_store",
        "minio-go",
        "minio",
        "s3fs",
        "hadoop-aws",
        "Lance",
        "Iceberg (pyiceberg)",
        "Spark",
        "DuckDB",
        "Polars",
    ];
    let mut sdk = 0usize;
    let mut other = 0usize;
    for r in records.iter().step_by((records.len() / 4096).max(1)) {
        let Some(ua) = r
            .request_headers()
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("user-agent"))
            .map(|h| h.value.as_str())
        else {
            continue;
        };
        match sonde_proxy::callers::client(ua) {
            Some(c) if SDKS.contains(&c.as_str()) || c.starts_with("aws-sdk-") => sdk += 1,
            _ => other += 1,
        }
    }
    sdk > other
}

pub fn observations(records: &[Record], episodes: &[Episode]) -> Vec<Observation> {
    held_observations(records, episodes, &[])
}

/// [`observations`], those under their threshold and past half of it
/// ([`Observation::hold_only`]) kept when `held` names them: what the
/// program's run before found of the run's timing is found again down to
/// half its threshold, so a finding near it does not come and go between
/// runs of the same code (38.0).
pub fn held_observations(
    records: &[Record],
    episodes: &[Episode],
    held: &[String],
) -> Vec<Observation> {
    let mut out = crate::detect::observations_at(records, episodes, false);
    out.retain(|o| !o.hold_only || held.contains(&o.identity));
    // two that read the same once what changes between runs is taken out,
    // one a finding and the other any object of the run (`t/01/` read under
    // a threshold): told apart, as two findings are
    let alike = crate::profile::alike(&out, records);
    if !alike.is_empty() {
        crate::profile::name_findings(&mut out, &alike);
    }
    out
}

/// The findings at any threshold: each pattern however little of it there
/// is (a key read twice, one HEAD before a GET, requests one after another
/// that would save a millisecond). What tells a finding fixed (gone) from
/// one only under its threshold (less).
pub fn traces(records: &[Record], episodes: &[Episode]) -> Vec<Observation> {
    crate::detect::observations_at(records, episodes, true)
}

/// [`observations`] of a run, read with its header: a run whose
/// times are to the second (an imported log's:
/// [`crate::run::RunHeader::whole_seconds`]) says nothing that
/// depends on where in its second a request began. Requests "one after
/// another" are not found in it (spread over their second they all look
/// so), and a throttling is said without how many were in flight.
pub fn observations_of(
    header: &crate::run::RunHeader,
    records: &[Record],
    episodes: &[Episode],
) -> Vec<Observation> {
    of_header(
        header,
        held_observations(records, episodes, &header.held_findings),
    )
}

/// [`traces`] of a run, as [`observations_of`] says its findings.
pub fn traces_of(
    header: &crate::run::RunHeader,
    records: &[Record],
    episodes: &[Episode],
) -> Vec<Observation> {
    of_header(header, traces(records, episodes))
}

/// Whether a finding is of requests that failed for good (`obs.failed`).
fn is_failed(o: &Observation) -> bool {
    (o.phrases.first()).is_some_and(|p| crate::profile::kind_of_phrase(p.key) == "obs.failed")
}

fn of_header(header: &crate::run::RunHeader, mut out: Vec<Observation>) -> Vec<Observation> {
    // a checksum AWS refused is no checksum it does not take (a lean
    // record keeps no URL: the run's store says it)
    if crate::profile::is_aws(&header.url) {
        out.retain(|o| o.phrases.first().is_none_or(|p| p.key != "obs.checksum"));
    }
    // a program that ended with an error said itself that it failed (56.0)
    match header.program_exit {
        Some(0) => {
            for o in out.iter_mut().filter(|o| is_failed(o)) {
                o.phrases.push(p("obs.failed.went", &[]));
                o.text = crate::phrase::en(&o.phrases);
            }
        }
        Some(_) => out.retain(|o| !is_failed(o)),
        None => {}
    }
    // where the program's folder sets each engine setting now
    crate::engines::locate_all(&mut out, header.cwd.as_deref());
    // times that say little (the demo store's): a finding of them alone is
    // no warning (a slower runner would find more of it)
    if crate::summary::indicative(header) {
        for o in out.iter_mut().filter(|o| crate::program::by_time_alone(o)) {
            o.level = "info";
        }
    }
    if !header.whole_seconds {
        return out;
    }
    let key = |o: &Observation| o.phrases.first().map_or("", |p| p.key);
    out.retain(|o| key(o) != "obs.serial");
    for o in &mut out {
        if key(o) == "obs.throttled" {
            let said = &o.phrases[0];
            let phrase = p(
                "obs.throttled.rate",
                &[
                    (
                        "n",
                        said.args
                            .get("n")
                            .map(|v| v.to_string())
                            .unwrap_or_default(),
                    ),
                    (
                        "s",
                        said.args
                            .get("s")
                            .map(|v| v.to_string())
                            .unwrap_or_default(),
                    ),
                ],
            );
            o.phrases[0] = phrase;
            o.text = crate::phrase::en(&o.phrases);
            o.fixes = crate::fixes::rekeyed(std::mem::take(&mut o.fixes), "obs.throttled.rate");
            o.identity = crate::profile::finding_identity(o);
            o.kind = crate::profile::kind_of(&o.identity).to_string();
        }
        // a log says no request's headers: whether a write was conditional
        // is not known
        if crate::profile::kind_of_phrase(key(o)) == "obs.rmw" {
            let said = &o.phrases[0];
            let arg = |n: &str| said.args.get(n).map(|v| v.to_string()).unwrap_or_default();
            let mut phrase = p(
                "obs.rmw.log",
                &[("key", arg("key")), ("n", arg("n")), ("s", arg("s"))],
            );
            if let Some(buckets) = said.args.get(crate::profile::BUCKETS) {
                phrase = phrase.with(crate::profile::BUCKETS, buckets.clone());
            }
            o.text = phrase.en();
            o.phrases = vec![phrase];
            o.fixes = crate::fixes::rekeyed(std::mem::take(&mut o.fixes), "obs.rmw.log");
            // (whether it is lost the log does not say: a note)
            o.level = "info";
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 39.0: every AWS SDK but Kotlin's refreshes credentials on
    /// `ExpiredToken` and sends the request again, from December 2026's
    /// versions; an older one that gave up is told the version, a newer one
    /// is a note on where the credentials came from. Of an import only: a
    /// recorded run is signed by sonde.
    #[test]
    fn an_expired_token_given_up_says_the_version_that_refreshes_it() {
        let expired = |ua: &str| {
            let mut r = Record {
                id: 1,
                time: DateTime::from_timestamp_millis(1_700_000_000_000).unwrap(),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("b".into()),
                key: Some("k".into()),
                status: Some(400),
                latency_ms: 5.0,
                ..Default::default()
            };
            r.lists_mut().request_headers = vec![reqlog::Header::new("user-agent", ua)];
            reqlog::Answered {
                error: Some((
                    "ExpiredToken".into(),
                    "<Error><Code>ExpiredToken</Code></Error>".into(),
                )),
                not_deleted: None,
            }
            .mark(&mut r);
            vec![r]
        };
        let import = crate::run::RunHeader::new("aws", "", "", None);
        let said =
            |ua: &str| expired_note(&expired(ua), &import).map(|p| (p.key.to_string(), p.en()));
        let old = "Boto3/1.44.2 md/Botocore#1.44.2 ua/2.1 cfg/retry-mode#standard Botocore/1.44.2";
        assert_eq!(
            said(old),
            Some((
                "limit.expired.upgrade".into(),
                " · 1 request given up on ExpiredToken: upgrade boto3 1.44 to 1.45.0 or later, which fetches new credentials and sends the request again itself".into()
            ))
        );
        assert_eq!(
            said("aws-sdk-go-v2/1.49.2 ua/2.1").map(|s| s.1),
            Some(" · 1 request given up on ExpiredToken: upgrade aws-sdk-go-v2 1.49 to 1.50.0 or later, which fetches new credentials and sends the request again itself".into())
        );
        for new in [
            "Boto3/1.45.1 md/Botocore#1.45.1 ua/2.1 Botocore/1.45.1",
            "aws-sdk-java/2.61.0 ua/2.1",
            "aws-sdk-kotlin/1.5.0 ua/2.1",
        ] {
            assert_eq!(
                said(new).map(|s| s.0),
                Some("limit.expired.source".into()),
                "{new}"
            );
        }
        // a recorded run: sonde signed it, its keys were refused
        let recorded =
            crate::run::RunHeader::new("s3", "http://s3", "", Some("python3 a.py".into()));
        assert_eq!(expired_note(&expired(old), &recorded), None);
    }
    use reqlog::Header;

    #[test]
    fn a_program_that_opens_a_connection_for_each_request_is_told_to_keep_one_client() {
        // `n` reads 100 ms apart, each `new` one the first of its connection
        let run = |n: u64, new: &dyn Fn(u64) -> bool, gap_ms: i64| -> Vec<Record> {
            (1..=n)
                .map(|id| {
                    let mut r = Record {
                        id,
                        time: DateTime::from_timestamp_millis(
                            1_700_000_000_000 + id as i64 * gap_ms,
                        )
                        .unwrap(),
                        method: "GET".into(),
                        kind: "GetObject".into(),
                        bucket: Some("b".into()),
                        key: Some(format!("k/{id}").into()),
                        status: Some(200),
                        latency_ms: 5.0,
                        ..Default::default()
                    };
                    if new(id) {
                        r.lists_mut()
                            .response_headers
                            .push(Header::new(reqlog::CONN_HEADER, reqlog::CONN_NEW));
                    }
                    r
                })
                .collect()
        };
        let found = |rs: &[Record]| {
            observations(rs, &episodes(rs))
                .into_iter()
                .find(|o| o.phrases[0].key.starts_with("obs.connections"))
        };
        let every = run(30, &|_| true, 100);
        let o = found(&every).expect("a finding");
        assert!(o.text.starts_with("30 of 30 requests"), "{}", o.text);
        // one client, its pool of four: none
        assert!(found(&run(30, &|id| id <= 4, 100)).is_none());
        // too few to say
        assert!(found(&run(10, &|_| true, 100)).is_none());
        // a run recorded before 34.6.0 marks none: none, and no figure
        assert!(found(&run(30, &|_| false, 100)).is_none());
        // a minute between requests: an idle connection may have been closed
        assert!(found(&run(30, &|_| true, 60_000)).is_none());
        // four in five exactly is not past it: none
        assert!(found(&run(30, &|id| id % 5 != 0, 100)).is_none());
        // a pool growing to the five in flight at once, then reused: none
        let slow = |mut rs: Vec<Record>| {
            for r in &mut rs {
                r.latency_ms = 500.0;
            }
            rs
        };
        assert!(found(&slow(run(30, &|id| id <= 5, 100))).is_none());
        // and a pool of 16 warming up over 20 requests (D-446): none
        let warm: Vec<Record> = slow(run(20, &|id| id <= 16, 10));
        assert!(found(&warm).is_none());
        // a client made for each request while others are in flight (a
        // thread pool, each thread its own client): past the pool's size,
        // each is one made again (the 34.7.0 review: none was found)
        assert!(found(&slow(run(30, &|_| true, 100))).is_some());
        // held as there or not: its count is no workload's (D-446)
        assert_eq!(crate::fixloop::count_of(&o), 1);
        assert_eq!(
            crate::fixloop::count_of(&found(&run(90, &|_| true, 100)).unwrap()),
            1
        );
        // an SDK's client is named; a command started for each request is
        // told to run one process
        assert_eq!(o.phrases[0].key, "obs.connections.cli");
        let agent = |rs: Vec<Record>, ua: &str| -> Vec<Record> {
            rs.into_iter()
                .map(|mut r| {
                    r.lists_mut()
                        .request_headers
                        .push(Header::new("user-agent", ua));
                    r
                })
                .collect()
        };
        let sdk = found(&agent(every.clone(), "Boto3/1.34.0 md/Botocore#1.34.0")).unwrap();
        assert_eq!(sdk.phrases[0].key, "obs.connections");
        let curl = found(&agent(every, "curl/8.5.0")).unwrap();
        assert_eq!(curl.phrases[0].key, "obs.connections.cli");
        assert!(curl.text.contains("one process"), "{}", curl.text);
        assert!(!curl.text.contains("boto3"), "{}", curl.text);
    }

    #[test]
    fn an_operation_of_one_request_is_small_and_titled_as_ever() {
        assert_eq!(std::mem::size_of::<Episode>(), 88);
        let r = Record {
            id: 4,
            kind: "PutObject".into(),
            method: "PUT".into(),
            bucket: Some("b".into()),
            key: Some("k".into()),
            request_bytes: Some(2048).into(),
            ..Default::default()
        };
        let e = single(&r);
        assert_eq!(
            (e.records.clone(), e.title()),
            (Ids::One(4), "PutObject b/k · 2.0 KiB".into())
        );
        let w = serde_json::to_value(&e).unwrap();
        assert_eq!(w["records"], serde_json::json!([4]));
        assert_eq!(w["titleText"][0]["args"]["target"], "b/k");
    }

    #[test]
    fn a_failures_retry_is_the_next_request_of_its_own_name_within_a_minute() {
        let at = |id: u64, ms: i64, key: &str, status: u16| Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + ms).unwrap(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(status),
            latency_ms: 5.0,
            ..Default::default()
        };
        // an outage's worth of other keys between a failure and its retry
        let mut rs = vec![at(1, 0, "a", 503)];
        rs.extend((0..200).map(|i| at(10 + i, 10 + i as i64, &format!("other/{i}"), 503)));
        rs.push(at(2, 500, "a", 503));
        rs.push(at(3, 900, "a", 200));
        // the same key again much later is another request, not a retry
        rs.push(at(4, 900 + 61_000, "a", 503));
        rs.push(at(5, 900 + 200_000, "a", 200));
        let eps = episodes(&rs);
        let retried: Vec<&Episode> = eps.iter().filter(|e| e.shape == Shape::Retry).collect();
        assert_eq!(retried.len(), 1, "{eps:#?}");
        assert_eq!(retried[0].records, [1, 2, 3]);
        assert_eq!(retried[0].title(), "GetObject a retried 2× after 503");
        // every other failure stands alone: 200 keys, and the late one
        assert_eq!(eps.len(), 1 + 200 + 2);
    }

    #[test]
    fn creates_go_to_their_uploads_in_order_whatever_else_shares_the_key() {
        let at = |id: u64, ms: i64, op: &str, q: &[(&str, &str)], status: u16| Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + ms).unwrap(),
            method: if op == "UploadPart" { "PUT" } else { "POST" }.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: Some("big".into()),
            status: Some(status),
            request_bytes: Some(if op == "UploadPart" { 8 << 20 } else { 0 }).into(),
            latency_ms: 5.0,
            lists: reqlog::Lists {
                query: q.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let rs = vec![
            // a create that failed and was tried again, then its upload
            at(1, 0, "CreateMultipartUpload", &[("uploads", "")], 500),
            at(2, 10, "CreateMultipartUpload", &[("uploads", "")], 200),
            // a second upload of the same key begun before the first's parts
            at(3, 20, "CreateMultipartUpload", &[("uploads", "")], 200),
            at(
                4,
                30,
                "UploadPart",
                &[("partNumber", "1"), ("uploadId", "A")],
                200,
            ),
            at(
                5,
                40,
                "UploadPart",
                &[("partNumber", "1"), ("uploadId", "B")],
                200,
            ),
            at(6, 50, "CompleteMultipartUpload", &[("uploadId", "A")], 200),
            at(7, 60, "CompleteMultipartUpload", &[("uploadId", "B")], 200),
            // a create that failed and was never tried again began nothing
            at(8, 70, "CreateMultipartUpload", &[("uploads", "")], 500),
        ];
        let eps = episodes(&rs);
        let uploads: Vec<&Episode> = eps.iter().filter(|e| e.shape == Shape::Multipart).collect();
        assert_eq!(uploads.len(), 2, "{eps:#?}");
        assert_eq!(uploads[0].records, [1, 2, 4, 6]);
        assert_eq!(uploads[1].records, [3, 5, 7]);
        assert!(
            eps.iter()
                .any(|e| e.shape == Shape::Request && e.records == [8])
        );
    }

    fn rec(id: u64, at_ms: i64, method: &str, op: &str, key: Option<&str>, status: u16) -> Record {
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at_ms).unwrap(),
            method: method.into(),
            kind: op.into(),
            bucket: Some("b".into()),
            key: key.map(Into::into),
            status: Some(status),
            latency_ms: 5.0,
            request_bytes: Some(if method == "PUT" { 100 } else { 0 }).into(),
            response_bytes: Some(10).into(),
            ..Default::default()
        }
    }

    fn with_query(mut r: Record, q: &[(&str, &str)]) -> Record {
        r.lists_mut().query = q.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
        r
    }

    #[test]
    fn retries_chain_until_success() {
        let mut slow = rec(1, 0, "GET", "GetObject", Some("k"), 503);
        slow.rare_mut().error_body = Some("<Error><Code>SlowDown</Code></Error>".into());
        let mut slow2 = slow.clone();
        slow2.id = 2;
        slow2.time += Duration::milliseconds(200);
        let ok = rec(3, 700, "GET", "GetObject", Some("k"), 200);
        let other = rec(4, 100, "GET", "GetObject", Some("other"), 200);
        let eps = episodes(&[slow, slow2, ok, other]);
        assert_eq!(eps.len(), 2);
        let retry = eps.iter().find(|e| e.shape == Shape::Retry).unwrap();
        assert_eq!(retry.records, vec![1, 2, 3]);
        assert_eq!(retry.title(), "GetObject k retried 2× after 503 SlowDown");
        assert_eq!(*retry.outcome(), Outcome::Ok);
        // retrying is right: no finding of its own (18.0)
        assert!(observations(&[], &eps).is_empty());
    }

    /// Throttling is a warning when a request gave up after its retries, or
    /// when throttles reach a tenth of the requests; one 503 retried away
    /// is a note (real S3 throttles now and then).
    #[test]
    fn throttling_retried_away_is_a_note_and_one_given_up_on_a_warning() {
        let level = |rs: &[Record]| {
            observations(rs, &episodes(rs))
                .into_iter()
                .find(|o| o.phrases[0].key.starts_with("obs.throttled"))
                .map(|o| o.level)
        };
        let mut rs: Vec<Record> = (0..30u64)
            .map(|i| {
                rec(
                    i,
                    i as i64 * 100,
                    "GET",
                    "GetObject",
                    Some(&format!("k{i}")),
                    200,
                )
            })
            .collect();
        let mut retried = rs.clone();
        retried.push(rec(40, 5000, "GET", "GetObject", Some("z"), 503));
        retried.push(rec(41, 5100, "GET", "GetObject", Some("z"), 200));
        assert_eq!(level(&retried), Some("info"));
        // the same 503, never sent again: the program lost a request
        let mut lost = rs.clone();
        lost.push(rec(40, 5000, "GET", "GetObject", Some("z"), 503));
        assert_eq!(level(&lost), Some("warn"));
        // a tenth of the requests throttled, each retried: a warning
        for i in 0..4u64 {
            let key = format!("t{i}");
            rs.push(rec(
                50 + 2 * i,
                6000 + i as i64 * 300,
                "GET",
                "GetObject",
                Some(&key),
                503,
            ));
            rs.push(rec(
                51 + 2 * i,
                6100 + i as i64 * 300,
                "GET",
                "GetObject",
                Some(&key),
                200,
            ));
        }
        assert!(4.0 >= THROTTLED_SHARE * rs.len() as f64);
        assert_eq!(level(&rs), Some("warn"));
    }

    #[test]
    fn a_trials_503s_are_not_the_stores() {
        let fault = |mut r: Record| {
            r.rare_mut().injected = Some("slowdown".into());
            r.lists_mut()
                .response_headers
                .push(Header::new("x-sonde-fault", "slowdown"));
            r
        };
        let mut rs = Vec::new();
        for i in 0..6u64 {
            let key = format!("k{i}");
            let at = i as i64 * 300;
            rs.push(fault(rec(
                i * 2 + 1,
                at,
                "PUT",
                "PutObject",
                Some(&key),
                503,
            )));
            rs.push(rec(
                i * 2 + 2,
                at + 110,
                "PUT",
                "PutObject",
                Some(&key),
                200,
            ));
        }
        let obs = observations(&rs, &episodes(&rs));
        let keys: Vec<&str> = obs.iter().map(|o| o.phrases[0].key).collect();
        assert!(
            !keys.iter().any(|k| k.starts_with("obs.throttled")),
            "the store asked for nothing: {keys:?}"
        );
        // a 503 of the store's own, in the same run, is still the store's
        let mut own = rec(90, 5000, "GET", "GetObject", Some("z"), 503);
        own.rare_mut().error_body = Some("<Error><Code>SlowDown</Code></Error>".into());
        rs.push(own);
        rs.push(rec(91, 5200, "GET", "GetObject", Some("z"), 200));
        let obs = observations(&rs, &episodes(&rs));
        let throttled = obs
            .iter()
            .find(|o| o.phrases[0].key.starts_with("obs.throttled"))
            .expect("the store's own 503");
        assert_eq!(throttled.phrases[0].args["n"], "1");
    }

    #[test]
    fn an_upload_the_store_completed_is_complete_though_the_program_was_told_500() {
        let mut create = rec(1, 0, "POST", "CreateMultipartUpload", Some("big"), 200);
        create.lists_mut().query = vec![("uploads".into(), "".into())];
        let q = [("uploadId", "u1")];
        let part = with_query(
            rec(2, 10, "PUT", "UploadPart", Some("big"), 200),
            &[("uploadId", "u1"), ("partNumber", "1")],
        );
        let mut lost = with_query(
            rec(3, 20, "POST", "CompleteMultipartUpload", Some("big"), 500),
            &q,
        );
        lost.rare_mut().injected = Some("lost-answer".into());
        lost.lists_mut()
            .response_headers
            .push(Header::new("x-sonde-store-status", "200"));
        lost.lists_mut()
            .response_headers
            .push(Header::new("x-sonde-fault", "lost-answer"));
        let mut again = with_query(
            rec(4, 130, "POST", "CompleteMultipartUpload", Some("big"), 404),
            &q,
        );
        again.rare_mut().error_body = Some("<Error><Code>NoSuchUpload</Code></Error>".into());
        let abort = with_query(
            rec(5, 140, "DELETE", "AbortMultipartUpload", Some("big"), 404),
            &q,
        );
        let rs = [create, part, lost, again, abort];
        let eps = episodes(&rs);
        let upload = eps.iter().find(|e| e.shape == Shape::Multipart).unwrap();
        assert!(
            !upload.title().contains("aborted") && !upload.title().contains("not completed"),
            "{}",
            upload.title()
        );
        let obs = observations(&rs, &eps);
        assert!(
            !obs.iter().any(|o| o.phrases[0].key == "obs.unfinished"),
            "{obs:#?}"
        );
    }

    #[test]
    fn a_delta_table_under_a_data_folder_keeps_its_files() {
        let rs = [
            rec(
                1,
                0,
                "PUT",
                "PutObject",
                Some("lake/data/events/part-00000-a.snappy.parquet"),
                200,
            ),
            rec(
                2,
                10,
                "PUT",
                "PutObject",
                Some("lake/data/events/day=1/f1.parquet"),
                200,
            ),
            rec(
                3,
                20,
                "PUT",
                "PutObject",
                Some("lake/data/events/_delta_log/00000000000000000001.json"),
                200,
            ),
        ];
        let eps = episodes(&rs);
        assert_eq!(eps.len(), 1, "{eps:#?}");
        assert_eq!(eps[0].format, Some(Format::Delta));
        assert_eq!(eps[0].records, vec![1, 2, 3], "the files are the commit's");
    }

    /// Two tables of one format written at once, their requests
    /// interleaved: each table's commit is its own operation, with its own
    /// files, whichever commits first.
    #[test]
    fn a_catalog_managed_delta_commit_ends_at_its_staged_commit() {
        let put = |id, ms, key: &str| rec(id, ms, "PUT", "PutObject", Some(key), 200);
        let rs = [
            put(1, 0, "lake/t/part-00000-a.snappy.parquet"),
            put(
                2,
                5,
                "lake/t/deletion_vector_6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.bin",
            ),
            put(
                3,
                10,
                "lake/t/_delta_log/_staged_commits/00000000000000000005.6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.json",
            ),
        ];
        let eps = episodes(&rs);
        assert_eq!(eps.len(), 1, "{eps:#?}");
        assert_eq!(eps[0].format, Some(Format::Delta));
        assert_eq!(eps[0].records, vec![1, 2, 3], "{eps:#?}");
        assert!(
            eps[0]
                .title()
                .starts_with("commit 5 staged for the catalog"),
            "{}",
            eps[0].title()
        );
    }

    #[test]
    fn two_tables_of_a_format_written_at_once_are_each_their_own_commits() {
        let put = |id, ms, key: &str| rec(id, ms, "PUT", "PutObject", Some(key), 200);
        let of = |eps: &[Episode], id: u64| -> Episode {
            eps.iter()
                .find(|e| e.records.contains(&id))
                .cloned()
                .expect("an operation")
        };
        // Delta: orders writes two files and commits; events writes one, between them
        let delta = [
            put(1, 0, "lake/orders/part-00000-a.snappy.parquet"),
            put(2, 5, "lake/events/part-00000-b.snappy.parquet"),
            put(3, 10, "lake/orders/part-00001-c.snappy.parquet"),
            put(4, 15, "lake/events/_delta_log/00000000000000000007.json"),
            put(5, 20, "lake/orders/_delta_log/00000000000000000003.json"),
        ];
        let eps = episodes(&delta);
        assert_eq!(eps.len(), 2, "{eps:#?}");
        let (orders, events) = (of(&eps, 5), of(&eps, 4));
        assert_eq!(orders.records, vec![1, 3, 5], "{eps:#?}");
        assert_eq!(orders.title(), "commit 3 · 2 files (200 B)");
        assert_eq!(events.records, vec![2, 4], "{eps:#?}");
        assert_eq!(events.title(), "commit 7 · 1 file (100 B)");
        assert!(eps.iter().all(|e| e.format == Some(Format::Delta)));

        // Iceberg: the same, each with its manifests
        let iceberg = [
            put(1, 0, "wh/a/data/00000-0-a.parquet"),
            put(2, 5, "wh/b/data/00000-0-b.parquet"),
            put(3, 10, "wh/b/data/00001-0-b.parquet"),
            put(4, 15, "wh/a/metadata/a-m0.avro"),
            put(5, 20, "wh/b/metadata/b-m0.avro"),
            put(6, 25, "wh/a/metadata/snap-1-0-a.avro"),
            put(7, 30, "wh/b/metadata/snap-1-0-b.avro"),
            put(8, 35, "wh/a/metadata/00001-x.metadata.json"),
            put(9, 40, "wh/b/metadata/00004-y.metadata.json"),
        ];
        let eps = episodes(&iceberg);
        assert_eq!(eps.len(), 2, "{eps:#?}");
        let (a, b) = (of(&eps, 8), of(&eps, 9));
        assert_eq!(a.records, vec![1, 4, 6, 8], "{eps:#?}");
        assert_eq!(a.title(), "commit: table metadata v1 · 3 files (300 B)");
        assert_eq!(b.records, vec![2, 3, 5, 7, 9], "{eps:#?}");
        assert_eq!(b.title(), "commit: table metadata v4 · 4 files (400 B)");

        // the same root in two buckets is two tables
        let mut other = put(2, 5, "lake/orders/part-00000-b.snappy.parquet");
        other.bucket = Some("other".into());
        let mut others = put(4, 15, "lake/orders/_delta_log/00000000000000000001.json");
        others.bucket = Some("other".into());
        let eps = episodes(&[
            put(1, 0, "lake/orders/part-00000-a.snappy.parquet"),
            other,
            put(3, 10, "lake/orders/_delta_log/00000000000000000003.json"),
            others,
        ]);
        assert_eq!(of(&eps, 3).records, vec![1, 3], "{eps:#?}");
        assert_eq!(of(&eps, 4).records, vec![2, 4], "{eps:#?}");

        // and a table left without its commit says so for itself alone
        let eps = episodes(&[
            put(1, 0, "lake/orders/part-00000-a.snappy.parquet"),
            put(2, 5, "lake/events/part-00000-b.snappy.parquet"),
            put(3, 10, "lake/events/_delta_log/00000000000000000007.json"),
            rec(
                4,
                15,
                "GET",
                "GetObject",
                Some("lake/orders/_delta_log/00000000000000000002.json"),
                200,
            ),
        ]);
        assert_eq!(of(&eps, 3).records, vec![2, 3], "{eps:#?}");
        assert_eq!(
            of(&eps, 1).title(),
            "1 file written, no commit followed (100 B)"
        );
    }

    #[test]
    fn icechunk_ducklake_and_lance_branches_are_steps() {
        let put = |id, ms, key: &str| rec(id, ms, "PUT", "PutObject", Some(key), 200);
        let titles = |rs: &[Record]| -> Vec<(String, Option<Format>)> {
            (episodes(rs).iter().map(|e| (e.title(), e.format))).collect()
        };
        assert_eq!(
            titles(&[
                put(1, 0, "ice/chunks/8A2KWFXMSK757XJ3E010"),
                put(2, 1, "ice/snapshots/8A2KWFXMSK757XJ3E010"),
                put(3, 2, "ice/repo"),
                // no Icechunk repository's
                put(4, 3, "docs/repo"),
            ]),
            [
                (
                    "commit: a new snapshot · 1 file (100 B)".into(),
                    Some(Format::Icechunk)
                ),
                ("PutObject b/docs/repo · 100 B".into(), None),
            ]
        );
        let lake = "m/t/p=1/ducklake-01a2cae3-e672-7240-b88a-e4901d37ecd4.parquet";
        let rs = [put(1, 0, lake), put(2, 9_000, "m/u/x")];
        assert_eq!(
            titles(&rs)[0],
            (
                "1 file written (100 B); the commit is the catalog's, not in this recording".into(),
                Some(Format::DuckLake)
            )
        );
        assert!(observations(&rs, &episodes(&rs)).is_empty());
        let v = "_versions/18446744073709551613.manifest";
        assert_eq!(
            titles(&[
                put(1, 0, "d.lance/_refs/tags/one.json"),
                put(2, 1, "d.lance/_refs/branches/dev.json"),
                put(3, 2, "d.lance/tree/dev/data/a.lance"),
                put(4, 3, "d.lance/data/b/1.blob"),
                put(5, 4, &format!("d.lance/tree/dev/{v}")),
                put(6, 5, &format!("d.lance/{v}")),
            ])
            .into_iter()
            .map(|t| t.0)
            .collect::<Vec<_>>(),
            [
                "tag one written",
                "branch dev made",
                "version 2 committed · 1 data file (100 B)",
                "version 2 committed · 1 blob file (100 B)",
            ]
        );
    }

    /// Files written long before their commit: what became of them is said,
    /// and a warning is for those no commit of the run took.
    #[test]
    fn files_committed_late_are_not_said_to_be_uncommitted() {
        let put = |id, ms, key: &str| rec(id, ms, "PUT", "PutObject", Some(key), 200);
        let warned = |rs: &[Record]| {
            (observations(rs, &episodes(rs)).into_iter())
                .find(|o| o.kind == "obs.orphans")
                .map(|o| o.text)
        };
        let title = |rs: &[Record], id: u64| {
            let eps = episodes(rs);
            let of = eps.iter().find(|e| e.records.contains(&id)).unwrap();
            of.title()
        };
        let part = "lake/t/part-00000-a.snappy.parquet";
        let commit = "lake/t/_delta_log/00000000000000000003.json";

        // a commit four seconds later may name them: not known, not warned of
        let late = [put(1, 0, part), put(2, 4_000, commit)];
        assert!(warned(&late).is_none());
        assert!(title(&late, 1).ends_with("which files it names is not recorded"));
        // read once it was there: committed
        let mut read = late.to_vec();
        read.push(rec(3, 5_000, "GET", "GetObject", Some(part), 200));
        assert_eq!(
            title(&read, 1),
            "1 file written, committed 4.00 s later (100 B)"
        );
        // written again before anything read it: a write is no read, and a
        // read after it is of what it wrote
        let mut twice = vec![
            put(1, 0, part),
            put(2, 4_000, commit),
            put(3, 5_000, part),
            put(4, 9_000, "lake/t/_delta_log/00000000000000000004.json"),
        ];
        let unknown =
            |rs: &[Record], id| title(rs, id).ends_with("which files it names is not recorded");
        assert!(unknown(&twice, 1) && unknown(&twice, 3));
        twice.push(rec(5, 9_500, "GET", "GetObject", Some(part), 200));
        assert!(unknown(&twice, 1));
        assert_eq!(
            title(&twice, 3),
            "1 file written, committed 4.00 s later (100 B)"
        );
        // no commit, one that failed, another table's, a checkpoint: none took them
        let mut failed = put(2, 4_000, commit);
        failed.status = Some(412);
        let other = put(2, 4_000, "lake/u/_delta_log/00000000000000000003.json");
        let hint = put(2, 4_000, "lake/t/_delta_log/_last_checkpoint");
        for then in [failed, other, hint] {
            let log = "lake/t/_delta_log/00000000000000000002.json";
            let read = rec(9, -9_000, "GET", "GetObject", Some(log), 200);
            let rs = [read, put(1, 0, part), then];
            assert!(
                warned(&rs).unwrap().starts_with("files were written"),
                "{rs:?}"
            );
        }

        // an attempt given up, its bytes written again and then committed
        let tagged = |id, ms, key: &str, tag: &str| {
            let mut r = put(id, ms, key);
            r.lists_mut()
                .response_headers
                .push(reqlog::Header::new("etag", tag));
            r
        };
        let again = [
            tagged(1, 0, part, "\"x\""),
            tagged(2, 5_000, "lake/t/part-00000-b.snappy.parquet", "\"x\""),
            put(3, 5_100, commit),
        ];
        assert!(
            warned(&again)
                .unwrap()
                .contains("the same bytes again under other names")
        );
        // (in another folder it is another partition's)
        let mut apart = again.clone();
        apart[1].key = Some("lake/t/p=1/part-00000-b.snappy.parquet".into());
        assert!(warned(&apart).is_none());

        // a log's checksum after its commit is no file left without one
        let crc = [
            put(1, 0, commit),
            put(2, 100, "lake/t/_delta_log/00000000000000000003.crc"),
        ];
        assert!(warned(&crc).is_none());

        // an Iceberg catalog commits where no request to the store says so
        let mut ice = vec![
            put(1, 0, "t/data/00000-0-a.parquet"),
            put(2, 10, "t/metadata/a-m0.avro"),
        ];
        assert!(warned(&ice).is_some());
        ice.push(put(3, 20, "t/metadata/snap-1-0-a.avro"));
        assert!(warned(&ice).is_none());
        assert!(title(&ice, 3).contains("the commit is the catalog's"));
        // the run that writes the table's metadata itself did not get there
        ice.insert(0, put(9, -5_000, "t/metadata/00001-x.metadata.json"));
        assert!(warned(&ice).is_some());
    }

    /// A Hudi file's name says which instant it is of, and its metadata
    /// table is a table of its own, no Iceberg one.
    #[test]
    fn hudi_files_are_their_instants() {
        let put = |id, ms, key: &str| rec(id, ms, "PUT", "PutObject", Some(key), 200);
        let file =
            |at: &str| format!("h/p/45b57830-3fc9-4b50-8e13-7f26a844d400-0_1-31-35_{at}.parquet");
        let (a, b) = ("20261231070815116", "20261231070828186");
        let rs = [
            put(1, 0, &format!("h/.hoodie/timeline/{a}.commit.requested")),
            put(2, 100, &file(a)),
            // another's, whose commit never comes
            put(3, 4_000, &file(b)),
            put(
                4,
                8_000,
                "h/.hoodie/metadata/files/files-0000-0_0-5-4_20261231070815116.hfile",
            ),
            put(
                5,
                8_050,
                &format!("h/.hoodie/metadata/.hoodie/timeline/{a}_20261231070827792.deltacommit"),
            ),
            put(
                6,
                8_100,
                &format!("h/.hoodie/timeline/{a}_20261231070827942.commit"),
            ),
        ];
        let eps = episodes(&rs);
        let titles: Vec<String> = eps.iter().map(Episode::title).collect();
        assert!(
            eps.iter().all(|e| e.format == Some(Format::Hudi)),
            "{titles:?}"
        );
        assert_eq!(
            titles,
            [
                "1 file written, committed 8.00 s later (100 B)",
                "1 file written, no commit followed (100 B)",
                "metadata table: deltacommit 20261231070815116 · 1 file (100 B)",
                "commit 20261231070815116",
            ]
        );
    }

    #[test]
    fn unfinished_multipart_and_aborts() {
        let create = rec(1, 0, "POST", "CreateMultipartUpload", Some("big"), 200);
        let p1 = with_query(
            rec(2, 10, "PUT", "UploadPart", Some("big"), 200),
            &[("partNumber", "1"), ("uploadId", "u1")],
        );
        let p2 = with_query(
            rec(3, 20, "PUT", "UploadPart", Some("big"), 200),
            &[("partNumber", "2"), ("uploadId", "u1")],
        );
        let create2 = rec(4, 30, "POST", "CreateMultipartUpload", Some("other"), 200);
        let abort = with_query(
            rec(5, 40, "DELETE", "AbortMultipartUpload", Some("other"), 204),
            &[("uploadId", "u2")],
        );
        let eps = episodes(&[create, p1, p2, create2, abort]);
        assert_eq!(eps.len(), 2);
        assert_eq!(
            eps[0].title(),
            "multipart upload b/big · 2 parts · 200 B (not completed)"
        );
        assert_eq!(eps[0].records, vec![1, 2, 3]);
        assert_eq!(
            eps[1].title(),
            "multipart upload b/other · 0 parts · 0 B (aborted)"
        );
        let obs = observations(&[], &eps);
        let unfinished = obs
            .iter()
            .find(|o| o.level == "warn" && o.text.starts_with("1 multipart upload never completed"))
            .expect("the unfinished upload is reported");
        assert_eq!(unfinished.episodes, vec![0], "and points at its episode");
    }

    #[test]
    fn parts_with_no_create_began_before_the_window_and_are_not_unfinished() {
        let q = [("partNumber", "1"), ("uploadId", "u1")];
        let p1 = with_query(rec(1, 0, "PUT", "UploadPart", Some("big"), 200), &q);
        let p2 = with_query(
            rec(2, 10, "PUT", "UploadPart", Some("big"), 200),
            &[("partNumber", "2"), ("uploadId", "u1")],
        );
        let eps = episodes(&[p1, p2]);
        let up = eps.iter().find(|e| e.shape == Shape::Multipart).unwrap();
        assert!(!up.title().contains("not completed"), "{}", up.title());
        let obs = observations(&[], &eps);
        assert!(
            !obs.iter().any(|o| o.text.contains("never completed")),
            "{obs:#?}"
        );
    }

    #[test]
    fn iceberg_commit_gathers_files_and_orphans_are_reported() {
        let data = rec(
            1,
            0,
            "PUT",
            "PutObject",
            Some("t/data/00000-0-a.parquet"),
            200,
        );
        let manifest = rec(2, 10, "PUT", "PutObject", Some("t/metadata/a-m0.avro"), 200);
        let list = rec(
            3,
            20,
            "PUT",
            "PutObject",
            Some("t/metadata/snap-1-0-a.avro"),
            200,
        );
        let meta = rec(
            4,
            30,
            "PUT",
            "PutObject",
            Some("t/metadata/00001-x.metadata.json"),
            200,
        );
        // later: files written and never committed
        let orphan = rec(
            5,
            10_000,
            "PUT",
            "PutObject",
            Some("t/data/00001-0-b.parquet"),
            200,
        );
        let unrelated = rec(6, 20_000, "GET", "GetObject", Some("readme"), 200);
        let eps = episodes(&[data, manifest, list, meta, orphan, unrelated]);
        assert_eq!(eps.len(), 3, "{eps:#?}");
        assert_eq!(eps[0].format, Some(Format::Iceberg));
        assert_eq!(
            eps[0].title(),
            "commit: table metadata v1 · 3 files (300 B)"
        );
        assert_eq!(eps[1].title(), "1 file written, no commit followed (100 B)");
        assert!(
            observations(&[], &eps)
                .iter()
                .any(|o| o.text.contains("no commit after them"))
        );
    }

    #[test]
    fn a_parquet_file_is_no_table_until_the_run_touches_its_log() {
        // what Spark, Hive, Hudi and DuckDB write: the names alone
        let spark = rec(
            1,
            0,
            "GET",
            "GetObject",
            Some("out/part-00000-a.parquet"),
            200,
        );
        let hive = rec(
            2,
            10,
            "GET",
            "GetObject",
            Some("wh/data/x=1/a.parquet"),
            200,
        );
        let eps = episodes(&[spark.clone(), hive.clone()]);
        assert_eq!(eps.len(), 2, "{eps:#?}");
        assert!(eps.iter().all(|e| e.format.is_none()), "{eps:#?}");
        assert!(eps.iter().all(|e| e.shape == Shape::Request), "{eps:#?}");

        // the same reads beside a table's log are that table's
        let log = with_query(
            rec(3, 20, "GET", "ListObjectsV2", None, 200),
            &[("prefix", "out/_delta_log/")],
        );
        let meta = rec(
            4,
            30,
            "GET",
            "GetObject",
            Some("wh/metadata/v2.metadata.json"),
            200,
        );
        let eps = episodes(&[spark.clone(), hive.clone(), log.clone(), meta]);
        let formats: Vec<_> = eps.iter().filter_map(|e| e.format).collect();
        assert_eq!(formats, vec![Format::Delta, Format::Iceberg], "{eps:#?}");
        assert_eq!(eps.iter().map(|e| e.records.len()).sum::<usize>(), 4);

        // another table's log, or the same root in another bucket, backs nothing
        let mut elsewhere = log;
        elsewhere.bucket = Some("other".into());
        let other = rec(
            5,
            40,
            "GET",
            "GetObject",
            Some("lake/_delta_log/00000000000000000001.json"),
            200,
        );
        let eps = episodes(&[spark, elsewhere, other]);
        let read = eps.iter().find(|e| e.records == vec![1]).expect("its own");
        assert_eq!(read.format, None, "{eps:#?}");
    }

    #[test]
    fn delta_commits_races_and_refusals() {
        let mut won = rec(
            1,
            0,
            "PUT",
            "PutObject",
            Some("t/_delta_log/00000000000000000007.json"),
            200,
        );
        won.lists_mut().request_headers = vec![Header::new("If-None-Match", "*")];
        let mut lost = rec(
            2,
            50,
            "PUT",
            "PutObject",
            Some("t/_delta_log/00000000000000000008.json"),
            412,
        );
        lost.lists_mut().request_headers = vec![Header::new("If-None-Match", "*")];
        lost.rare_mut().error_body = Some("<Error><Code>PreconditionFailed</Code></Error>".into());
        let mut refused = rec(3, 100, "DELETE", "DeleteObject", Some("x"), 403);
        refused.lists_mut().response_headers = vec![Header::new("x-sonde-proxy", "refused")];
        let records = [won, lost, refused];
        let eps = episodes(&records);
        assert_eq!(eps[0].title(), "commit 7");
        assert_eq!(
            eps[0].notes(),
            vec!["conditional create (If-None-Match: *)"]
        );
        assert_eq!(
            *eps[1].outcome(),
            Outcome::Failed("412 PreconditionFailed".into())
        );
        assert!(eps[1].notes().iter().any(|n| n.starts_with("lost a race")));
        assert_eq!(*eps[2].outcome(), Outcome::Refused);
        // the operation says the race; a writer that lost one is no finding (18.0)
        assert!(observations(&records, &eps).is_empty());
    }

    #[test]
    fn pages_of_one_listing() {
        let first = with_query(
            rec(1, 0, "GET", "ListObjectsV2", None, 200),
            &[("list-type", "2"), ("prefix", "logs/")],
        );
        let next = with_query(
            rec(2, 10, "GET", "ListObjectsV2", None, 200),
            &[
                ("list-type", "2"),
                ("prefix", "logs/"),
                ("continuation-token", "t"),
            ],
        );
        let again = with_query(
            rec(3, 20, "GET", "ListObjectsV2", None, 200),
            &[("list-type", "2"), ("prefix", "logs/")],
        );
        let eps = episodes(&[first, next, again]);
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].title(), "listed b/logs/ in 2 pages");
        assert_eq!(eps[1].title(), "ListObjectsV2 b/logs/");
    }

    #[test]
    fn parts() {
        assert_eq!(
            part_of("db/manifest/00000000000000000012.manifest"),
            Some(Part::SlateManifest(12))
        );
        assert_eq!(
            part_of("db/wal/00000000000000000001.sst"),
            Some(Part::SlateWal(1))
        );
        assert_eq!(part_of("db/compacted/01J9ZCQ.sst"), Some(Part::SlateSst));
        assert_eq!(
            part_of("db/gc/manifest.boundary"),
            Some(Part::SlateGcBoundary)
        );
        assert_eq!(
            part_of("t/metadata/00003-6c5e.metadata.json"),
            Some(Part::IcebergMetadata(Some(3)))
        );
        assert_eq!(
            part_of("t/metadata/v2.metadata.json"),
            Some(Part::IcebergMetadata(Some(2)))
        );
        assert_eq!(
            part_of("t/metadata/snap-1-0-abc.avro"),
            Some(Part::IcebergManifestList)
        );
        assert_eq!(
            part_of("t/metadata/abc-m0.avro"),
            Some(Part::IcebergManifest)
        );
        assert_eq!(
            part_of("t/data/x=1/00000-0-abc.parquet"),
            Some(Part::IcebergData)
        );
        assert_eq!(
            part_of("t/_delta_log/00000000000000000004.json"),
            Some(Part::DeltaCommit(4))
        );
        assert_eq!(
            part_of("t/part-00000-abc.snappy.parquet"),
            Some(Part::DeltaData)
        );
        assert_eq!(part_of("logs/2026/a.json"), None);
        assert_eq!(
            part_of("manifest/12.manifest"),
            None,
            "SlateDB ids are 20 digits"
        );
    }

    #[test]
    fn lance_parts() {
        // a version is stored as u64::MAX - v, so the newest lists first
        assert_eq!(
            part_of("d.lance/_versions/18446744073709551608.manifest"),
            Some(Part::LanceManifest(7))
        );
        assert_eq!(
            part_of("d.lance/_versions/3.manifest"),
            Some(Part::LanceManifest(3)),
            "the older naming"
        );
        assert_eq!(
            part_of("d.lance/_transactions/6-0a1b.txn"),
            Some(Part::LanceTransaction)
        );
        assert_eq!(part_of("d.lance/data/0a1b.lance"), Some(Part::LanceData));
        assert_eq!(
            part_of("d.lance/_indices/0a1b/page_data.lance"),
            Some(Part::LanceIndex)
        );
        assert_eq!(
            part_of("d.lance/_deletions/0-4-99.arrow"),
            Some(Part::LanceDeletion)
        );
        // (a Parquet file under data/ is no format's by its path alone)
        assert_eq!(part_of("d/data/a.parquet"), None);
    }

    /// A request at `ms`: PUT (with `bytes`), GET, DELETE or a copy.
    fn req(id: u64, ms: i64, method: &str, key: &str, bytes: u64) -> Record {
        let operation = match method {
            "PUT" => "PutObject",
            "DELETE" => "DeleteObject",
            "COPY" => "CopyObject",
            _ => "GetObject",
        };
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + ms).unwrap(),
            method: if method == "COPY" { "PUT" } else { method }.into(),
            kind: operation.into(),
            bucket: Some("lake".into()),
            key: Some(key.into()),
            status: Some(if method == "DELETE" { 204 } else { 200 }),
            latency_ms: 5.0,
            request_bytes: Some(bytes).into(),
            ..Default::default()
        }
    }

    #[test]
    fn hudi_and_paimon_keys_are_parts() {
        let instant = |s: &str| match part_of(s) {
            Some(Part::HudiInstant { action, state, .. }) => Some((action, state)),
            _ => None,
        };
        use sonde_proxy::part::HudiState::*;
        assert_eq!(
            instant("t/.hoodie/20261112093000123.commit"),
            Some(("commit".into(), Completed))
        );
        assert_eq!(
            instant("t/.hoodie/20261112093000123.deltacommit.requested"),
            Some(("deltacommit".into(), Requested))
        );
        assert_eq!(
            instant("t/.hoodie/20261112093000123.inflight"),
            Some(("commit".into(), Inflight))
        );
        // 1.x: the timeline folder, the completion time in the name
        assert_eq!(
            instant(".hoodie/timeline/20261112093000123_20261112093001456.replacecommit"),
            Some(("replacecommit".into(), Completed))
        );
        assert_eq!(instant("t/.hoodie/notes.txt"), None);
        assert_eq!(
            part_of("t/.hoodie/hoodie.properties"),
            Some(Part::HudiProperties)
        );
        assert_eq!(
            part_of("t/.hoodie/.temp/20261112093000123/dt=1/f1_0-1-2_2026.parquet.marker.CREATE"),
            Some(Part::HudiMarker)
        );
        assert_eq!(
            part_of("t/dt=1/3b2a-0_0-21-23_20261112093000123.parquet"),
            Some(Part::HudiData)
        );
        assert_eq!(
            part_of("t/dt=1/.3b2a-0_20261112093000123.log.1_0-21-23"),
            Some(Part::HudiData)
        );
        std::assert_matches!(
            part_of("t/.hoodie/metadata/.hoodie/20261112093000123.deltacommit"),
            Some(Part::HudiInstant { metadata: true, .. })
        );
        assert_eq!(
            part_of("p/snapshot/snapshot-7"),
            Some(Part::PaimonSnapshot(7))
        );
        assert_eq!(part_of("p/snapshot/LATEST"), Some(Part::PaimonHint));
        assert_eq!(part_of("p/schema/schema-0"), Some(Part::PaimonSchema(0)));
        assert_eq!(
            part_of("p/manifest/manifest-list-6f1a-0"),
            Some(Part::PaimonManifest)
        );
        assert_eq!(
            part_of("p/dt=1/bucket-0/data-6f1a-0.orc"),
            Some(Part::PaimonData)
        );
        // SlateDB's manifests stay SlateDB's
        assert_eq!(
            part_of("db/manifest/00000000000000000001.manifest"),
            Some(Part::SlateManifest(1))
        );
        assert_eq!(listed_format("t/.hoodie/").map(|x| x.0), Some(Format::Hudi));
    }

    #[test]
    fn a_hudi_write_is_one_commit_with_its_files() {
        let t = "t/.hoodie/20261112093000123";
        let rs = vec![
            req(1, 0, "GET", "t/.hoodie/hoodie.properties", 0),
            req(2, 10, "PUT", &format!("{t}.commit.requested"), 0),
            req(3, 20, "PUT", &format!("{t}.inflight"), 900),
            req(
                4,
                30,
                "PUT",
                "t/.hoodie/.temp/20261112093000123/dt=1/a.marker.CREATE",
                0,
            ),
            req(
                5,
                40,
                "PUT",
                "t/dt=1/a-0_0-1-2_20261112093000123.parquet",
                4000,
            ),
            req(
                6,
                50,
                "PUT",
                "t/dt=2/b-0_0-1-3_20261112093000123.parquet",
                6000,
            ),
            req(7, 60, "PUT", &format!("{t}.commit"), 1200),
            req(
                8,
                70,
                "DELETE",
                "t/.hoodie/.temp/20261112093000123/dt=1/a.marker.CREATE",
                0,
            ),
        ];
        let eps = episodes(&rs);
        let commit = eps
            .iter()
            .find(|e| e.format == Some(Format::Hudi) && e.records.contains(&7))
            .unwrap();
        assert_eq!(commit.records, [1, 2, 3, 4, 5, 6, 7], "{eps:#?}");
        assert_eq!(
            commit.title(),
            "commit 20261112093000123 · 2 files (9.8 KiB)"
        );
        // the markers cleared afterwards are said as deletes
        let cleared = eps.iter().find(|e| e.records == [8]).unwrap();
        assert_eq!(cleared.format, Some(Format::Hudi));
        assert_eq!(cleared.title(), "1 file deleted");
    }

    #[test]
    fn hudi_files_of_several_writes_are_committed_by_their_own() {
        let (a, b) = ("20261112093000123", "20261112093000456");
        let base = |id, at, i: &str| {
            let k = format!("t/dt=1/{id}a-0_0-1-2_{i}.parquet");
            req(id, at, "PUT", &k, 4000)
        };
        let log = |id, at, i: &str| {
            let k = format!("t/dt=1/.{id}a-0_{i}.log.1_0-1-2");
            req(id, at, "PUT", &k, 4000)
        };
        let done =
            |id, at, i: &str| req(id, at, "PUT", &format!("t/.hoodie/{i}.deltacommit"), 1200);
        let said = |rs: &[Record]| {
            let eps = episodes(rs);
            eps.iter().find(|e| e.records[0] == 1).unwrap().title()
        };
        // a base file is its commit's; a log file beside it is known to be by its own instant only
        let t = said(&[base(1, 0, a), log(2, 10, a), done(3, 5000, a)]);
        assert!(t.starts_with("2 files written, committed"), "{t}");
        let t = said(&[base(1, 0, a), log(2, 10, b), done(3, 5000, a)]);
        assert!(t.ends_with("which files it names is not recorded"), "{t}");
        // at once, too: each commit has its own files, and one with none is said
        let near = [
            base(1, 0, a),
            base(2, 10, b),
            done(3, 500, a),
            done(4, 900, b),
        ];
        let titles =
            |rs: &[Record]| -> Vec<String> { episodes(rs).iter().map(Episode::title).collect() };
        assert_eq!(
            titles(&near),
            [
                format!("deltacommit {a} · 1 file (3.9 KiB)"),
                format!("deltacommit {b} · 1 file (3.9 KiB)")
            ]
        );
        assert!(titles(&near[..3])[1].contains("no commit followed"));
        // an older Hudi names a log file by its base's instant, done before it
        let t = said(&[log(1, 0, a), done(2, 5000, b)]);
        assert!(t.ends_with("which files it names is not recorded"), "{t}");
        let mut rs = vec![done(9, -9000, a), log(1, 0, a), done(2, 5000, b)];
        let late = |rs: &[Record]| {
            let eps = episodes(rs);
            eps.iter().find(|e| e.records.contains(&1)).unwrap().title()
        };
        assert!(late(&rs).ends_with("which files it names is not recorded"));
        rs.push(done(3, 9000, a));
        assert!(!late(&rs).contains("written, committed"), "{}", late(&rs));
        // two writes' files at once: committed once both are, and not before
        let mut two = vec![base(1, 0, a), base(2, 10, b), done(3, 5000, a)];
        let t = said(&two);
        assert!(t.contains("no commit followed"), "{t}");
        two.push(done(4, 9000, b));
        let t = said(&two);
        assert!(t.starts_with("2 files written, committed"), "{t}");
    }

    #[test]
    fn a_paimon_commit_is_its_snapshot() {
        let rs = vec![
            req(1, 0, "GET", "p/snapshot/LATEST", 0),
            req(2, 10, "PUT", "p/dt=1/bucket-0/data-6f1a-0.orc", 3000),
            req(3, 20, "PUT", "p/manifest/manifest-6f1a-0", 500),
            req(4, 30, "PUT", "p/manifest/manifest-list-6f1a-0", 200),
            req(5, 40, "PUT", "p/snapshot/snapshot-7", 300),
            req(6, 50, "PUT", "p/snapshot/LATEST", 1),
        ];
        let eps = episodes(&rs);
        let titles: Vec<(String, Option<Format>)> =
            eps.iter().map(|e| (e.title(), e.format)).collect();
        assert_eq!(
            titles,
            [
                (
                    "snapshot 7 · 1 file (2.9 KiB)".to_string(),
                    Some(Format::Paimon)
                ),
                ("LATEST hint updated".to_string(), Some(Format::Paimon)),
            ]
        );
    }

    #[test]
    fn a_rename_commit_and_directory_markers_are_findings() {
        let mut rs = Vec::new();
        let mut id = 0;
        let mut next = || {
            id += 1;
            id
        };
        for i in 0..4 {
            let (src, dst) = (
                format!("out/_temporary/0/task_{i}/part-{i}.parquet"),
                format!("out/part-{i}.parquet"),
            );
            let mut copy = req(next(), i * 100, "COPY", &dst, 0);
            copy.lists_mut().request_headers =
                vec![Header::new("x-amz-copy-source", format!("lake/{src}"))];
            rs.push(copy);
            rs.push(req(next(), i * 100 + 10, "DELETE", &src, 0));
            rs.push(req(next(), i * 100 + 20, "PUT", &format!("out/d{i}/"), 0));
            rs.push(req(
                next(),
                i * 100 + 30,
                "DELETE",
                &format!("out/d{i}/"),
                0,
            ));
        }
        let eps = episodes(&rs);
        let obs = observations(&rs, &eps);
        let find = |k: &str| {
            obs.iter()
                .find(|o| o.phrases[0].key == k)
                .unwrap_or_else(|| panic!("{k}: {obs:#?}"))
        };
        let rename = find("obs.rename");
        assert_eq!(rename.level, "warn");
        assert_eq!(rename.saves_requests, 8);
        assert!(
            rename
                .text
                .starts_with("4 objects copied out of _temporary/")
        );
        assert!(
            rename
                .fixes
                .iter()
                .any(|f| f.code.contains("committer.name=magic"))
        );
        let markers = find("obs.markers");
        assert_eq!(markers.saves_requests, 4);
        assert!(markers.text.starts_with("4 directory markers written"));
    }

    /// Whether keeping the first answer in place of the requests a finding
    /// saves would change what the program sees: each saved read answered
    /// as the first did, with no write to what it reads in between. What a
    /// hot key's cache and a listing kept from the first must hold.
    /// Whether each read a finding saves would be answered as the store
    /// did by the read of the same before it (one that failed answered
    /// nothing to keep): nothing written there between, the same status and
    /// ETag.
    fn a_kept_answer_is_the_same(records: &[Record], o: &Observation) -> bool {
        let by_id = |id: u64| records.iter().find(|r| r.id == id).unwrap();
        let etag = |r: &Record| response_header(r, "etag").map(str::to_string);
        let is_listing = |r: &Record| r.kind.starts_with("ListObjects");
        let place = |r: &Record| match query(r, "prefix") {
            Some(p) if is_listing(r) => p.to_string(),
            _ => r.key.as_deref().unwrap_or("").to_string(),
        };
        o.saved_ids.iter().map(|&id| by_id(id)).all(|saved| {
            if crate::summary::is_failure(saved) {
                return true;
            }
            let listing = is_listing(saved);
            let at = (saved.time, saved.id);
            let Some(kept) = records
                .iter()
                .filter(|r| crate::profile::is_read(r) && is_listing(r) == listing)
                .filter(|r| !crate::summary::is_failure(r))
                .filter(|r| place(r) == place(saved) && (r.time, r.id) < at)
                .max_by_key(|r| (r.time, r.id))
            else {
                return false;
            };
            let changed = records.iter().any(|w| {
                !crate::profile::is_read(w)
                    && (w.time, w.id) > (kept.time, kept.id)
                    && (w.time, w.id) < at
                    && w.key.as_deref().is_some_and(|k| {
                        if listing {
                            k.starts_with(&place(kept))
                        } else {
                            k == place(kept)
                        }
                    })
            });
            !changed && saved.status == kept.status && etag(saved) == etag(kept)
        })
    }

    #[test]
    fn a_hot_key_is_one_a_cache_answers_as_the_store_did() {
        let get = |id: u64, key: &str, status: u16| {
            rec(id, id as i64 * 10, "GET", "GetObject", Some(key), status)
        };
        let put = |id: u64, key: &str| rec(id, id as i64 * 10, "PUT", "PutObject", Some(key), 200);
        let hot = |rs: &[Record]| -> Vec<Observation> {
            let all = observations(rs, &episodes(rs));
            for o in all.iter().filter(|o| o.phrases[0].key == "obs.hot") {
                assert!(
                    a_kept_answer_is_the_same(rs, o),
                    "{} would change what the program reads",
                    o.text
                );
            }
            all.into_iter()
                .filter(|o| o.phrases[0].key == "obs.hot")
                .collect()
        };
        let traced = |rs: &[Record]| {
            traces(rs, &episodes(rs))
                .iter()
                .any(|o| o.phrases[0].key == "obs.hot")
        };
        // read 15 times, unchanged: a cache reads it once
        let same: Vec<Record> = (1..=15).map(|i| get(i, "conf.json", 200)).collect();
        assert_eq!(hot(&same).len(), 1);
        assert!(
            hot(&same)[0]
                .fixes
                .iter()
                .any(|f| f.code.contains("lru_cache"))
        );
        // written before each read: a cache would answer the first value
        let rewritten: Vec<Record> = (0..15u64)
            .flat_map(|i| {
                [
                    put(2 * i + 1, "state/counter"),
                    get(2 * i + 2, "state/counter", 200),
                ]
            })
            .collect();
        assert!(hot(&rewritten).is_empty());
        assert!(
            !traced(&rewritten),
            "nor is it a trace that tells a fix from less"
        );
        // written once before the reads and once after: the reads between are one value
        let mut around = vec![put(1, "conf.json")];
        around.extend((2..=16).map(|i| get(i, "conf.json", 200)));
        around.push(put(17, "conf.json"));
        assert_eq!(hot(&around).len(), 1);
        // deleted between them, by a DeleteObjects that names it
        let mut deleted: Vec<Record> = (1..=15).map(|i| get(i, "conf.json", 200)).collect();
        let mut batch = rec(8, 75, "POST", "DeleteObjects", None, 200);
        batch.rare_mut().request_body =
            Some("<Delete><Object><Key>conf.json</Key></Object></Delete>".into());
        deleted.push(batch);
        // each stretch between the writes on its own: 7 reads, then 8, a
        // cache reading each once
        let between = hot(&deleted);
        assert_eq!(between.len(), 1);
        assert_eq!(
            (
                between[0].phrases[0].args["n"].as_ref(),
                between[0].saves_requests
            ),
            ("15", 13)
        );
        // rewritten after its reads and read once more: the reads before
        // are a finding still (hot.py with its write)
        let mut once_more: Vec<Record> = (1..=25).map(|i| get(i, "conf.json", 200)).collect();
        once_more.push(put(26, "conf.json"));
        once_more.push(get(27, "conf.json", 200));
        let found = hot(&once_more);
        assert_eq!((found.len(), found[0].saves_requests), (1, 24));
        // changed by another writer: the store said another ETag
        let other: Vec<Record> = (1..=15)
            .map(|i| {
                let mut r = get(i, "conf.json", 200);
                r.lists_mut().response_headers = vec![reqlog::Header {
                    name: "ETag".into(),
                    value: if i < 8 {
                        "\"a\"".into()
                    } else {
                        "\"b\"".into()
                    },
                }];
                r
            })
            .collect();
        assert!(hot(&other).is_empty());
        // some reads throttled: they said nothing of the key, and a cache
        // would not have sent them either
        let throttled: Vec<Record> = (1..=15)
            .map(|i| get(i, "conf.json", if i % 4 == 0 { 503 } else { 200 }))
            .collect();
        assert_eq!(hot(&throttled).len(), 1);
        assert_eq!(hot(&throttled)[0].phrases[0].args["n"], "15");
        // missed once among them: a key polled for, not one to cache
        let mut polled = throttled.clone();
        polled.push(get(16, "conf.json", 404));
        assert!(hot(&polled).is_empty());
        // looked up and not found each time: lru_cache keeps no exception,
        // and a key polled for may appear
        let missing: Vec<Record> = (1..=12).map(|i| get(i, "nothing/here", 404)).collect();
        assert!(hot(&missing).is_empty());
        assert!(!traced(&missing));
        // read in ranges: the parallel reading of one object, not a key to keep whole
        let ranged: Vec<Record> = (1..=12)
            .map(|i| {
                let mut r = get(i, "big.parquet", 206);
                r.lists_mut().request_headers = vec![reqlog::Header {
                    name: "Range".into(),
                    value: format!("bytes={}-{}", i * 100, i * 100 + 99).into(),
                }];
                r
            })
            .collect();
        assert!(hot(&ranged).is_empty());
    }

    #[test]
    fn a_prefix_written_between_its_listings_is_not_one_to_list_once() {
        let list = |id: u64| {
            with_query(
                rec(id, id as i64 * 10, "GET", "ListObjectsV2", None, 200),
                &[("list-type", "2"), ("prefix", "inbox/")],
            )
        };
        let found = |rs: &[Record]| {
            let all = observations(rs, &episodes(rs));
            for o in all.iter().filter(|o| o.phrases[0].key == "obs.listed") {
                assert!(
                    a_kept_answer_is_the_same(rs, o),
                    "{} would change what the program sees",
                    o.text
                );
            }
            all.iter().any(|o| o.phrases[0].key == "obs.listed")
        };
        let listed: Vec<Record> = (1..=6).map(list).collect();
        assert!(found(&listed));
        // a file arrives between the listings: the program looks for it
        let mut polled = listed.clone();
        polled.push(rec(100, 35, "PUT", "PutObject", Some("inbox/new.csv"), 200));
        assert!(!found(&polled));
        // a write elsewhere changes nothing
        let mut elsewhere = listed.clone();
        elsewhere.push(rec(
            100,
            35,
            "PUT",
            "PutObject",
            Some("outbox/new.csv"),
            200,
        ));
        assert!(found(&elsewhere));
    }
}
