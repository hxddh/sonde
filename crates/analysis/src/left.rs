//! What a run leaves in the store, read from its requests: the objects that
//! stand when it ends, and how two runs differ in them.
//!
//! Each key is followed to its last change the store made (a write, a copy
//! onto it, a completed upload; a delete takes it away), so a write sent
//! twice under a fault leaves what it leaves sent once. Keys are then read
//! without what changes from one run of a program to the next
//! ([`crate::profile::stable`]: a UUID, a date, a number) and counted: two
//! runs of a table writer leave the same objects though no key of one is a
//! key of the other.
//!
//! What it says is which objects stand, never what is in them: a size and an
//! ETag differ from run to run in programs that did the same (a table's
//! metadata by a few bytes, a file of generated rows by thousands), so a
//! wrong byte written to the right key is not seen here.

use std::collections::BTreeMap;

use reqlog::Record;

/// The objects a run leaves, each key read as [`crate::profile::stable`]
/// reads it and counted by bucket.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    objects: BTreeMap<(String, String), usize>,
    /// Objects the run took away that it had not written: they stood before
    /// it, and a run that leaves them is one that leaves more.
    removed: BTreeMap<(String, String), usize>,
    /// The bytes it sent to write them (parts too; a copy's are the store's).
    sent: u64,
    /// A delete of several keys whose document the run did not keep whole:
    /// what it took away is not known, and the run is compared with none.
    unknown: bool,
}

/// How what one run leaves differs from what another does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// Objects the other run leaves and this one does not, and one of them.
    pub missing: usize,
    pub a_missing: Option<String>,
    /// Objects this run leaves and the other does not, and one of them.
    pub extra: usize,
    pub an_extra: Option<String>,
    /// Of the missing, those of a kind this run leaves none of (the other
    /// run's `out/part-{n}.json`, where this one wrote no such key at all),
    /// and one of them: an output never written, not one more or fewer of
    /// many.
    pub absent: usize,
    pub an_absent: Option<String>,
    /// Of the absent, those with one of the same make in their place, whose
    /// name only chance tells apart ([`crate::profile::alike_by_chance`]):
    /// the program may name what it writes anew each run, and whether they
    /// are the same is not known.
    pub renamed: usize,
    /// Objects missing and nothing in their place: none extra, and those
    /// left no larger for it (100 files written as 3 are 30 times the size;
    /// 100 written as 75 of the same size are 25 not written).
    pub lost: bool,
}

/// Whether the store made what `r` asked: its own 2xx, or the 2xx it gave
/// a request whose answer a fault lost (the program was told it failed; the
/// object is there all the same). Not a 2xx whose body said it failed (a
/// completion's `<Error>`: no object).
pub fn made(r: &Record) -> bool {
    let ok = |s: u16| (200..300).contains(&s);
    if crate::trial::faulted(r) {
        crate::trial::store_status(r).is_some_and(ok)
    } else {
        r.status.is_some_and(ok) && !r.is_error_in_2xx()
    }
}

/// What `records` leave. `names`: the names of the runs it is held against
/// (a trial's scenario and `clean`; none for runs that are no trial's),
/// each read as one word wherever a key holds it ([`trial_names`]). The
/// same names for both runs: a program puts its run's name where it likes
/// (`t{trial}/x` is `tclean/x` in one run and `tslowdown/x` in the other),
/// and a word of its own that holds one (`errors/x` under the scenario
/// `error`) reads the same in both.
pub fn left<'a>(records: impl IntoIterator<Item = &'a Record>, names: &[&str]) -> Left {
    left_where(records, names, made)
}

/// [`left`], with `made` saying which requests left their mark: the store's
/// own word ([`made`]), or more (a write a trial answered in the store's
/// place, which the program was right to take as there).
pub fn left_where<'a>(
    records: impl IntoIterator<Item = &'a Record>,
    names: &[&str],
    made: impl Fn(&Record) -> bool,
) -> Left {
    let mut in_time: Vec<&Record> = records.into_iter().collect();
    in_time.sort_by_key(|r| (r.time, r.id));
    let read = |key: &str| crate::profile::stable_name(&trial_names(key, names));
    // Each key the run changed, by a hash of its name (a run of a million
    // writes keeps sixteen bytes a key, not the keys): how it reads
    // ([`crate::profile::stable`], kept once per reading), whether it
    // stands, and whether its first change was a delete (it stood before).
    struct Key {
        reads: u32,
        stands: bool,
        before: bool,
    }
    let mut keys: std::collections::HashMap<u64, Key> = Default::default();
    let mut readings: Vec<(String, String)> = Vec::new();
    let mut numbered: std::collections::HashMap<(String, String), u32> = Default::default();
    let mut change = |bucket: &str, key: &str, stands: bool| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (bucket, key).hash(&mut h);
        keys.entry(h.finish())
            .and_modify(|k| k.stands = stands)
            .or_insert_with(|| {
                let reading = (bucket.to_string(), read(key));
                let reads = *numbered.entry(reading.clone()).or_insert_with(|| {
                    readings.push(reading);
                    readings.len() as u32 - 1
                });
                Key {
                    reads,
                    stands,
                    before: !stands,
                }
            });
    };
    let mut unknown = false;
    let mut sent = 0u64;
    for r in in_time {
        if !made(r) {
            continue;
        }
        if matches!(r.kind.as_str(), "PutObject" | "UploadPart") {
            sent += r.request_bytes.get().unwrap_or(0);
        }
        let Some(bucket) = r.bucket.as_ref().map(|b| b.as_str()) else {
            continue;
        };
        match (r.kind.as_str(), r.key.as_deref()) {
            ("PutObject" | "CopyObject" | "CompleteMultipartUpload", Some(key)) => {
                change(bucket, key, true);
            }
            ("RenameObject", Some(key)) => {
                // the object by its new name, and none by its old one
                if let Some((from_bucket, from)) = crate::stored::rename_source(r) {
                    change(&from_bucket, &from, false);
                }
                change(bucket, key, true);
            }
            // a delete that names a version takes that version away, not
            // the key: what stands under it is not known from the requests
            // (another version, or none), and it is taken to stand
            ("DeleteObject", Some(key)) if !r.query().iter().any(|(k, _)| k == "versionId") => {
                change(bucket, key, false)
            }
            // (a key its answer named among its errors stands: not deleted;
            // more errors than it named, and which stand is not known)
            ("DeleteObjects", _) => {
                let rare = r.rare();
                let failed = r.not_deleted();
                match rare.request_body.as_deref() {
                    Some(doc) if !rare.request_body_truncated && !failed.unnamed => {
                        for (key, version) in reqlog::deleted_objects(doc) {
                            if version.is_none() && !failed.stands(&key) {
                                change(bucket, &key, false);
                            }
                        }
                    }
                    _ => unknown = true,
                }
            }
            _ => {}
        }
    }
    let mut objects: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut removed: BTreeMap<(String, String), usize> = BTreeMap::new();
    for k in keys.values() {
        let reading = &readings[k.reads as usize];
        if k.stands {
            *objects.entry(reading.clone()).or_default() += 1;
        } else if k.before {
            *removed.entry(reading.clone()).or_default() += 1;
        }
    }
    Left {
        objects,
        removed,
        sent,
        unknown,
    }
}

/// `key` with each of `names` in it read as `{trial}`: wherever it stands,
/// in any case, its words joined by `-`, `_` or nothing (a program that
/// names its output after `lost-answer` may write `lost_answer`,
/// `LostAnswer` or `lostanswer`). Read once from the left, the longest name
/// first where two start at one place: `clean` is not read as the `lean`
/// in it. Never inside what changes from run to run ([`crate::profile::id_spans`]:
/// a UUID, a date, an id): a scenario `b` is not the `b` of a UUID one run
/// writes, which would no longer read as a UUID. A name that is itself all
/// of such a word (`dead503`) is the name.
pub fn trial_names(key: &str, names: &[&str]) -> String {
    let words: Vec<Vec<&str>> = names
        .iter()
        .map(|n| {
            n.split(['-', '_'])
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return key.to_string();
    }
    // how many bytes of `at` one name's words take, if they start it
    let take = |at: &[u8], words: &[&str]| -> Option<usize> {
        let mut i = 0;
        for (n, w) in words.iter().enumerate() {
            if n > 0 && matches!(at.get(i), Some(b'-' | b'_')) {
                i += 1;
            }
            let w = w.as_bytes();
            if !at.get(i..i + w.len())?.eq_ignore_ascii_case(w) {
                return None;
            }
            i += w.len();
        }
        Some(i)
    };
    let bytes = key.as_bytes();
    let ids = crate::profile::id_spans(key);
    // (an id the name covers whole is the name: a scenario `dead503` reads
    // as hex, and is its run's place, not an id the run made)
    let in_id = |at: usize, n: usize| {
        ids.iter()
            .any(|r| at < r.end && r.start < at + n && !(at <= r.start && r.end <= at + n))
    };
    let mut out = String::with_capacity(key.len());
    let (mut i, mut from) = (0, 0);
    while i < bytes.len() {
        let here = words
            .iter()
            .filter_map(|w| take(&bytes[i..], w))
            .filter(|n| !in_id(i, *n))
            .max();
        match here {
            Some(n) => {
                out.push_str(&key[from..i]);
                out.push_str("{trial}");
                i += n;
                from = i;
            }
            None => i += 1,
        }
    }
    out.push_str(&key[from..]);
    out
}

impl Left {
    /// How many objects stand.
    pub fn objects(&self) -> usize {
        self.objects.values().sum()
    }

    /// Whether what this run leaves can be held against another's.
    pub fn known(&self) -> bool {
        !self.unknown
    }

    /// How this run differs from `other` in what it leaves: none when they
    /// leave the same, or when either cannot be compared ([`Left::known`]).
    pub fn against(&self, other: &Left) -> Option<Difference> {
        if !self.known()
            || !other.known()
            || (self.objects == other.objects && self.removed == other.removed)
        {
            return None;
        }
        let name = |(bucket, key): &(String, String)| format!("{bucket}/{key}");
        let (mut missing, mut extra, mut absent) = (0, 0, 0);
        let (mut a_missing, mut an_extra, mut an_absent) = (None, None, None);
        let (mut gone, mut new) = (Vec::new(), Vec::new());
        for (k, n) in &other.objects {
            let mine = self.objects.get(k).copied().unwrap_or(0);
            if *n > mine {
                missing += n - mine;
                a_missing.get_or_insert_with(|| name(k));
                if mine == 0 {
                    absent += n;
                    gone.push((k, *n));
                }
            }
        }
        for (k, n) in &self.objects {
            let theirs = other.objects.get(k).copied().unwrap_or(0);
            if *n > theirs {
                extra += n - theirs;
                an_extra.get_or_insert_with(|| name(k));
                if theirs == 0 {
                    new.push((k, *n));
                }
            }
        }
        // each absent against one new of its make
        let mut renamed = 0;
        for (k, mut n) in gone {
            for (_, left) in new.iter_mut().filter(|(e, left)| {
                *left > 0 && e.0 == k.0 && crate::profile::alike_by_chance(&e.1, &k.1)
            }) {
                let pair = n.min(*left);
                (*left, n) = (*left - pair, n - pair);
                renamed += pair;
                if n == 0 {
                    break;
                }
            }
            if n > 0 {
                an_absent.get_or_insert_with(|| name(k));
            }
        }
        // what the other run took away and this one left where it stood
        for (k, n) in &other.removed {
            let mine = self.removed.get(k).copied().unwrap_or(0);
            if *n > mine {
                extra += n - mine;
                an_extra.get_or_insert_with(|| name(k));
            }
        }
        // (a copy's size is not known: none sent says nothing)
        let mean = |l: &Left| l.sent as f64 / l.objects().max(1) as f64;
        let larger = other.sent > 0 && self.objects() > 0 && mean(self) >= 1.5 * mean(other);
        Some(Difference {
            lost: missing > 0 && extra == 0 && !larger,
            missing,
            a_missing,
            extra,
            an_extra,
            absent,
            an_absent,
            renamed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn rec(id: u64, method: &str, kind: &str, key: Option<&str>, status: u16) -> Record {
        Record {
            id,
            time: chrono::Utc
                .timestamp_opt(1_800_000_000 + id as i64, 0)
                .unwrap(),
            status: Some(status),
            kind: kind.into(),
            method: method.into(),
            bucket: Some("b".into()),
            key: key.map(Into::into),
            ..Default::default()
        }
    }

    fn put(id: u64, key: &str) -> Record {
        rec(id, "PUT", "PutObject", Some(key), 200)
    }

    /// Two runs' ids of eight hex digits, one of them all digits: one kind.
    #[test]
    fn an_id_that_is_all_digits_is_an_id() {
        let of = |id: &str| left(&[put(1, &format!("t-{id}/log/1.json"))], &[]).objects;
        assert_eq!(of("48198512"), of("5bde9242"));
    }

    #[test]
    fn a_key_is_followed_to_its_last_change() {
        let mut batch = rec(6, "POST", "DeleteObjects", None, 200);
        batch.rare_mut().request_body =
            Some("<Delete><Object><Key>t/c</Key></Object></Delete>".into());
        let run = [
            put(1, "t/a"),
            put(2, "t/a"), // written twice: there once
            put(3, "t/b"),
            rec(4, "DELETE", "DeleteObject", Some("t/b"), 204),
            put(5, "t/c"),
            batch,
            rec(7, "PUT", "PutObject", Some("t/d"), 503), // not made
            rec(8, "POST", "CompleteMultipartUpload", Some("t/e"), 200),
            rec(9, "PUT", "CopyObject", Some("t/f"), 200),
            rec(10, "GET", "GetObject", Some("t/g"), 200),
        ];
        let l = left(&run, &[]);
        assert_eq!(l.objects(), 3, "{l:?}");
        assert!(l.known());
        // (a key deleted and written again stands)
        let again = [
            put(1, "t/a"),
            rec(2, "DELETE", "DeleteObject", Some("t/a"), 204),
            put(3, "t/a"),
        ];
        assert_eq!(left(&again, &[]).objects(), 1);
    }

    #[test]
    fn two_runs_of_a_table_writer_leave_the_same_though_no_key_is_the_same() {
        let run = |uuid: &str, n: u32| {
            vec![
                put(1, &format!("t/data/part-00000-{uuid}-c000.snappy.parquet")),
                put(2, &format!("t/_delta_log/{n:020}.json")),
            ]
        };
        let a = left(&run("3f2504e0-4f89-11d3-9a0c-0305e82c3301", 1), &[]);
        let b = left(&run("9b2c1d7e-0a3f-4c55-8e21-77aa01bc9f10", 1), &[]);
        assert_eq!(a, b);
        assert_eq!(a.against(&b), None);
        // one commit more is one object more, whatever its number
        let mut twice = run("3f2504e0-4f89-11d3-9a0c-0305e82c3301", 1);
        twice.push(put(3, &format!("t/_delta_log/{:020}.json", 2)));
        let d = left(&twice, &[]).against(&a).unwrap();
        assert_eq!((d.missing, d.extra), (0, 1));
        assert_eq!(d.an_extra.as_deref(), Some("b/t/_delta_log/{n}.json"));
        // and one fewer is one missing
        let d = a.against(&left(&twice, &[])).unwrap();
        assert_eq!((d.missing, d.extra), (1, 0));
    }

    #[test]
    fn an_output_never_written_is_absent_and_one_fewer_of_many_is_only_missing() {
        let whole = left(
            &[
                put(1, "out/part-1.json"),
                put(2, "out/part-2.json"),
                put(3, "out/_SUCCESS"),
            ],
            &[],
        );
        // one part fewer: missing, and its kind is still there
        let fewer = left(&[put(1, "out/part-1.json"), put(3, "out/_SUCCESS")], &[]);
        let d = fewer.against(&whole).unwrap();
        assert_eq!((d.missing, d.absent), (1, 0));
        // no marker at all: absent
        let unmarked = left(&[put(1, "out/part-1.json"), put(2, "out/part-2.json")], &[]);
        let d = unmarked.against(&whole).unwrap();
        assert_eq!((d.missing, d.absent), (1, 1));
        assert_eq!(d.an_absent.as_deref(), Some("b/out/_SUCCESS"));
    }

    #[test]
    fn what_one_run_took_away_and_another_left_standing_is_left_over() {
        let del = |id| rec(id, "DELETE", "DeleteObject", Some("tmp/lock"), 204);
        // the lock stood before both runs: one removes it, one does not
        let tidy = left(&[put(1, "out/a"), del(2)], &[]);
        let untidy = left(&[put(1, "out/a")], &[]);
        let d = untidy.against(&tidy).unwrap();
        assert_eq!((d.missing, d.extra), (0, 1));
        assert_eq!(d.an_extra.as_deref(), Some("b/tmp/lock"));
        // a key the run itself wrote and removed was never left by either
        let own = left(&[put(1, "out/a"), put(2, "tmp/lock"), del(3)], &[]);
        assert_eq!(own.against(&untidy), None);
    }

    #[test]
    fn a_runs_own_name_in_a_key_is_no_difference() {
        // where the program likes: a word of its own, or part of one
        let names = ["error", "clean"];
        let clean = left(
            &[
                put(1, "etl-clean/state"),
                put(2, "tclean/x"),
                put(3, "errors/log"),
            ],
            &names,
        );
        let tried = left(
            &[
                put(1, "etl-error/state"),
                put(2, "terror/x"),
                put(3, "errors/log"),
            ],
            &names,
        );
        assert_eq!(tried.against(&clean), None);
        // and a key that is another key is still another
        let other = left(&[put(1, "etl-error/state"), put(2, "terror/y")], &names);
        assert_eq!(other.against(&clean).map(|d| d.absent), Some(2));
    }

    #[test]
    fn a_runs_name_is_read_however_the_program_spells_it() {
        let names = ["lost-answer", "clean"];
        let clean = left(&[put(1, "out/clean/x"), put(2, "Clean.log")], &names);
        for (dir, log) in [
            ("lost_answer", "LostAnswer.log"),
            ("lostanswer", "LOST-ANSWER.log"),
            ("lost-answer", "lost_Answer.log"),
        ] {
            let tried = left(&[put(1, &format!("out/{dir}/x")), put(2, log)], &names);
            assert_eq!(tried.against(&clean), None, "{dir} {log}");
        }
        assert_eq!(
            trial_names("a/slow-first-byte/b", &["slow-first-byte"]),
            "a/{trial}/b"
        );
        assert_eq!(
            trial_names("a/slow_first_byte", &["slow-first-byte"]),
            "a/{trial}"
        );
        // its words, not a word of them alone
        assert_eq!(trial_names("lost/x", &["lost-answer"]), "lost/x");
    }

    #[test]
    fn a_name_that_is_part_of_another_reads_neither_short() {
        // `clean` read whole, not as the `lean` or the `a` in it, in both runs
        for name in ["lean", "a"] {
            let names = [name, "clean"];
            assert_eq!(trial_names("tclean/x", &names), "t{trial}/x");
            assert_eq!(trial_names(&format!("t{name}/x"), &names), "t{trial}/x");
            let clean = left(&[put(1, "tclean/x"), put(2, "cleaner/y")], &names);
            let tried = left(
                &[put(1, &format!("t{name}/x")), put(2, "cleaner/y")],
                &names,
            );
            assert_eq!(tried.against(&clean), None, "{name}");
        }
    }

    #[test]
    fn a_name_inside_an_id_is_not_the_runs() {
        // a scenario `b`, `ff` or `e7`: never the letters of a UUID, a commit
        // or a date one run writes and the other does not
        for name in ["b", "ff", "e7", "2024"] {
            let names = [name, "clean"];
            for key in [
                "out/3fb2e7a0-1234-4bcd-9ff0-0123456789ab.parquet",
                "out/ff00e7b2c9/x",
                "out/2024-11-26T10:00:00Z.log",
            ] {
                assert_eq!(trial_names(key, &names), key, "{name} in {key}");
            }
            let clean = left(
                &[put(
                    1,
                    "out/clean/3fb2e7a0-1234-4bcd-9ff0-0123456789ab.parquet",
                )],
                &names,
            );
            let tried = left(
                &[put(
                    1,
                    &format!("out/{name}/0c4d5a61-8e9f-4a7b-8c1d-fedcba987654.parquet"),
                )],
                &names,
            );
            assert_eq!(tried.against(&clean), None, "{name}");
        }
        // where it stands otherwise, it is the run's, glued to a word too
        let names = ["lost-answer", "clean"];
        assert_eq!(trial_names("outLostAnswer.log", &names), "out{trial}.log");
        assert_eq!(trial_names("runlost_answer/x", &names), "run{trial}/x");
    }

    /// A scenario named as hex reads (`dead503`, `cafe42`) is its run's
    /// place where the key holds it whole: read as an id, its run left none
    /// of what the clean run left, and broke. Inside a longer id it is not.
    #[test]
    fn a_name_that_reads_as_an_id_is_the_runs_where_it_is_the_whole_word() {
        for name in ["dead503", "cafe42", "abc123def456ghi789jk"] {
            let names = [name, "clean"];
            assert_eq!(
                trial_names(&format!("out-{name}/x"), &names),
                "out-{trial}/x"
            );
            assert_eq!(
                trial_names(&format!("out/{name}99/x"), &names),
                format!("out/{name}99/x")
            );
            let clean = left(&[put(1, "out-clean/part-0.parquet")], &names);
            let tried = left(&[put(1, &format!("out-{name}/part-0.parquet"))], &names);
            assert_eq!(tried.against(&clean), None, "{name}");
        }
    }

    #[test]
    fn a_rename_takes_its_source_away_and_leaves_its_destination() {
        let mut renamed = rec(3, "PUT", "RenameObject", Some("out/final"), 200);
        renamed
            .lists_mut()
            .request_headers
            .push(reqlog::Header::new("x-amz-rename-source", "/b/out/tmp"));
        let run = left(&[put(1, "out/tmp"), renamed.clone()], &[]);
        assert_eq!(run, left(&[put(1, "out/final")], &[]));
        // one of a key that stood before: taken away, as a delete is
        let before = left(&[renamed], &[]);
        assert_eq!(before.objects(), 1);
        let d = left(&[put(1, "out/final")], &[]).against(&before).unwrap();
        assert_eq!((d.missing, d.extra), (0, 1));
        assert_eq!(d.an_extra.as_deref(), Some("b/out/tmp"));
    }

    #[test]
    fn a_delete_of_one_version_does_not_take_the_key_away() {
        let mut one = rec(2, "DELETE", "DeleteObject", Some("t/a"), 204);
        one.lists_mut().query = vec![("versionId".into(), "v1".into())];
        assert_eq!(left(&[put(1, "t/a"), one], &[]).objects(), 1);
        let mut batch = rec(3, "POST", "DeleteObjects", None, 200);
        batch.rare_mut().request_body = Some(
            "<Delete><Object><Key>t/a</Key><VersionId>v1</VersionId></Object>\
             <Object><Key>t/b</Key></Object></Delete>"
                .into(),
        );
        let l = left(&[put(1, "t/a"), put(2, "t/b"), batch], &[]);
        assert_eq!(l, left(&[put(1, "t/a")], &[]));
    }

    #[test]
    fn a_write_whose_answer_was_lost_stands_and_one_never_sent_on_does_not() {
        let fault = |mut r: Record, store: Option<u16>| {
            r.rare_mut().injected = Some("lost-answer".into());
            let hs = &mut r.lists_mut().response_headers;
            hs.push(reqlog::Header::new("x-sonde-fault", "lost-answer"));
            if let Some(s) = store {
                hs.push(reqlog::Header::new("x-sonde-store-status", s.to_string()));
            }
            r
        };
        let lost = fault(rec(1, "PUT", "PutObject", Some("t/a"), 500), Some(200));
        let unsent = fault(rec(2, "PUT", "PutObject", Some("t/b"), 503), None);
        assert_eq!(left(&[lost, unsent], &[]).objects(), 1);
    }

    #[test]
    fn a_key_a_batch_did_not_delete_stands_and_a_completion_that_failed_made_nothing() {
        let mut batch = rec(3, "POST", "DeleteObjects", None, 200);
        batch.rare_mut().request_body = Some(
            "<Delete><Object><Key>t/a</Key></Object><Object><Key>t/b</Key></Object></Delete>"
                .into(),
        );
        reqlog::Answered {
            error: None,
            not_deleted: Some((1, vec!["t/b".into()])),
        }
        .mark(&mut batch);
        let l = left(&[put(1, "t/a"), put(2, "t/b"), batch.clone()], &[]);
        assert_eq!(l, left(&[put(2, "t/b")], &[]));
        // more failed than it named: which stand is not known
        let mut many = batch;
        many.lists_mut().response_headers[0] =
            reqlog::Header::new(reqlog::DELETE_ERRORS_HEADER, "500");
        assert!(!left(&[put(1, "t/a"), many], &[]).known());
        // a completion answered 200 with an `<Error>` made no object
        let mut done = rec(4, "POST", "CompleteMultipartUpload", Some("t/c"), 200);
        reqlog::Answered {
            error: Some(("InternalError".into(), "<Error/>".into())),
            not_deleted: None,
        }
        .mark(&mut done);
        assert!(!made(&done));
        assert_eq!(left(&[done], &[]).objects(), 0);
    }

    #[test]
    fn a_batch_of_deletes_not_kept_whole_is_compared_with_none() {
        let mut batch = rec(2, "POST", "DeleteObjects", None, 200);
        batch.rare_mut().request_body = Some("<Delete><Object><Key>t/a</Key>".into());
        batch.rare_mut().request_body_truncated = true;
        let cut = left(&[put(1, "t/a"), batch], &[]);
        assert!(!cut.known());
        assert_eq!(cut.against(&left(&[], &[])), None);
    }
}
