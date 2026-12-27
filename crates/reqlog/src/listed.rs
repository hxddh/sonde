//! What a listing named: each object's key, when the store says it was
//! last written, and its size. A listing's body is not kept, and what it
//! told of is what a program goes by; so a run keeps each object the first
//! time a listing names it (again when it was written since), and a folder
//! listed a hundred times costs what it holds, not a hundred times that.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::hash::{BuildHasher, RandomState};

use crate::Header;

/// The response header of a listing: the objects it named that no listing
/// of the run had named before, as they were ([`Named`]), a line each:
/// `seconds size key`.
pub const LISTED_HEADER: &str = "x-sonde-listed";
/// The response header of a listing that named more than a run keeps
/// ([`MOST`]): how many of its objects are not told.
pub const UNLISTED_HEADER: &str = "x-sonde-unlisted";

/// The most objects a run keeps of its listings: about 7 MB of names.
pub const MOST: usize = 100_000;
/// The most one entry of a listing is read for (a key is 1,024 bytes at
/// most, each written as six or nine by an escape).
const ENTRY: usize = 32 << 10;

/// An object as a listing named it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Named {
    pub key: String,
    /// When it was last written, by the store's clock, in seconds since the
    /// epoch; 0 where it does not say.
    pub at: i64,
    pub size: u64,
}

/// Reads a listing's objects as its body goes past.
#[derive(Debug, Default)]
pub struct NameScan {
    url: bool,
    tail: Vec<u8>,
    named: Vec<Named>,
}

const OPEN: &[u8] = b"<Contents>";
const CLOSE: &[u8] = b"</Contents>";

fn find(of: &[u8], what: &[u8]) -> Option<usize> {
    of.windows(what.len()).position(|w| w == what)
}

fn between<'a>(of: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = of.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0)
}

impl NameScan {
    /// `url`: the program asked for keys percent-encoded (`encoding-type`).
    pub fn new(url: bool) -> NameScan {
        NameScan {
            url,
            ..NameScan::default()
        }
    }

    pub fn feed(&mut self, piece: &[u8]) {
        self.tail.extend_from_slice(piece);
        let mut from = 0;
        while let Some(open) = find(&self.tail[from..], OPEN) {
            let start = from + open;
            let Some(len) = find(&self.tail[start..], CLOSE) else {
                from = start;
                break;
            };
            let entry = String::from_utf8_lossy(&self.tail[start + OPEN.len()..start + len]);
            if let Some(n) = self.read(&entry) {
                self.named.push(n);
            }
            from = start + len + CLOSE.len();
        }
        self.tail.drain(..from);
        // (an entry that never ends is no entry; else a tag may be cut here)
        if !self.tail.starts_with(OPEN) || self.tail.len() > ENTRY {
            let keep = self.tail.len().saturating_sub(OPEN.len() - 1);
            self.tail.drain(..keep);
        }
    }

    fn read(&self, entry: &str) -> Option<Named> {
        let raw = between(entry, "Key")?;
        let mut key = quick_xml::escape::unescape(raw)
            .map_or_else(|_| raw.to_string(), std::borrow::Cow::into_owned);
        if self.url {
            // (a space is a `+` there, as in a form)
            key = percent_encoding::percent_decode_str(&key.replace('+', " "))
                .decode_utf8_lossy()
                .into_owned();
        }
        let at = between(entry, "LastModified")
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t.trim()).ok())
            .map_or(0, |t| t.timestamp());
        let size = between(entry, "Size").and_then(|n| n.trim().parse().ok());
        Some(Named {
            key,
            at,
            size: size.unwrap_or(0),
        })
    }

    pub fn finish(self) -> Vec<Named> {
        self.named
    }
}

/// The objects a run's listings have named so far, each by its hash.
#[derive(Default)]
pub struct Told {
    by: RandomState,
    seen: HashSet<u64>,
}

impl Told {
    /// What a listing of `bucket` says that none had said: its headers.
    pub fn headers(&mut self, bucket: &str, named: &[Named]) -> Vec<Header> {
        let mut said = String::new();
        let mut left = 0usize;
        for n in named {
            let hash = self.by.hash_one((bucket, n));
            if self.seen.contains(&hash) {
                continue;
            }
            if self.seen.len() >= MOST {
                left += 1;
                continue;
            }
            self.seen.insert(hash);
            // (a key may hold a line's end: written as it is in a URL)
            let key = if n.key.contains(['\n', '%']) {
                n.key.replace('%', "%25").replace('\n', "%0A").into()
            } else {
                std::borrow::Cow::Borrowed(n.key.as_str())
            };
            let _ = writeln!(said, "{} {} {key}", n.at, n.size);
        }
        let mut out = Vec::new();
        if !said.is_empty() {
            out.push(Header::new(LISTED_HEADER, said));
        }
        if left > 0 {
            out.push(Header::new(UNLISTED_HEADER, left.to_string()));
        }
        out
    }
}

/// The objects a [`LISTED_HEADER`] says: key, seconds, size.
pub fn named(value: &str) -> impl Iterator<Item = (std::borrow::Cow<'_, str>, i64, u64)> {
    value.lines().filter_map(|l| {
        let mut parts = l.splitn(3, ' ');
        let at = parts.next()?.parse().ok()?;
        let size = parts.next()?.parse().ok()?;
        let key = parts.next()?;
        let key = if key.contains('%') {
            key.replace("%0A", "\n").replace("%25", "%").into()
        } else {
            key.into()
        };
        Some((key, at, size))
    })
}

/// A [`LISTED_HEADER`]'s value with each key as `f` has it.
pub fn renamed(value: &str, f: &dyn Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(value.len());
    for (k, at, size) in named(value) {
        let _ = writeln!(out, "{at} {size} {}", f(&k));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "<?xml version=\"1.0\"?><ListBucketResult><Name>b</Name><KeyCount>3</KeyCount>\
        <Contents><Key>in/a%26b.json</Key><LastModified>2026-12-27T01:31:44.000Z</LastModified><ETag>&quot;x&quot;</ETag><Size>38</Size></Contents>\
        <Contents><Key>in/c+d.json</Key><LastModified>2026-12-27T01:31:45Z</LastModified><Size>0</Size></Contents>\
        <Contents><Key>in/e&amp;f</Key></Contents></ListBucketResult>";

    fn scan(url: bool, piece: usize) -> Vec<Named> {
        let mut s = NameScan::new(url);
        for p in BODY.as_bytes().chunks(piece) {
            s.feed(p);
        }
        s.finish()
    }

    /// Whatever pieces a body comes in, its objects are the same.
    #[test]
    fn a_listing_s_objects_are_read_as_it_goes_past() {
        let whole = scan(true, BODY.len());
        assert_eq!(
            whole.iter().map(|n| n.key.as_str()).collect::<Vec<_>>(),
            ["in/a&b.json", "in/c d.json", "in/e&f"]
        );
        assert_eq!((whole[0].at, whole[0].size), (1_798_335_104, 38));
        assert_eq!((whole[2].at, whole[2].size), (0, 0));
        for piece in 1..80 {
            assert_eq!(scan(true, piece), whole, "{piece}");
        }
        assert_eq!(scan(false, 7)[0].key, "in/a%26b.json");
    }

    /// Each object once, again when it was written since; and no more than
    /// a run keeps, the rest counted.
    #[test]
    fn an_object_is_told_the_first_time_it_is_named() {
        let mut told = Told::default();
        let n = |k: &str, at| Named {
            key: k.into(),
            at,
            size: 5,
        };
        let first = told.headers("b", &[n("a", 1), n("50%\nx", 2)]);
        assert_eq!(first.len(), 1);
        let back: Vec<_> = named(first[0].value.as_str()).collect();
        assert_eq!(back, [("a".into(), 1, 5), ("50%\nx".into(), 2, 5)]);
        let next = told.headers("b", &[n("a", 1), n("50%\nx", 3)]);
        assert_eq!(named(next[0].value.as_str()).count(), 1);
        assert_eq!(told.headers("b", &[n("a", 1)]), []);
        assert_eq!(told.headers("other", &[n("a", 1)]).len(), 1);
        let many: Vec<Named> = (0..MOST as i64).map(|i| n("k", i)).collect();
        let cut = told.headers("c", &many);
        assert_eq!(
            (cut[1].name.as_str(), cut[1].value.as_str()),
            (UNLISTED_HEADER, "4")
        );
    }

    /// An entry that never ends is let go of.
    #[test]
    fn a_body_that_never_ends_holds_no_memory() {
        let mut s = NameScan::new(false);
        s.feed(b"<Contents><Key>");
        for _ in 0..100 {
            s.feed(&[b'a'; 4096]);
        }
        assert!(s.tail.len() < 2 * ENTRY && s.named.is_empty());
    }
}
