//! What part of a table format a key names: a SlateDB manifest or WAL, an
//! Iceberg, Delta, Lance, Hudi, Paimon, Icechunk or DuckLake commit or data
//! file. Faults aim at
//! a table's log by it; the analysis groups a run's requests by it.

use serde::Serialize;

/// A storage format sonde recognizes from keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Format {
    SlateDB,
    Iceberg,
    Delta,
    Lance,
    Hudi,
    Paimon,
    Icechunk,
    DuckLake,
    // a ready-made tool's own store: its keys name no [`Part`]
    #[serde(rename = "restic")]
    Restic,
    #[serde(rename = "kopia")]
    Kopia,
    Litestream,
    ClickHouse,
    #[serde(rename = "DVC")]
    Dvc,
    #[serde(rename = "MLflow")]
    Mlflow,
}

impl Format {
    /// Whether it is a table format, not a tool's own store (a backup's, a
    /// database's blobs, a cache of files).
    pub fn is_table(self) -> bool {
        use Format::*;
        !matches!(
            self,
            Restic | Kopia | Litestream | ClickHouse | Dvc | Mlflow
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::SlateDB => "SlateDB",
            Format::Iceberg => "Iceberg",
            Format::Delta => "Delta",
            Format::Lance => "Lance",
            Format::Hudi => "Hudi",
            Format::Paimon => "Paimon",
            Format::Icechunk => "Icechunk",
            Format::DuckLake => "DuckLake",
            Format::Restic => "restic",
            Format::Kopia => "kopia",
            Format::Litestream => "Litestream",
            Format::ClickHouse => "ClickHouse",
            Format::Dvc => "DVC",
            Format::Mlflow => "MLflow",
        }
    }
}

/// What a key is within its format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    SlateManifest(u64),
    SlateWal(u64),
    SlateSst,
    SlateCompactions(u64),
    SlateGcBoundary,
    IcebergMetadata(Option<u64>),
    IcebergVersionHint,
    IcebergManifestList,
    IcebergManifest,
    IcebergData,
    /// A snapshot's statistics: a Puffin file in `metadata/` (`*.puffin`,
    /// `*.stats`).
    IcebergPuffin,
    /// A v3 table's deletion vectors: a Puffin file beside its data.
    IcebergDeletes,
    DeltaCommit(u64),
    DeltaCheckpoint,
    DeltaLastCheckpoint,
    DeltaData,
    /// A version's checksum: `_delta_log/<n>.crc`, read and written beside
    /// each commit by Delta Kernel and delta-rs.
    DeltaChecksum(u64),
    /// Log compaction: `_delta_log/<x>.<y>.compacted.json`.
    DeltaCompacted,
    /// A V2 checkpoint's sidecar: `_delta_log/_sidecars/<uuid>.parquet`.
    DeltaSidecar,
    /// A catalog-managed table's commit, staged before the catalog takes
    /// it: `_delta_log/_staged_commits/<n>.<uuid>.json`.
    DeltaStagedCommit(u64),
    /// Rows marked deleted: `deletion_vector_<uuid>.bin`, beside the data
    /// (a data file: whose, its table's log says).
    DeltaDeletionVector,
    /// A dataset's version: `_versions/<n>.manifest`, written if absent.
    LanceManifest(u64),
    /// What a commit did, written before its manifest: `_transactions/*.txn`.
    LanceTransaction,
    /// A fragment's file: `data/*.lance`.
    LanceData,
    /// An index's file: `_indices/<uuid>/…`.
    LanceIndex,
    /// Rows marked deleted in a fragment: `_deletions/*`.
    LanceDeletion,
    /// Large values kept beside a fragment: `data/<file>/<id>.blob`.
    LanceBlob,
    /// A name for a version: `_refs/tags/<name>.json`.
    LanceTag,
    /// A branch's start, its versions being under `tree/<name>/`:
    /// `_refs/branches/<name>.json`.
    LanceBranch,
    /// A Hudi instant on its timeline: `.hoodie/<instant>.<action>[.<state>]`
    /// (1.x: `.hoodie/timeline/<instant>_<completed>.<action>`).
    HudiInstant {
        instant: String,
        action: String,
        state: HudiState,
        /// Of the metadata table under `.hoodie/metadata/`.
        metadata: bool,
    },
    /// `.hoodie/hoodie.properties`: the table's settings.
    HudiProperties,
    /// What a write marks while it runs (`.hoodie/.temp/`), and `.hoodie/.aux/`.
    HudiMarker,
    /// A base file (`<file id>_<token>_<instant>.parquet`) or a log file
    /// (`.<file id>_<instant>.log.<n>_<token>`).
    HudiData,
    /// `snapshot/snapshot-<n>`: a Paimon commit.
    PaimonSnapshot(u64),
    /// `snapshot/LATEST` or `snapshot/EARLIEST`: a hint to the newest or oldest.
    PaimonHint,
    /// `manifest/manifest-*`, `manifest-list-*`, `index-manifest-*`.
    PaimonManifest,
    /// `schema/schema-<n>`.
    PaimonSchema(u64),
    /// A data or changelog file in a bucket: `bucket-<n>/data-*`.
    PaimonData,
    /// `repo`: what an Icechunk repository's branches, tags and snapshots
    /// are, written over at each commit. The name alone is a guess.
    IcechunkRepo,
    /// Icechunk 1's branches and tags: `refs/branch.<name>/ref.json`.
    IcechunkRef,
    /// `chunks/<id>`.
    IcechunkChunk,
    /// `manifests/<id>`, `snapshots/<id>`, `transactions/<id>`.
    IcechunkLog,
    /// The `repo` file as it was before a commit: `overwritten/repo.*`.
    IcechunkOld,
    /// `ducklake-<uuid>.parquet`; its commits are in a database.
    DuckLakeData,
    /// `ducklake-<uuid>-delete.parquet`: rows marked deleted.
    DuckLakeDeletes,
}

/// Where a Hudi instant is: asked for, begun, or completed (the commit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudiState {
    Requested,
    Inflight,
    Completed,
}

impl Part {
    pub fn format(&self) -> Format {
        use Part::*;
        match self {
            SlateManifest(_) | SlateWal(_) | SlateSst | SlateCompactions(_) | SlateGcBoundary => {
                Format::SlateDB
            }
            IcebergMetadata(_) | IcebergVersionHint | IcebergManifestList | IcebergManifest
            | IcebergData | IcebergPuffin | IcebergDeletes => Format::Iceberg,
            DeltaCommit(_) | DeltaCheckpoint | DeltaLastCheckpoint | DeltaData
            | DeltaChecksum(_) | DeltaCompacted | DeltaSidecar | DeltaStagedCommit(_)
            | DeltaDeletionVector => Format::Delta,
            LanceManifest(_) | LanceTransaction | LanceData | LanceIndex | LanceDeletion
            | LanceBlob | LanceTag | LanceBranch => Format::Lance,
            HudiInstant { .. } | HudiProperties | HudiMarker | HudiData => Format::Hudi,
            PaimonSnapshot(_) | PaimonHint | PaimonManifest | PaimonSchema(_) | PaimonData => {
                Format::Paimon
            }
            IcechunkRepo | IcechunkRef | IcechunkChunk | IcechunkLog | IcechunkOld => {
                Format::Icechunk
            }
            DuckLakeData | DuckLakeDeletes => Format::DuckLake,
        }
    }

    /// Whether the part's key alone is a guess at whose it is: taken beside
    /// that table's log.
    pub fn is_guess(&self) -> bool {
        self.is_data() || matches!(self, Part::IcechunkRepo)
    }

    /// What a table holds, not what it says of itself: rows, their indexes
    /// and deletions.
    pub fn is_content(&self) -> bool {
        use Part::*;
        self.is_data()
            || matches!(
                self,
                LanceData
                    | LanceIndex
                    | LanceDeletion
                    | LanceBlob
                    | IcechunkChunk
                    | DuckLakeData
                    | DuckLakeDeletes
            )
    }

    /// A data file: said by its name alone ([`part_of`]), or by its table's
    /// log ([`data_of`]).
    pub fn is_data(&self) -> bool {
        use Part::*;
        matches!(
            self,
            IcebergData | IcebergDeletes | DeltaData | DeltaDeletionVector | HudiData | PaimonData
        )
    }

    /// Whether a write of this part ends a step of the format.
    pub fn commits(&self) -> bool {
        use Part::*;
        matches!(
            self,
            SlateManifest(_)
                | SlateWal(_)
                | SlateSst
                | SlateCompactions(_)
                | IcebergMetadata(_)
                | IcebergVersionHint
                | DeltaCommit(_)
                | DeltaCheckpoint
                | DeltaLastCheckpoint
                // the last a catalog-managed table's writer puts in the store
                | DeltaStagedCommit(_)
                | LanceManifest(_)
                | LanceTag
                | LanceBranch
                | IcechunkRepo
                | IcechunkRef
                | HudiInstant {
                    state: HudiState::Completed,
                    ..
                }
                | HudiProperties
                | PaimonSnapshot(_)
                | PaimonHint
                | PaimonSchema(_)
        )
    }
}

impl Part {
    /// Whether a write of this part says which files its table has from
    /// then on: a commit, where a hint, a checkpoint or a schema names none.
    pub fn names_files(&self) -> bool {
        use Part::*;
        match self {
            HudiInstant { action, .. } => {
                self.commits() && !matches!(action.as_str(), "clean" | "rollback" | "savepoint")
            }
            IcebergVersionHint | DeltaCheckpoint | DeltaLastCheckpoint | HudiProperties
            | PaimonHint | PaimonSchema(_) | LanceTag | LanceBranch => false,
            _ => self.commits(),
        }
    }
}

fn digits(s: &str, n: usize) -> Option<u64> {
    (s.len() == n && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// A data file of a table of `format`, for the formats whose data files
/// are not known by their folder: what a Parquet file under a table's root
/// is once that table's log (`_delta_log/`, `metadata/`, …) was seen.
pub fn data_of(format: Format) -> Option<Part> {
    match format {
        Format::Iceberg => Some(Part::IcebergData),
        Format::Delta => Some(Part::DeltaData),
        Format::Hudi => Some(Part::HudiData),
        Format::Paimon => Some(Part::PaimonData),
        _ => None,
    }
}

/// Whether a key may be a table's data file: one [`part_of`] knows by its
/// name, or a Parquet file under a `data/` folder or named `part-*`, as
/// Iceberg, Delta, Hive and Spark all write them. Whose it is, if any
/// table's, its path does not say: the log beside it does ([`data_of`]).
pub fn may_be_data(key: &str) -> bool {
    let name = key.rsplit('/').next().unwrap_or(key);
    (name.ends_with(".parquet") && (key.contains("/data/") || name.starts_with("part-")))
        || part_of(key).is_some_and(|p| p.is_guess())
}

/// A data file as Iceberg's writers name it:
/// `<partition>-<task>-<uuid>[-<n>].parquet` (`00000-0-6c5e…-00001.parquet`).
fn iceberg_data_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".parquet") else {
        return false;
    };
    let mut parts = stem.split('-');
    let number =
        |s: Option<&str>| s.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    number(parts.next()) && number(parts.next()) && parts.next().is_some()
}

/// The version an Iceberg metadata file's name starts with: a run of at
/// least five digits and a dash (`00003-<uuid>`). A name that is a UUID
/// alone carries none, even when its first group is all digits.
fn iceberg_version(stem: &str) -> Option<u64> {
    let (n, rest) = stem.split_once('-')?;
    (n.len() >= 5 && n.bytes().all(|b| b.is_ascii_digit()) && !rest.is_empty() && !is_uuid(stem))
        .then(|| n.parse().ok())
        .flatten()
}

/// `8-4-4-4-12` hex digits, the way a UUID is written.
fn is_uuid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// An Icechunk object's id: 20 letters and digits of Crockford's base 32.
fn is_icechunk_id(s: &str) -> bool {
    s.len() == 20
        && s.bytes().all(|b| {
            matches!(b, b'0'..=b'9' | b'A'..=b'Z') && !matches!(b, b'I' | b'L' | b'O' | b'U')
        })
}

/// A data file as Delta's writers (and Spark's) name it:
/// `part-<n>-<uuid>[-c000 | .c000][.snappy].parquet`.
fn delta_data_name(name: &str) -> bool {
    name.starts_with("part-") && name.ends_with(".parquet")
}

/// The format part a key names, from its last two path segments. A data
/// file is known by its own name only (`part-…​.parquet`: Delta's;
/// `00000-0-<uuid>.parquet`: Iceberg's), which is a guess the analysis
/// takes beside that table's log; a folder's name (`data/`) says nothing,
/// a Delta, Hudi or Hive table has one too, so any other file is none.
pub fn part_of(key: &str) -> Option<Part> {
    let mut segs = key.rsplit('/');
    let name = segs.next()?;
    let dir = segs.next().unwrap_or("");
    let above = segs.next();
    // an index's files are a folder deeper: _indices/<uuid>/<file>
    if above == Some("_indices") {
        return Some(Part::LanceIndex);
    }
    if above == Some("_refs") && name.ends_with(".json") {
        return match dir {
            "tags" => Some(Part::LanceTag),
            "branches" => Some(Part::LanceBranch),
            _ => None,
        };
    }
    if above == Some("data") && name.ends_with(".blob") {
        return Some(Part::LanceBlob);
    }
    if above == Some("refs")
        && name == "ref.json"
        && (dir.starts_with("branch.") || dir.starts_with("tag."))
    {
        return Some(Part::IcechunkRef);
    }
    if let Some(id) = name
        .strip_prefix("ducklake-")
        .and_then(|n| n.strip_suffix(".parquet"))
    {
        return match id.strip_suffix("-delete") {
            Some(id) if is_uuid(id) => Some(Part::DuckLakeDeletes),
            None if is_uuid(id) => Some(Part::DuckLakeData),
            _ => None,
        };
    }
    // a Delta log's own folders
    if above == Some("_delta_log") {
        return match dir {
            "_sidecars" if name.ends_with(".parquet") => Some(Part::DeltaSidecar),
            "_staged_commits" => name
                .strip_suffix(".json")
                .and_then(|s| s.split_once('.'))
                .and_then(|(n, _)| digits(n, 20))
                .map(Part::DeltaStagedCommit),
            _ => None,
        };
    }
    // deletion vectors and Puffin files, beside a table's data at any depth
    if name.starts_with("deletion_vector_") && name.ends_with(".bin") {
        return Some(Part::DeltaDeletionVector);
    }
    if name.ends_with(".puffin") && dir != "metadata" {
        return Some(Part::IcebergDeletes);
    }
    // Hudi's markers and its auxiliary files, any depth under .hoodie/
    if [".hoodie/.temp/", ".hoodie/.aux/"]
        .iter()
        .any(|d| key.starts_with(d) || key.contains(&format!("/{d}")))
    {
        return Some(Part::HudiMarker);
    }
    if dir == ".hoodie" || (dir == "timeline" && above == Some(".hoodie")) {
        if name == "hoodie.properties" {
            return Some(Part::HudiProperties);
        }
        let metadata = key.contains(".hoodie/metadata/.hoodie/");
        return hudi_instant(name, metadata);
    }
    if let Some(n) = dir.strip_prefix("bucket-")
        && n.parse::<u32>().is_ok()
        && (name.starts_with("data-") || name.starts_with("changelog-"))
    {
        return Some(Part::PaimonData);
    }
    if is_hudi_file(name) {
        return Some(Part::HudiData);
    }
    let stem = |ext: &str| name.strip_suffix(ext);
    match dir {
        "snapshot" => match name {
            "LATEST" | "EARLIEST" => Some(Part::PaimonHint),
            _ => name
                .strip_prefix("snapshot-")
                .and_then(|n| n.parse().ok())
                .map(Part::PaimonSnapshot),
        },
        "schema" => name
            .strip_prefix("schema-")
            .and_then(|n| n.parse().ok())
            .map(Part::PaimonSchema),
        "manifest" if name.starts_with("manifest-") || name.starts_with("index-manifest-") => {
            Some(Part::PaimonManifest)
        }
        "manifest" => stem(".manifest")
            .and_then(|s| digits(s, 20))
            .map(Part::SlateManifest),
        "wal" => stem(".sst").and_then(|s| digits(s, 20)).map(Part::SlateWal),
        "chunks" if is_icechunk_id(name) => Some(Part::IcechunkChunk),
        "manifests" | "snapshots" | "transactions" if is_icechunk_id(name) => {
            Some(Part::IcechunkLog)
        }
        "overwritten" if name.starts_with("repo.") => Some(Part::IcechunkOld),
        "compacted" if name.ends_with(".sst") => Some(Part::SlateSst),
        "compactions" => stem(".compactions")
            .and_then(|s| digits(s, 20))
            .map(Part::SlateCompactions),
        "gc" if name.ends_with(".boundary") => Some(Part::SlateGcBoundary),
        // newer datasets name a version by what is left to u64's end, so the
        // newest lists first; older ones by the version itself
        "_versions" => stem(".manifest").and_then(|s| {
            digits(s, 20)
                .map(|n| u64::MAX - n)
                .or_else(|| s.parse().ok())
                .map(Part::LanceManifest)
        }),
        "_transactions" if name.ends_with(".txn") => Some(Part::LanceTransaction),
        "_deletions" if name.ends_with(".arrow") || name.ends_with(".bin") => {
            Some(Part::LanceDeletion)
        }
        "data" if name.ends_with(".lance") => Some(Part::LanceData),
        "_delta_log" => {
            if let Some(n) = stem(".json").and_then(|s| digits(s, 20)) {
                Some(Part::DeltaCommit(n))
            } else if let Some(n) = stem(".crc").and_then(|s| digits(s, 20)) {
                Some(Part::DeltaChecksum(n))
            } else if name.ends_with(".compacted.json") {
                Some(Part::DeltaCompacted)
            } else if name == "_last_checkpoint" {
                Some(Part::DeltaLastCheckpoint)
            } else if name.contains(".checkpoint") {
                Some(Part::DeltaCheckpoint)
            } else {
                None
            }
        }
        "metadata" => {
            if let Some(s) = stem(".metadata.json") {
                // v3.metadata.json or 00003-<uuid>.metadata.json
                let v = s
                    .strip_prefix('v')
                    .and_then(|n| n.parse().ok())
                    .or_else(|| iceberg_version(s));
                Some(Part::IcebergMetadata(v))
            } else if name == "version-hint.text" {
                Some(Part::IcebergVersionHint)
            } else if name.starts_with("snap-") && name.ends_with(".avro") {
                Some(Part::IcebergManifestList)
            } else if name.ends_with(".avro") {
                Some(Part::IcebergManifest)
            } else if name.ends_with(".puffin") || name.ends_with(".stats") {
                Some(Part::IcebergPuffin)
            } else {
                None
            }
        }
        _ => {
            // data files, by their names: the folder they are in is no evidence
            if delta_data_name(name) {
                Some(Part::DeltaData)
            } else if iceberg_data_name(name) {
                Some(Part::IcebergData)
            } else if name == "repo" {
                Some(Part::IcechunkRepo)
            } else {
                None
            }
        }
    }
}

/// A Hudi instant's file: `<instant>[_<completed>].<action>[.requested|.inflight]`,
/// or 0.x's `<instant>.inflight` for a commit. The instant is a time,
/// 14 digits or more.
fn hudi_instant(name: &str, metadata: bool) -> Option<Part> {
    let mut parts = name.split('.');
    let time = parts.next()?;
    let instant = time.split('_').next()?;
    if instant.len() < 14 || !instant.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let rest: Vec<&str> = parts.collect();
    let (action, state) = match rest.as_slice() {
        ["inflight"] => ("commit", HudiState::Inflight),
        [a] => (*a, HudiState::Completed),
        [a, "requested"] => (*a, HudiState::Requested),
        [a, "inflight"] => (*a, HudiState::Inflight),
        _ => return None,
    };
    const ACTIONS: &[&str] = &[
        "commit",
        "deltacommit",
        "replacecommit",
        "clean",
        "compaction",
        "logcompaction",
        "clustering",
        "rollback",
        "savepoint",
        "restore",
        "indexing",
        "schemacommit",
    ];
    ACTIONS.contains(&action).then(|| Part::HudiInstant {
        instant: instant.to_string(),
        action: action.to_string(),
        state,
        metadata,
    })
}

/// A Hudi file slice's file: a base file `<file id>_<token>_<instant>.parquet`
/// (or .orc, .hfile) or a log file `.<file id>_<instant>.log.<version>_<token>`.
fn is_hudi_file(name: &str) -> bool {
    if name.starts_with('.') && name.contains(".log.") {
        return name[1..].split('_').count() >= 2;
    }
    let Some(stem) = [".parquet", ".orc", ".hfile"]
        .iter()
        .find_map(|e| name.strip_suffix(e))
    else {
        return false;
    };
    let parts: Vec<&str> = stem.split('_').collect();
    parts.len() == 3 && parts[2].len() >= 14 && parts[2].bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lance's branches, tags and blobs, Icechunk's objects and DuckLake's
    /// files, and what only looks like them.
    #[test]
    fn newer_formats_files_are_theirs() {
        let id = "8A2KWFXMSK757XJ3E010";
        let uuid = "01a2cae3-e672-7240-b88a-e4901d37ecd4";
        for (key, want) in [
            ("d.lance/_refs/tags/one.json".into(), Some(Part::LanceTag)),
            (
                "d.lance/_refs/branches/dev.json".into(),
                Some(Part::LanceBranch),
            ),
            (
                "d.lance/tree/dev/_versions/18446744073709551614.manifest".into(),
                Some(Part::LanceManifest(1)),
            ),
            ("d.lance/data/1001/1000.blob".into(), Some(Part::LanceBlob)),
            ("photos/data.blob".into(), None),
            (format!("r/chunks/{id}"), Some(Part::IcechunkChunk)),
            (format!("r/manifests/{id}"), Some(Part::IcechunkLog)),
            (format!("r/snapshots/{id}"), Some(Part::IcechunkLog)),
            (format!("r/snapshots/{}", &id[1..]), None),
            ("r/chunks/not-an-icechunk-id0".into(), None),
            (
                "r/refs/branch.main/ref.json".into(),
                Some(Part::IcechunkRef),
            ),
            ("r/repo".into(), Some(Part::IcechunkRepo)),
            (
                format!("m/t/ducklake-{uuid}.parquet"),
                Some(Part::DuckLakeData),
            ),
            (
                format!("m/t/p=1/ducklake-{uuid}-delete.parquet"),
                Some(Part::DuckLakeDeletes),
            ),
            ("m/t/ducklake-notes.parquet".into(), None),
        ] {
            assert_eq!(part_of(&key), want, "{key}");
        }
        // a file named `repo` is Icechunk's beside its objects only
        assert!(Part::IcechunkRepo.is_guess());
    }

    /// Delta 4's log files beside its commits, and Iceberg's Puffin files:
    /// each counts toward its format, none is a commit to race for.
    #[test]
    fn deltas_and_icebergs_newer_files_are_their_formats() {
        let d = "lake/t/_delta_log/";
        for (key, want) in [
            (
                format!("{d}00000000000000000007.crc"),
                Part::DeltaChecksum(7),
            ),
            (
                format!("{d}00000000000000000004.00000000000000000006.compacted.json"),
                Part::DeltaCompacted,
            ),
            (
                format!("{d}_sidecars/016ae953-37a9-438e-8683-9a9a4a79a395.parquet"),
                Part::DeltaSidecar,
            ),
            (
                format!(
                    "{d}_staged_commits/00000000000000000012.6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.json"
                ),
                Part::DeltaStagedCommit(12),
            ),
            (
                "lake/t/day=1/deletion_vector_6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.bin".into(),
                Part::DeltaDeletionVector,
            ),
            (
                "wh/t/metadata/9b1f0c-stats.puffin".into(),
                Part::IcebergPuffin,
            ),
            ("wh/t/metadata/snap-1.stats".into(), Part::IcebergPuffin),
        ] {
            let got = part_of(&key);
            assert_eq!(got.as_ref(), Some(&want), "{key}");
            assert_eq!(want.is_data(), want == Part::DeltaDeletionVector, "{key}");
        }
        // a v3 table's deletion vectors, beside its data
        let dv = "wh/t/data/x=1/00000-0-6c5e0a1b-deletes.puffin";
        assert_eq!(part_of(dv), Some(Part::IcebergDeletes));
        assert!(may_be_data(dv) && Part::IcebergDeletes.format() == Format::Iceberg);
        assert_eq!(Part::DeltaChecksum(1).format(), Format::Delta);
        assert_eq!(Part::IcebergPuffin.format(), Format::Iceberg);
        // the staged commit is the last a writer puts; the rest are not commits
        assert!(Part::DeltaStagedCommit(1).commits());
        assert!(!Part::DeltaChecksum(1).commits() && !Part::DeltaSidecar.commits());
        // what is not theirs stays unknown
        for key in [
            "lake/t/_delta_log/_staged_commits/notes.json",
            "lake/t/_delta_log/_sidecars/a.json",
            "lake/t/_delta_log/7.crc",
            "lake/t/deletion_vector.bin",
        ] {
            assert_eq!(part_of(key), None, "{key}");
        }
    }

    /// A `data/` folder in a path is no evidence of Iceberg: a Delta table
    /// under one keeps its files, and a file no format names is unknown.
    #[test]
    fn a_data_folder_does_not_make_a_file_icebergs() {
        for key in [
            "lake/data/events/part-00000-6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.c000.snappy.parquet",
            "lake/data/events/day=1/part-00001-6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab-c000.snappy.parquet",
            "events/part-00000-6c5e0a1b.c000.snappy.parquet",
        ] {
            assert_eq!(part_of(key), Some(Part::DeltaData), "{key}");
        }
        for key in [
            "wh/t/data/x=1/00000-0-6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.parquet",
            "wh/t/data/00003-12-6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab-00001.parquet",
        ] {
            assert_eq!(part_of(key), Some(Part::IcebergData), "{key}");
        }
        // Hive's, DuckDB's, anyone's: unknown, not Iceberg's
        for key in [
            "wh/data/x=1/a.parquet",
            "wh/data/data_0.parquet",
            "lake/data/events/day=1/f1.parquet",
        ] {
            assert_eq!(part_of(key), None, "{key}");
            // (still a file a table's log can claim)
            assert!(may_be_data(key), "{key}");
        }
        // Hudi's and Paimon's under a data/ folder are their own
        assert_eq!(
            part_of("lake/data/t/dt=1/3b2a-0_0-21-23_20261112093000123.parquet"),
            Some(Part::HudiData)
        );
        assert_eq!(
            part_of("lake/data/p/dt=1/bucket-0/data-6f1a-0.parquet"),
            Some(Part::PaimonData)
        );
        assert!(!may_be_data("logs/2026/a.json") && !may_be_data("out/a.parquet"));
        assert_eq!(data_of(Format::Delta), Some(Part::DeltaData));
        assert_eq!(data_of(Format::Lance), None);
    }

    /// An Iceberg metadata file's version is the number its name starts
    /// with (`00003-<uuid>`) or `v<n>`; a name that is a UUID alone has
    /// none, even when the UUID's first group is all digits.
    #[test]
    fn an_iceberg_metadata_files_version_is_its_number_not_its_uuid() {
        let v = |name: &str| match part_of(&format!("t/metadata/{name}")) {
            Some(Part::IcebergMetadata(v)) => v,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(
            v("00003-6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.metadata.json"),
            Some(3)
        );
        assert_eq!(
            v("00000123-6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.metadata.json"),
            Some(123)
        );
        assert_eq!(v("v7.metadata.json"), Some(7));
        assert_eq!(
            v("12345678-aaaa-bbbb-cccc-0123456789ab.metadata.json"),
            None
        );
        assert_eq!(
            v("6c5e0a1b-1f2e-4d3c-8b7a-0123456789ab.metadata.json"),
            None
        );
        assert_eq!(v("0003-x.metadata.json"), None);
        assert_eq!(
            crate::fault::commit_slot(Some(
                "t/metadata/12345678-aaaa-bbbb-cccc-0123456789ab.metadata.json"
            )),
            None
        );
    }
}
