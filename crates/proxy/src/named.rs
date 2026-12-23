//! Whether a read's key came from the answer to a read before it: a pointer
//! followed from object to object (a log's next entry, a linked page, a
//! manifest of a manifest), which nothing can send at once, looks from
//! outside like a loop over a list, which can be. The last few objects read
//! are held in memory as they go by, their beginnings and their ends, and
//! each read's key is looked for in them; a record then says which read
//! named it ([`reqlog::NAMED_HEADER`]: that record's id). Nothing of what an
//! object holds is written anywhere.

use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

/// The reads held.
const ANSWERS: usize = 8;
/// How much of each one's beginning, and of its end.
const HEAD: usize = 64 << 10;
const TAIL: usize = 16 << 10;
/// A key's last part shorter than this is in a body by chance.
const LAST_PART: usize = 8;
/// A key shorter than this is.
const WHOLE: usize = 4;

/// An object read, or being read.
pub(crate) struct Answer {
    bucket: String,
    key: String,
    /// Its record's, once it is logged.
    id: OnceLock<u64>,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl Answer {
    /// Its next piece, before it goes to the program.
    pub(crate) fn feed(&self, piece: &[u8]) {
        let mut s = self.seen.lock();
        let first = piece.len().min(HEAD - s.head.len());
        s.head.extend_from_slice(&piece[..first]);
        let rest = &piece[first..];
        let last = &rest[rest.len().saturating_sub(TAIL)..];
        if s.tail.len() + last.len() > 2 * TAIL {
            let over = s.tail.len() - TAIL.saturating_sub(last.len()).min(s.tail.len());
            s.tail.drain(..over);
        }
        s.tail.extend_from_slice(last);
    }

    pub(crate) fn logged(&self, id: u64) {
        let _ = self.id.set(id);
    }

    pub(crate) fn id(&self) -> Option<u64> {
        self.id.get().copied()
    }

    /// Whether it names `key`: whole, or by its last part.
    fn names(&self, whole: &memchr::memmem::Finder, last: Option<&memchr::memmem::Finder>) -> bool {
        let s = self.seen.lock();
        [&s.head, &s.tail]
            .into_iter()
            .any(|body| whole.find(body).is_some() || last.is_some_and(|l| l.find(body).is_some()))
    }
}

/// The objects read last.
#[derive(Default)]
pub(crate) struct Answers(Mutex<VecDeque<Arc<Answer>>>);

impl Answers {
    /// An object begins to be read.
    pub(crate) fn begin(&self, bucket: &str, key: &str) -> Arc<Answer> {
        let a = Arc::new(Answer {
            bucket: bucket.into(),
            key: key.into(),
            id: OnceLock::new(),
            seen: Mutex::default(),
        });
        let mut all = self.0.lock();
        if all.len() == ANSWERS {
            all.pop_front();
        }
        all.push_back(a.clone());
        a
    }

    /// The first of the objects held that names `key`: what named it later
    /// too said nothing new.
    pub(crate) fn naming(&self, bucket: &str, key: &str) -> Option<Arc<Answer>> {
        if key.len() < WHOLE {
            return None;
        }
        // (searched outside the lock)
        let held: Vec<Arc<Answer>> = self.0.lock().iter().cloned().collect();
        // read before, by the same key: known already
        if held.is_empty() || held.iter().any(|a| a.key == key && a.bucket == bucket) {
            return None;
        }
        let whole = memchr::memmem::Finder::new(key);
        let last = key
            .rsplit('/')
            .find(|p| !p.is_empty())
            .filter(|p| p.len() >= LAST_PART)
            .map(memchr::memmem::Finder::new);
        held.into_iter().find(|a| a.names(&whole, last.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_found_in_the_first_object_that_names_it() {
        let all = Answers::default();
        assert!(all.naming("b", "log/000001").is_none());
        let manifest = all.begin("b", "manifest");
        manifest.feed(b"[\"log/0000");
        manifest.feed(b"01\", \"log/000002\"]");
        manifest.logged(7);
        let one = all.begin("b", "log/000001");
        one.feed(b"next: log/000002, then log/000003");
        one.logged(8);
        let by = |k: &str| all.naming("b", k).and_then(|a| a.id());
        assert_eq!(by("log/000002"), Some(7), "known before the last answer");
        assert_eq!(by("log/000003"), Some(8));
        assert_eq!(by("log/000004"), None);
        // the same object again needs no answer to be named
        assert_eq!(by("log/000001"), None);
        // by its last part, where that is long enough to be no chance
        one.feed(b" part-0009.parquet x7 ");
        assert_eq!(by("elsewhere/part-0009.parquet"), Some(8));
        assert_eq!(by("elsewhere/x7"), None);
    }

    #[test]
    fn a_large_object_is_held_by_its_ends_and_the_oldest_are_let_go() {
        let all = Answers::default();
        let big = all.begin("b", "big");
        big.feed(b"head/key-1 ");
        for _ in 0..100 {
            big.feed(&[b'.'; 10_000]);
        }
        big.feed(b" tail/key-2");
        {
            let s = big.seen.lock();
            assert!(s.head.len() == HEAD && s.tail.len() <= 2 * TAIL);
        }
        assert!(all.naming("b", "head/key-1").is_some());
        assert!(all.naming("b", "tail/key-2").is_some());
        big.feed(&vec![b'.'; 1 << 20]);
        assert!(all.naming("b", "tail/key-2").is_none());
        for n in 0..ANSWERS {
            all.begin("b", &format!("other/{n}"));
        }
        assert!(all.naming("b", "head/key-1").is_none());
    }
}
