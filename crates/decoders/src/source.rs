//! Where a layout's objects come from: an object store (sonde-core's S3
//! source), a local directory, or memory.

use std::collections::BTreeMap;
use std::path::PathBuf;

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectMeta {
    pub key: String,
    pub size: u64,
    pub last_modified: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[error("{0}")]
pub struct SourceError(pub String);

/// The objects under a prefix, sorted by key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub objects: Vec<ObjectMeta>,
    /// The listing stopped before its end (a source's cap): what is not in
    /// it may still exist.
    pub cut: bool,
}

impl From<Vec<ObjectMeta>> for Listing {
    fn from(objects: Vec<ObjectMeta>) -> Self {
        Listing {
            objects,
            cut: false,
        }
    }
}

/// Read-only access to objects. Decoders never write.
#[async_trait]
pub trait Source: Send + Sync {
    /// Every object under `prefix` (recursively), sorted by key.
    async fn list(&self, prefix: &str) -> Result<Listing, SourceError>;
    /// The object's bytes; `range` is `(start, end_inclusive)`.
    async fn get(&self, key: &str, range: Option<(u64, u64)>) -> Result<Bytes, SourceError>;
}

/// Objects in memory (tests).
#[derive(Debug, Default, Clone)]
pub struct MemSource {
    pub objects: BTreeMap<String, (Bytes, Option<DateTime<Utc>>)>,
}

impl MemSource {
    pub fn put(&mut self, key: &str, data: impl Into<Bytes>, t: Option<DateTime<Utc>>) {
        self.objects.insert(key.into(), (data.into(), t));
    }
}

fn slice(b: &Bytes, range: Option<(u64, u64)>) -> Bytes {
    match range {
        None => b.clone(),
        Some((s, e)) => {
            let s = (s as usize).min(b.len());
            let e = (e as usize).saturating_add(1).min(b.len());
            b.slice(s..e.max(s))
        }
    }
}

#[async_trait]
impl Source for MemSource {
    async fn list(&self, prefix: &str) -> Result<Listing, SourceError> {
        Ok(self
            .objects
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, (b, t))| ObjectMeta {
                key: k.clone(),
                size: b.len() as u64,
                last_modified: *t,
            })
            .collect::<Vec<_>>()
            .into())
    }
    async fn get(&self, key: &str, range: Option<(u64, u64)>) -> Result<Bytes, SourceError> {
        self.objects
            .get(key)
            .map(|(b, _)| slice(b, range))
            .ok_or_else(|| SourceError(format!("no object {key}")))
    }
}

/// A local directory as a bucket: keys are paths relative to it, `/`-separated.
#[derive(Debug, Clone)]
pub struct DirSource {
    pub root: PathBuf,
}

impl DirSource {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        DirSource { root: root.into() }
    }
}

/// The files under `dir`, as keys under `base`. A link is followed, as a
/// table's folder may link to another disk, but never into a folder it is
/// already inside (`above`, by where each is): a link to a folder above it
/// (`a -> .`) would walk it again forty deep, two of them 2^40 times. Two
/// links to one folder elsewhere are each listed. A file is listed with the
/// size of what it is, as reading it reads that.
fn walk(
    dir: &std::path::Path,
    base: &std::path::Path,
    above: &mut Vec<PathBuf>,
    left: &mut usize,
    out: &mut Vec<ObjectMeta>,
) -> bool {
    // folders and files a listing walks at most ([`DIR_MOST`]): links two
    // to a folder, each to the next, would walk it 2^depth times. False
    // when something was left unwalked for it.
    if *left == 0 {
        return false;
    }
    *left -= 1;
    // a folder that cannot be read (too deep in links, not ours to read)
    // is left unwalked: the listing is cut, and claims nothing past it
    let Ok(here) = dir.canonicalize() else {
        return false;
    };
    if above.contains(&here) {
        return true;
    }
    above.push(here);
    let whole = walk_in(dir, base, above, left, out);
    above.pop();
    whole
}

fn walk_in(
    dir: &std::path::Path,
    base: &std::path::Path,
    above: &mut Vec<PathBuf>,
    left: &mut usize,
    out: &mut Vec<ObjectMeta>,
) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for e in rd.flatten() {
        if *left == 0 {
            return false;
        }
        let p = e.path();
        if p.is_dir() {
            if !walk(&p, base, above, left, out) {
                return false;
            }
        } else {
            // what cannot be told a file or a folder (past the system's
            // links in a path: macOS stops at 32, a `/var` in each link's
            // target among them) is left unwalked; a link to nothing is
            // nothing
            let m = match std::fs::metadata(&p) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return false,
            };
            *left -= 1;
            let key = p
                .strip_prefix(base)
                .unwrap_or(&p)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/");
            out.push(ObjectMeta {
                key,
                size: m.len(),
                last_modified: m.modified().ok().map(DateTime::<Utc>::from),
            });
        }
    }
    true
}

/// The most folders and objects a folder's listing walks, as a bucket's
/// listing holds at most (sonde-core's `DEFAULT_MAX_OBJECTS`): past it the
/// listing is cut.
const DIR_MOST: usize = 200_000;

/// Whether `key` names a file under the folder: relative, with no `..`, no
/// root and no drive (`/etc/passwd` or `C:/x` would leave it).
fn inside(key: &str) -> bool {
    use std::path::Component;
    let drive = key.split(['/', '\\']).next().is_some_and(|first| {
        first.len() == 2 && first.ends_with(':') && first.as_bytes()[0].is_ascii_alphabetic()
    });
    !drive
        && !key.split(['/', '\\']).any(|c| c == "..")
        && std::path::Path::new(key)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

#[async_trait]
impl Source for DirSource {
    async fn list(&self, prefix: &str) -> Result<Listing, SourceError> {
        let mut out = vec![];
        let mut left = DIR_MOST;
        // cut only when something was left unwalked
        let cut = !walk(
            &self.root,
            &self.root,
            &mut Default::default(),
            &mut left,
            &mut out,
        );
        out.retain(|o| o.key.starts_with(prefix));
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(Listing { objects: out, cut })
    }
    async fn get(&self, key: &str, range: Option<(u64, u64)>) -> Result<Bytes, SourceError> {
        use std::io::{Read, Seek, SeekFrom};
        if !inside(key) {
            return Err(SourceError(format!("{key}: not a path inside the folder")));
        }
        let path = self.root.join(key);
        let mut f = std::fs::File::open(&path).map_err(|e| SourceError(format!("{key}: {e}")))?;
        let meta = f
            .metadata()
            .map_err(|e| SourceError(format!("{key}: {e}")))?;
        if !meta.is_file() {
            return Err(SourceError(format!("{key}: not a regular file")));
        }
        let Some((from, to)) = range else {
            let mut b = Vec::new();
            f.read_to_end(&mut b)
                .map_err(|e| SourceError(format!("{key}: {e}")))?;
            return Ok(Bytes::from(b));
        };
        if from > to || from >= meta.len() {
            return Ok(Bytes::new());
        }
        let want = to.min(meta.len() - 1) - from + 1;
        f.seek(SeekFrom::Start(from))
            .map_err(|e| SourceError(format!("{key}: {e}")))?;
        let mut b = Vec::with_capacity(want.min(1 << 20) as usize);
        f.take(want)
            .read_to_end(&mut b)
            .map_err(|e| SourceError(format!("{key}: {e}")))?;
        Ok(Bytes::from(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link to a folder above walks it once (34.4.0: `f`, `a/f`, `a/a/f`,
    /// … forty deep); links to a folder elsewhere are each walked.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_loop_is_walked_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("t");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("f"), b"f").unwrap();
        std::os::unix::fs::symlink(".", root.join("a")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("b")).unwrap();
        let other = dir.path().join("disk");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("d"), b"dd").unwrap();
        std::os::unix::fs::symlink(&other, root.join("data")).unwrap();
        std::os::unix::fs::symlink(&other, root.join("old")).unwrap();
        let keys: Vec<(String, u64)> = DirSource::new(&root)
            .list("")
            .await
            .unwrap()
            .objects
            .into_iter()
            .map(|o| (o.key, o.size))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("data/d".to_string(), 2),
                ("f".to_string(), 1),
                ("old/d".to_string(), 2)
            ]
        );
    }

    /// Folders that link twice to the next, each elsewhere, are walked no
    /// further than a listing may hold, and the listing says it was cut
    /// (34.4.1 walked them 2^depth times).
    #[cfg(unix)]
    #[tokio::test]
    async fn links_that_double_at_each_folder_are_walked_to_a_cut() {
        let dir = tempfile::tempdir().unwrap();
        let depth = 40;
        for d in 0..depth {
            let here = dir.path().join(format!("d{d}"));
            std::fs::create_dir(&here).unwrap();
            std::fs::write(here.join("f"), b"f").unwrap();
        }
        for d in 0..depth - 1 {
            let next = dir.path().join(format!("d{}", d + 1));
            let here = dir.path().join(format!("d{d}"));
            std::os::unix::fs::symlink(&next, here.join("a")).unwrap();
            std::os::unix::fs::symlink(&next, here.join("b")).unwrap();
        }
        let l = DirSource::new(dir.path().join("d0"))
            .list("")
            .await
            .unwrap();
        assert!(l.cut);
        assert!(l.objects.len() <= DIR_MOST);
    }

    /// A chain of links deeper than the system resolves in a path (Linux
    /// 40, macOS fewer) is walked as far as it reads, and said cut: what
    /// lies past it is not read (34.5.0's first cut on macOS read it as a
    /// whole listing).
    #[cfg(unix)]
    #[tokio::test]
    async fn links_deeper_than_the_system_resolves_cut_the_listing() {
        let dir = tempfile::tempdir().unwrap();
        let depth = 60;
        for d in 0..depth {
            let here = dir.path().join(format!("d{d}"));
            std::fs::create_dir(&here).unwrap();
            std::fs::write(here.join("f"), b"f").unwrap();
        }
        for d in 0..depth - 1 {
            let next = dir.path().join(format!("d{}", d + 1));
            std::os::unix::fs::symlink(&next, dir.path().join(format!("d{d}")).join("a")).unwrap();
        }
        let l = DirSource::new(dir.path().join("d0"))
            .list("")
            .await
            .unwrap();
        assert!(l.cut, "{} objects", l.objects.len());
        assert!(l.objects.len() < depth, "{}", l.objects.len());
    }

    #[test]
    fn a_range_to_the_end_of_any_address_is_the_rest() {
        let b = Bytes::from_static(b"abc");
        assert_eq!(slice(&b, Some((1, u64::MAX))), Bytes::from_static(b"bc"));
    }

    #[tokio::test]
    async fn a_folder_gives_nothing_outside_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("in")).unwrap();
        std::fs::write(dir.path().join("in/x"), b"x").unwrap();
        std::fs::write(dir.path().join("secret"), b"s").unwrap();
        let src = DirSource::new(dir.path().join("in"));
        assert_eq!(src.get("x", None).await.unwrap(), Bytes::from("x"));
        let outside = dir.path().join("secret").display().to_string();
        for key in [
            outside.as_str(),
            "../secret",
            "a/../../secret",
            "C:/secret",
            "c:\\x",
        ] {
            assert!(src.get(key, None).await.is_err(), "{key}");
        }
    }

    #[tokio::test]
    async fn dir_source_reads_ranges_without_reading_whole_file_and_rejects_dirs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("data.bin"), b"0123456789abcdef").unwrap();
        std::fs::create_dir(dir.path().join("subdir")).unwrap();
        let src = DirSource::new(dir.path());
        assert_eq!(
            src.get("data.bin", Some((4, 9))).await.unwrap(),
            Bytes::from_static(b"456789")
        );
        assert_eq!(
            src.get("data.bin", Some((12, u64::MAX))).await.unwrap(),
            Bytes::from_static(b"cdef")
        );
        assert_eq!(
            src.get("data.bin", Some((100, 200))).await.unwrap(),
            Bytes::new()
        );
        assert!(src.get("subdir", None).await.is_err());
    }
}
