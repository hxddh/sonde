//! Whether a read's key came from the answer to a read before it: a pointer
//! followed from object to object (a log's next entry, a linked page, a
//! manifest of a manifest), which nothing can send at once, looks from
//! outside like a loop over a list, which can be. The last few objects read
//! are held in memory as they go by, their beginnings and their ends, and
//! each read's key is looked for in them; a record then says which read
//! named it ([`reqlog::NAMED_HEADER`]: that record's id). Nothing of what an
//! object holds is written anywhere.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

/// The reads held.
const ANSWERS: usize = 8;
/// Beside them, those that named a key and the others of their folders
/// (47.0): the manifests a program reads before the thousand files of them
/// are not let go for those files.
const NAMING: usize = 16;
/// How much of each one's beginning, and of its end.
const HEAD: usize = 64 << 10;
const TAIL: usize = 16 << 10;
/// A key's last part shorter than this is in a body by chance.
const LAST_PART: usize = 8;
/// A key shorter than this is.
const WHOLE: usize = 4;
/// A folder of a key shorter than this names no one thing.
const FOLDER: usize = 16;

/// The words of a key an answer may name it by, the program making the rest
/// (47.0: `{"parent": "8af678e5"}`, then `commits/8af678e5.json`): its last
/// part with no extension, and a folder that is an id (`runs/{uuid}/meta.json`).
/// A day (`2026-12-25`) or a number is in a body by chance.
fn words(key: &str) -> Vec<&str> {
    let id = |w: &str| {
        w.bytes().any(|b| b.is_ascii_digit())
            && w.bytes().filter(u8::is_ascii_alphabetic).count() > 1
    };
    let mut parts = key.rsplit('/').filter(|p| !p.is_empty());
    let stem = parts.next().and_then(|last| {
        let stem = last.split('.').next()?;
        (stem.len() < last.len() && stem.len() >= LAST_PART && id(stem)).then_some(stem)
    });
    stem.into_iter()
        .chain(parts.filter(|p| p.len() >= FOLDER && id(p) && !p.contains('=')))
        .collect()
}

/// Whether `word` is in `body` as a word of its own.
fn says(body: &[u8], word: &memchr::memmem::Finder) -> bool {
    let n = word.needle().len();
    let inside =
        |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    word.find_iter(body)
        .any(|at| !inside(at.checked_sub(1).and_then(|i| body.get(i))) && !inside(body.get(at + n)))
}

/// An object read, or being read.
pub(crate) struct Answer {
    bucket: String,
    key: String,
    /// Its record's, once it is logged.
    id: OnceLock<u64>,
    /// It named a key asked for after it.
    named: AtomicBool,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl Answer {
    fn folder(&self) -> (&str, &str) {
        let end = self.key.rfind('/').map_or(0, |i| i + 1);
        (&self.bucket, &self.key[..end])
    }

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

    /// Whether it names `key`, and whether whole: else by its last part, or
    /// by one of its [`words`].
    fn names(
        &self,
        whole: &memchr::memmem::Finder,
        last: Option<&memchr::memmem::Finder>,
        words: &[memchr::memmem::Finder],
    ) -> Option<bool> {
        let s = self.seen.lock();
        let bodies = [&s.head, &s.tail];
        if bodies.iter().any(|b| whole.find(b).is_some()) {
            return Some(true);
        }
        (bodies.iter())
            .any(|b| {
                last.is_some_and(|l| l.find(b).is_some()) || words.iter().any(|w| says(b, w))
            })
            .then_some(false)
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
            named: AtomicBool::new(false),
            seen: Mutex::default(),
        });
        let mut all = self.0.lock();
        let naming: Vec<bool> = {
            let named = all.iter().filter(|a| a.named.load(Relaxed));
            let folders: Vec<_> = named.map(|a| a.folder()).collect();
            all.iter()
                .map(|a| folders.contains(&a.folder()))
                .collect()
        };
        for (of, most) in [(true, NAMING), (false, ANSWERS)] {
            if naming.iter().filter(|n| **n == of).count() >= most
                && let Some(oldest) = naming.iter().position(|n| *n == of)
            {
                all.remove(oldest);
                break;
            }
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
        let words: Vec<_> = words(key)
            .into_iter()
            .map(memchr::memmem::Finder::new)
            .collect();
        // (`a/part-0.csv` in one and `b/part-0.csv` in the next: the one
        // that says the key whole, before one that says its last part)
        let mut partly = None;
        let whole = held.into_iter().find(|a| {
            let by = a.names(&whole, last.as_ref(), &words);
            if by == Some(false) && partly.is_none() {
                partly = Some(a.clone());
            }
            by == Some(true)
        });
        let named = whole.or(partly)?;
        named.named.store(true, Relaxed);
        Some(named)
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
    fn a_key_made_of_an_id_an_answer_held_is_named_by_it() {
        let all = Answers::default();
        let one = all.begin("b", "commits/69dfc13c74.json");
        one.feed(
            br#"{"parent": "8af678e59cda", "day": "2026-12-25", "run": "0f8e1c22-55aa-4b7e"}"#,
        );
        one.logged(3);
        let by = |k: &str| all.naming("b", k).and_then(|a| a.id());
        assert_eq!(by("commits/8af678e59cda.json"), Some(3));
        assert_eq!(by("runs/0f8e1c22-55aa-4b7e/meta.json"), Some(3));
        // a piece of a longer word, a day, and what it does not say
        assert_eq!(by("commits/8af678e59c.json"), None);
        assert_eq!(by("days/2026-12-25.csv"), None);
        assert_eq!(by("commits/77aa12bc90de.json"), None);
        assert_eq!(by("runs/0f8e1c22-55aa/meta.json"), None);
    }

    /// 47.0: three manifests read, then the forty files of each.
    #[test]
    fn what_names_keys_is_not_let_go_for_them() {
        let all = Answers::default();
        for m in 0..3 {
            let a = all.begin("b", &format!("manifests/{m}.json"));
            for n in 0..40 {
                a.feed(format!("data/{m}/part-{n:05}.bin\n").as_bytes());
            }
            a.logged(m);
        }
        for m in 0..3 {
            for n in 0..40 {
                let key = format!("data/{m}/part-{n:05}.bin");
                let by = all.naming("b", &key).and_then(|a| a.id());
                assert_eq!(by, Some(m), "{key}");
                all.begin("b", &key).feed(b"rows");
            }
        }
        for n in 0..100 {
            all.begin("b", &format!("manifests/more-{n}.json"));
        }
        assert!(all.0.lock().len() <= ANSWERS + NAMING);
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
        assert!(all.naming("b", "head/key-1").is_some(), "it named a key");
        for n in 0..NAMING {
            all.begin("b", &format!("big-{n}"));
        }
        assert!(all.naming("b", "head/key-1").is_none());
    }
}
