//! Objects read by many ranges (34.8): the same bytes read again however
//! the range was written, small ranges near one another read a request
//! each (`obs.nearranges`), and an object read by range asked with HEAD
//! again and again (`obs.hot`, its HEADs alone). Each request is one
//! finding's to save.

use std::collections::HashSet;

use chrono::DateTime;
use reqlog::{Header, Record};
use sonde_analysis::episode::{Observation, episodes, observations};

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

fn rec(id: u64, method: &str, kind: &str, key: &str) -> Record {
    Record {
        id,
        time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10).unwrap(),
        method: method.into(),
        kind: kind.into(),
        bucket: Some("lake".into()),
        key: Some(key.into()),
        status: Some(200),
        latency_ms: 10.0,
        first_byte_ms: Some(4.0).into(),
        request_bytes: Some(0).into(),
        response_bytes: Some(0).into(),
        ..Default::default()
    }
}

/// A read of `range` answered 206 with the bytes `a..=b` of `size` (none
/// said when `size` is 0).
fn ranged(id: u64, key: &str, range: &str, a: u64, b: u64, size: u64) -> Record {
    let mut r = rec(id, "GET", "GetObject", key);
    r.status = Some(206);
    r.response_bytes = Some(b - a + 1).into();
    r.lists_mut()
        .request_headers
        .push(Header::new("Range", range));
    if size > 0 {
        let l = r.lists_mut();
        l.response_headers.push(Header::new(
            "Content-Range",
            format!("bytes {a}-{b}/{size}"),
        ));
        l.response_headers.push(Header::new("ETag", "\"e1\""));
    }
    r
}

/// A read of the bytes `a..=b` of an object of `size`, asked as such.
fn at(id: u64, key: &str, a: u64, b: u64, size: u64) -> Record {
    ranged(id, key, &format!("bytes={a}-{b}"), a, b, size)
}

fn head(id: u64, key: &str, size: u64) -> Record {
    let mut r = rec(id, "HEAD", "HeadObject", key);
    let l = r.lists_mut();
    l.response_headers.push(Header::new("ETag", "\"e1\""));
    l.response_headers
        .push(Header::new("Content-Length", size.to_string()));
    r
}

fn findings(rs: &[Record]) -> Vec<Observation> {
    observations(rs, &episodes(rs))
}

fn find<'a>(obs: &'a [Observation], key: &str) -> Option<&'a Observation> {
    obs.iter().find(|o| o.phrases[0].key == key)
}

/// Each request saved by one finding at most.
fn saved_once(obs: &[Observation]) {
    let mut seen = HashSet::new();
    for o in obs {
        for id in &o.saved_ids {
            assert!(seen.insert(*id), "#{id} saved twice: {}", o.text);
        }
    }
}

/// A footer found by its suffix and read again by its offsets is the same
/// bytes read again; without a Content-Range only the Range said tells.
#[test]
fn the_same_bytes_asked_two_ways_are_a_range_read_again() {
    let size = 10 * MIB;
    let (a, b) = (size - 8, size - 1);
    let rs: Vec<Record> = (0..12u64)
        .map(|i| match i % 2 {
            0 => ranged(i + 1, "t/f.parquet", "bytes=-8", a, b, size),
            _ => at(i + 1, "t/f.parquet", a, b, size),
        })
        .collect();
    let obs = findings(&rs);
    let o = find(&obs, "obs.rangeagain").expect("read again");
    assert_eq!(o.saves_requests, 11);
    assert_eq!(o.saves_bytes, 11 * 8);
    // no Content-Range: `bytes=-8` and `bytes=a-b` are not known to be one
    let rs: Vec<Record> = (0..12u64)
        .map(|i| match i % 2 {
            0 => ranged(i + 1, "t/f.parquet", "bytes=-8", a, b, 0),
            _ => ranged(i + 1, "t/f.parquet", &format!("bytes={a}-{b}"), a, b, 0),
        })
        .collect();
    let obs = findings(&rs);
    assert_eq!(
        find(&obs, "obs.rangeagain").map(|o| o.saves_requests),
        Some(10)
    );
}

/// A Parquet reader fetching a row group's columns one by one: small
/// ranges, 16 KiB apart.
#[test]
fn small_ranges_near_one_another_are_read_in_one_request() {
    let rs: Vec<Record> = (0..12u64)
        .map(|i| {
            let a = i * 80 * KIB;
            at(i + 1, "t/f.parquet", a, a + 64 * KIB - 1, GIB)
        })
        .collect();
    let obs = findings(&rs);
    let o = find(&obs, "obs.nearranges").expect("near ranges");
    assert_eq!(
        o.text,
        "12 ranges under 1 MiB of 1 object under lake/t/ were read a request each, near one another (768 KiB): read each group of neighbours in one request, 1 in all (176 KiB between them read too)"
    );
    assert_eq!(o.kind, "obs.nearranges");
    assert_eq!(o.identity, "obs.nearranges|lake");
    // one request for the group: the first kept, the rest saved, their
    // bytes read still
    assert_eq!(o.saves_requests, 11);
    assert_eq!(o.saved_ids, (2..=12).collect::<Vec<u64>>());
    assert_eq!(o.saves_bytes, 0);
    assert!(o.keeps_bytes);
    assert!(
        o.fixes
            .iter()
            .any(|f| f.sdk == "rust" && f.code.contains("get_ranges")),
        "{:?}",
        o.fixes
    );
    // a group ends at 8 MiB: 200 ranges of 64 KiB, 16 KiB apart, are
    // groups of 8 MiB or less
    let rs: Vec<Record> = (0..200u64)
        .map(|i| {
            let a = i * 80 * KIB;
            at(i + 1, "t/f.parquet", a, a + 64 * KIB - 1, GIB)
        })
        .collect();
    let obs = findings(&rs);
    let o = find(&obs, "obs.nearranges").expect("near ranges");
    let groups = o.phrases[0].args["g"].to_string().parse::<usize>().unwrap();
    // 80 KiB a range: 102 of them in 8 MiB
    assert_eq!(groups, 200usize.div_ceil(8 * 1024 / 80));
    assert_eq!(o.saves_requests, 200 - groups);
}

/// eval41 A7: 19 ranges of 5,000 bytes stepping 2,500 over a 50,000-byte
/// object read 95,000 bytes; one request reads the 50,000 once. The bytes
/// read twice are saved, and the what-if reads them once.
#[test]
fn overlapping_near_ranges_read_once_save_the_bytes_read_twice() {
    let rs: Vec<Record> = (0..19u64)
        .map(|i| at(i + 1, "t/k", i * 2500, i * 2500 + 4999, 50_000))
        .collect();
    let obs = findings(&rs);
    let o = find(&obs, "obs.nearranges").expect("near ranges");
    assert_eq!(o.saves_bytes, 95_000 - 50_000);
    let profile = sonde_analysis::profile::profile(&rs, &Default::default());
    let r = sonde_analysis::fixes::Reckoning::of(&rs, &profile, true);
    let w = sonde_analysis::fixes::what_if(&r, &obs).expect("a what-if");
    assert_eq!(w.bytes_out, (95_000, 50_000));
}

/// A query that prunes columns reads a few far apart in a big file: what
/// lies between them is more than what it reads, and is no group.
#[test]
fn columns_pruned_far_apart_are_not_near_ranges() {
    // 100 KiB columns 900 KiB apart: within 1 MiB of each other, but
    // reading them as one reads nine times the bytes
    let rs: Vec<Record> = (0..20u64)
        .map(|i| {
            let a = i * MIB;
            at(i + 1, "t/big.parquet", a, a + 100 * KIB - 1, 4 * GIB)
        })
        .collect();
    assert!(find(&findings(&rs), "obs.nearranges").is_none());
    // and 50 MiB apart: nothing near
    let rs: Vec<Record> = (0..20u64)
        .map(|i| {
            let a = i * 50 * MIB;
            at(i + 1, "t/big.parquet", a, a + 100 * KIB - 1, 4 * GIB)
        })
        .collect();
    assert!(find(&findings(&rs), "obs.nearranges").is_none());
}

/// Ranges of 1 MiB or more are what a reader that coalesces asks already.
#[test]
fn large_ranges_are_not_near_ranges() {
    let rs: Vec<Record> = (0..12u64)
        .map(|i| {
            let a = i * 2 * MIB;
            at(i + 1, "t/f.parquet", a, a + 2 * MIB - 1, GIB)
        })
        .collect();
    assert!(find(&findings(&rs), "obs.nearranges").is_none());
    // nor are a few small ones, under the finding's count
    let rs: Vec<Record> = (0..6u64)
        .map(|i| at(i + 1, "t/f.parquet", i * 100, i * 100 + 99, MIB))
        .collect();
    assert!(find(&findings(&rs), "obs.nearranges").is_none());
}

/// A range read again is `obs.rangeagain`'s: the near-ranges finding
/// counts none of its requests, the first of each kept range included.
#[test]
fn ranges_read_again_are_not_near_ranges_too() {
    // three near ranges read again and again (15 reads), then ten other
    // near ranges read once each, of the same object
    let mut rs = Vec::new();
    let mut id = 0;
    for _ in 0..5 {
        for j in 0..3u64 {
            id += 1;
            rs.push(at(id, "t/f.parquet", j * 1000, j * 1000 + 499, MIB));
        }
    }
    let again = findings(&rs);
    assert!(find(&again, "obs.rangeagain").is_some());
    assert!(find(&again, "obs.nearranges").is_none(), "{again:#?}");
    for j in 0..10u64 {
        id += 1;
        let a = 100_000 + j * 1000;
        rs.push(at(id, "t/f.parquet", a, a + 499, MIB));
    }
    let obs = findings(&rs);
    let ra = find(&obs, "obs.rangeagain").expect("read again");
    let near = find(&obs, "obs.nearranges").expect("near ranges");
    assert_eq!(ra.saves_requests, 12);
    assert_eq!(near.saves_requests, 9);
    assert!(near.saved_ids.iter().all(|id| *id > 15), "{near:?}");
    assert!(near.kept_ids.iter().all(|id| *id > 15));
    saved_once(&obs);
    // the run without both: 25 requests less 12 and 9
    let header = sonde_analysis::run::RunHeader::new("e", "https://e", "us-east-1", None);
    let a = sonde_analysis::view::Analysis::of_records(
        &header,
        &rs,
        &sonde_analysis::profile::RequestPrices::default(),
    );
    let w = a.what_if.as_ref().expect("a what-if");
    assert_eq!(w.requests, (25, 4));
    // the near ranges' bytes are read still; the ranges read again are not
    let bytes: u64 = rs.iter().map(|r| r.response_bytes.get().unwrap()).sum();
    assert_eq!(w.bytes_out, (bytes, bytes - 12 * 500));
    // each finding's own saving, the what-if of it alone
    let reckoning = sonde_analysis::fixes::Reckoning::of(&rs, &a.profile, true);
    for o in &a.observations {
        if o.saves_requests == 0 {
            continue;
        }
        let w = sonde_analysis::fixes::what_if(&reckoning, std::slice::from_ref(o)).unwrap();
        assert_eq!(w.requests.0 - w.requests.1, o.saves_requests, "{}", o.text);
        let (before, after) = w.waiting_ms.unwrap();
        assert!(
            (before - after - o.saves_ms).abs() < 0.1,
            "{}: {before} - {after} vs {}",
            o.text,
            o.saves_ms
        );
    }
}

/// An object read by range, asked with HEAD before each read: what the
/// first HEAD said answers the rest.
#[test]
fn heads_of_an_object_read_by_range_are_asked_again() {
    let size = 64 * MIB;
    let mut rs = Vec::new();
    for i in 0..12u64 {
        rs.push(head(i * 2 + 1, "t/f.parquet", size));
        let a = (i % 4) * 8 * MIB;
        rs.push(at(i * 2 + 2, "t/f.parquet", a, a + 4 * MIB - 1, size));
    }
    let obs = findings(&rs);
    let o = find(&obs, "obs.hot.head").expect("HEADs asked again");
    assert_eq!(o.kind, "obs.hot");
    assert_eq!(o.identity, "obs.hot|lake/t/f.parquet");
    assert_eq!(o.saves_requests, 11);
    assert_eq!(o.kept_ids, [1]);
    assert!(
        o.saved_ids
            .iter()
            .all(|id| rs[*id as usize - 1].method == "HEAD")
    );
    assert!(
        o.fixes.iter().any(|f| f.code.contains("head")),
        "{:?}",
        o.fixes
    );
    assert!(find(&obs, "obs.hot").is_none());
    assert!(find(&obs, "obs.headget").is_none());
    // another ETag, or another size, says another object: not answered the same
    let mut changed = rs.clone();
    changed[22].lists_mut().response_headers[0] = Header::new("ETag", "\"e2\"");
    assert!(find(&findings(&changed), "obs.hot.head").is_none());
    let mut changed = rs.clone();
    changed[23] = at(24, "t/f.parquet", 0, 99, size + 1);
    assert!(find(&findings(&changed), "obs.hot.head").is_none());
    // a key read whole between is no longer read by range alone
    let mut whole = rs.clone();
    whole[23] = rec(24, "GET", "GetObject", "t/f.parquet");
    assert!(find(&findings(&whole), "obs.hot.head").is_none());
}

/// A HEAD paired with the GET after it is `obs.headget`'s: the HEADs
/// asked again leave it to that finding.
#[test]
fn a_head_before_a_get_is_not_also_a_head_asked_again() {
    let size = 64 * MIB;
    let mut rs = Vec::new();
    let mut id = 0;
    for i in 0..12u64 {
        id += 1;
        rs.push(head(id, "t/f.parquet", size));
        id += 1;
        let a = (i % 4) * 8 * MIB;
        rs.push(at(id, "t/f.parquet", a, a + 4 * MIB - 1, size));
    }
    // its last HEAD, then a write and a whole read: a pair, across the write
    id += 1;
    let last = id;
    rs.push(head(id, "t/f.parquet", size));
    id += 1;
    rs.push(rec(id, "PUT", "PutObject", "t/f.parquet"));
    id += 1;
    rs.push(rec(id, "GET", "GetObject", "t/f.parquet"));
    // two more pairs of other objects: HEAD before GET is a finding
    for k in ["a.json", "b.json"] {
        id += 1;
        rs.push(head(id, k, 10));
        id += 1;
        rs.push(rec(id, "GET", "GetObject", k));
    }
    let obs = findings(&rs);
    let hg = find(&obs, "obs.headget").expect("HEAD before GET");
    assert!(hg.saved_ids.contains(&last));
    let hot = find(&obs, "obs.hot.head").expect("HEADs asked again");
    assert!(!hot.saved_ids.contains(&last));
    assert_eq!(hot.saves_requests, 11);
    saved_once(&obs);
}
