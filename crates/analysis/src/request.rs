//! What one request of a run is part of, for its inspector: the other
//! attempts of the SDK call it was one of ([`attempts`]), and how the
//! ranged reads of its object covered it ([`coverage`]).

use reqlog::Record;
use serde::Serialize;

/// An attempt of an SDK call: its request, which attempt the SDK said it
/// was, and how it was answered.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub id: u64,
    pub attempt: u32,
    pub status: Option<u16>,
    /// A fault scenario answered it, not the store.
    pub injected: bool,
    /// When it was sent, in ms from the call's first attempt (to the µs).
    pub start_ms: f64,
    /// How long the program waited after the attempt before it ended
    /// before sending this one (its backoff, to the µs); none for the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_ms: Option<f64>,
    /// A 2xx whose body said it failed: a failure, as its 5xx would be.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub error_in_2xx: bool,
}

/// The attempts of the SDK call `target` was one of, in order (its
/// `amz-sdk-invocation-id`, the same for each attempt, and
/// `amz-sdk-request: attempt=N`: [`crate::signals::attempt_of`]), itself
/// among them. Empty for a call of one attempt, or a request no SDK numbered.
pub fn attempts<'a>(
    target: &Record,
    records: impl IntoIterator<Item = &'a Record>,
) -> Vec<Attempt> {
    let Some((call, _)) = crate::signals::attempt_of(target) else {
        return Vec::new();
    };
    let mut all: Vec<(u32, i64, &Record)> = records
        .into_iter()
        .filter_map(|r| {
            let (c, n) = crate::signals::attempt_of(r)?;
            (c == call).then(|| (n, crate::profile::start_us(r), r))
        })
        .collect();
    if all.len() < 2 {
        return Vec::new();
    }
    all.sort_by_key(|(n, at, r)| (*n, *at, r.id));
    let first = all.iter().map(|(_, at, _)| *at).min().unwrap_or(0);
    let mut ended: Option<i64> = None;
    all.into_iter()
        .map(|(attempt, at, r)| {
            let wait_ms = ended.map(|end| (at - end).max(0) as f64 / 1000.0);
            ended = Some(crate::profile::end_us(r));
            Attempt {
                id: r.id,
                attempt,
                status: r.status,
                injected: r.rare().injected.is_some(),
                start_ms: (at - first) as f64 / 1000.0,
                wait_ms,
                error_in_2xx: r.is_error_in_2xx(),
            }
        })
        .collect()
}

/// A stretch of an object's bytes, `from` to `to` (both read), and how
/// many of the ranged reads read it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub from: u64,
    pub to: u64,
    pub times: u32,
}

/// How the ranged reads of one object covered it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    /// The object's size, as its answers said it (`Content-Range: bytes a-b/size`).
    pub size: u64,
    /// The ranged reads of it in the run.
    pub reads: usize,
    /// Their bytes, added up: past `size`, the object was read more than whole.
    pub read_bytes: u64,
    /// The bytes read once, and read more than once.
    pub once: u64,
    pub again: u64,
    /// The stretches read, in order ([`SPANS`] at most: the rest joined).
    pub spans: Vec<Span>,
    /// The bytes this request read.
    pub this: (u64, u64),
}

/// The most stretches [`Coverage`] keeps: a strip of the object draws no more.
pub const SPANS: usize = 200;

fn header<'a>(headers: &'a [reqlog::Header], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.trim())
}

/// A ranged read's bytes and its object's size: a GET that asked a `Range`
/// and was answered `Content-Range: bytes a-b/size` (a size said, not `*`).
fn ranged(r: &Record) -> Option<(u64, u64, u64)> {
    if r.method != "GET" || header(r.request_headers(), "range").is_none() {
        return None;
    }
    let cr = header(r.response_headers(), "content-range")?;
    let rest = cr.strip_prefix("bytes")?.trim();
    let (range, size) = rest.split_once('/')?;
    let (a, b) = range.trim().split_once('-')?;
    let (a, b, size): (u64, u64, u64) = (
        a.trim().parse().ok()?,
        b.trim().parse().ok()?,
        size.trim().parse().ok()?,
    );
    (a <= b && b < size).then_some((a, b, size))
}

/// The bytes a ranged read read, of its object of `size`: none for one that
/// failed (an error, an answer cut short), and to the end of what came when
/// its body was shorter than its `Content-Range` said. The one rule of
/// [`read_again`] and [`coverage`].
fn ranged_read(r: &Record) -> Option<(u64, u64, u64)> {
    if r.is_error() {
        return None;
    }
    let (a, b, size) = ranged(r)?;
    match r.response_bytes.get() {
        Some(0) => None,
        Some(n) => Some((a, b.min(a.saturating_add(n - 1)), size)),
        None => Some((a, b, size)),
    }
}

/// Bytes read again across a run: of each object (by its size: one
/// written again is another), what its reads took past each byte's first
/// (ranges that overlap, the object read whole twice). A read that failed
/// read nothing; a ranged one its answer does not place is left out.
pub(crate) fn read_again(records: &[Record]) -> u64 {
    // each read's span and object, the object by its record's place (a
    // million reads hold 32 bytes each, counted first: no list grown by copying)
    let span = |r: &Record| -> Option<(u64, u64, u64)> {
        if r.method != "GET" || r.kind != "GetObject" || r.is_error() {
            return None;
        }
        r.bucket.as_deref()?;
        r.key.as_deref()?;
        match ranged_read(r) {
            Some(x) => Some(x),
            None if header(r.request_headers(), "range").is_none() && r.status == Some(200) => {
                let n = r.response_bytes.get().filter(|&n| n > 0)?;
                Some((0, n - 1, n))
            }
            None => None,
        }
    };
    let mut reads: Vec<(u64, u64, u64, u32)> =
        Vec::with_capacity(records.iter().filter(|r| span(r).is_some()).count());
    reads.extend(
        (records.iter().enumerate())
            .filter_map(|(i, r)| span(r).map(|(a, b, size)| (size, a, b, i as u32))),
    );
    let place = |i: u32| {
        let r = &records[i as usize];
        (r.bucket.as_deref(), r.key.as_deref())
    };
    reads.sort_unstable_by(|x, y| (place(x.3), x.0, x.1, x.2).cmp(&(place(y.3), y.0, y.1, y.2)));
    let mut again = 0u64;
    for one in reads.chunk_by(|x, y| (place(x.3), x.0) == (place(y.3), y.0)) {
        // (sorted by where each begins: what reaches past the last end is new)
        let mut end: Option<u64> = None;
        for &(_, a, b, _) in one {
            let len = b - a + 1;
            let new = match end {
                Some(e) if b <= e => 0,
                Some(e) if a <= e => b - e,
                _ => len,
            };
            again += len - new;
            end = Some(end.map_or(b, |e| e.max(b)));
        }
    }
    again
}

/// How the ranged reads of `target`'s object covered it: none where
/// `target` is no ranged read, or its object was read by fewer than two.
pub fn coverage<'a>(
    target: &Record,
    records: impl IntoIterator<Item = &'a Record>,
) -> Option<Coverage> {
    let (a, b, size) = ranged(target)?;
    let place = (target.bucket.as_deref(), target.key.as_deref());
    let reads: Vec<(u64, u64)> = records
        .into_iter()
        .filter(|r| (r.bucket.as_deref(), r.key.as_deref()) == place)
        .filter_map(ranged_read)
        .filter(|&(_, _, s)| s == size)
        .map(|(a, b, _)| (a, b))
        .collect();
    if reads.len() < 2 {
        return None;
    }
    // where each read begins and ends: the bytes between two edges are read by as many as are open
    let mut edges: Vec<(u64, i64)> = reads
        .iter()
        .flat_map(|&(a, b)| [(a, 1), (b + 1, -1)])
        .collect();
    edges.sort_unstable();
    let mut spans: Vec<Span> = Vec::new();
    let (mut open, mut at) = (0i64, 0u64);
    for (x, d) in edges {
        if x > at && open > 0 {
            let times = open as u32;
            match spans.last_mut() {
                Some(s) if s.to + 1 == at && s.times == times => s.to = x - 1,
                _ => spans.push(Span {
                    from: at,
                    to: x - 1,
                    times,
                }),
            }
        }
        open += d;
        at = x;
    }
    let len = |s: &Span| s.to - s.from + 1;
    let once = spans.iter().filter(|s| s.times == 1).map(len).sum();
    let again = spans.iter().filter(|s| s.times > 1).map(len).sum();
    // a strip draws a few hundred: past that, the stretches in each
    // [`SPANS`]th of the object joined, read as often as the most of them
    // (in one pass: tens of thousands of reads of one object open at once)
    if spans.len() > SPANS {
        let part = |s: &Span| (s.from as u128 * SPANS as u128 / size.max(1) as u128) as usize;
        let mut joined: Vec<Span> = Vec::with_capacity(SPANS + 1);
        for s in spans {
            match joined.last_mut() {
                Some(last) if part(last) == part(&s) => {
                    last.to = s.to;
                    last.times = last.times.max(s.times);
                }
                _ => joined.push(s),
            }
        }
        spans = joined;
    }
    Some(Coverage {
        size,
        reads: reads.len(),
        read_bytes: reads.iter().map(|&(a, b)| b - a + 1).sum(),
        once,
        again,
        spans,
        this: (a, b),
    })
}

/// A ranged read's first and last byte and its object's size, as its
/// answer placed them ([`ranged`]): what the findings compare ranges by.
pub(crate) fn placed(r: &Record) -> Option<(u64, u64, u64)> {
    ranged(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use reqlog::Header;

    fn get(id: u64, at: i64, key: &str, status: u16) -> Record {
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + at).unwrap(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(status),
            latency_ms: 5.0,
            ..Default::default()
        }
    }

    fn attempt(id: u64, at: i64, status: u16, call: &str, n: u32) -> Record {
        let mut r = get(id, at, "k", status);
        let h = &mut r.lists_mut().request_headers;
        h.push(Header::new("amz-sdk-invocation-id", call));
        h.push(Header::new(
            "amz-sdk-request",
            format!("attempt={n}; max=3"),
        ));
        r
    }

    #[test]
    fn a_calls_attempts_are_its_requests_in_the_order_the_sdk_numbered_them() {
        let run = [
            attempt(12, 0, 503, "a", 1),
            attempt(13, 5, 200, "b", 1),
            attempt(19, 300, 200, "a", 2),
            get(20, 400, "k", 200),
        ];
        let chain = attempts(&run[2], &run);
        assert_eq!(
            chain
                .iter()
                .map(|a| (a.id, a.attempt, a.status))
                .collect::<Vec<_>>(),
            [(12, 1, Some(503)), (19, 2, Some(200))]
        );
        // when each was sent, and the wait after the first ended (5 ms) before the next
        assert_eq!(
            chain
                .iter()
                .map(|a| (a.start_ms, a.wait_ms))
                .collect::<Vec<_>>(),
            [(0.0, None), (300.0, Some(295.0))]
        );
        // a call of one attempt, and a request no SDK numbered: no chain
        assert!(attempts(&run[1], &run).is_empty());
        assert!(attempts(&run[3], &run).is_empty());
    }

    fn range(id: u64, a: u64, b: u64, size: u64) -> Record {
        let mut r = get(id, id as i64 * 10, "big.parquet", 206);
        r.lists_mut()
            .request_headers
            .push(Header::new("Range", format!("bytes={a}-{b}")));
        r.lists_mut().response_headers.push(Header::new(
            "Content-Range",
            format!("bytes {a}-{b}/{size}"),
        ));
        r
    }

    /// `signals.bytes.readAgain`: ranges that overlap, and an object read
    /// whole twice, past each byte's first read.
    #[test]
    fn bytes_read_again_are_past_each_bytes_first_read() {
        // 0-99 and 50-149 of 1,000: 50 again
        assert_eq!(
            read_again(&[range(1, 0, 99, 1000), range(2, 50, 149, 1000)]),
            50
        );
        // one inside another: all of it again
        assert_eq!(
            read_again(&[range(1, 0, 99, 1000), range(2, 10, 19, 1000)]),
            10
        );
        // apart: none
        assert_eq!(
            read_again(&[range(1, 0, 99, 1000), range(2, 100, 199, 1000)]),
            0
        );
        // read whole twice: its size again
        let whole = |id| {
            let mut r = get(id, 0, "k", 200);
            r.response_bytes = Some(4096).into();
            r
        };
        assert_eq!(read_again(&[whole(1), whole(2), whole(3)]), 8192);
        // a failed read read nothing
        let mut failed = whole(2);
        failed.status = Some(503);
        assert_eq!(read_again(&[whole(1), failed]), 0);
    }

    /// One rule for what a ranged read read (34.8): an errored or cut 206
    /// read nothing, in the bytes read again and in the coverage alike, and
    /// a body shorter than its `Content-Range` read only what came.
    #[test]
    fn a_failed_or_short_ranged_read_counts_as_what_it_read() {
        let mut cut = range(2, 0, 99, 1000);
        cut.rare_mut().transport_error = Some("reset".into());
        let run = [range(1, 0, 99, 1000), cut, range(3, 500, 599, 1000)];
        assert_eq!(read_again(&run), 0);
        let c = coverage(&run[0], &run).unwrap();
        assert_eq!((c.reads, c.read_bytes, c.again), (2, 200, 0));
        // 100 bytes said, 40 came: 0-39
        let mut short = range(2, 0, 99, 1000);
        short.response_bytes = Some(40).into();
        let run = [range(1, 20, 59, 1000), short];
        assert_eq!(read_again(&run), 20);
        let c = coverage(&run[0], &run).unwrap();
        assert_eq!((c.read_bytes, c.once, c.again), (80, 40, 20));
    }

    /// Tens of thousands of reads of one object: a few hundred stretches,
    /// at once (the 34.6.0 review: one stretch joined at a time was
    /// quadratic).
    #[test]
    fn many_ranged_reads_are_joined_in_one_pass() {
        let run: Vec<Record> = (0..40_000u64)
            .map(|i| range(i, i * 10, i * 10 + 4, 400_000))
            .collect();
        let at = std::time::Instant::now();
        let c = coverage(&run[0], &run).unwrap();
        assert!(
            at.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            at.elapsed()
        );
        assert!(c.spans.len() <= SPANS + 1, "{}", c.spans.len());
        assert_eq!((c.reads, c.once), (40_000, 200_000));
    }

    #[test]
    fn ranged_reads_of_one_object_say_what_was_read_once_and_again() {
        let run = [
            range(1, 0, 99, 1000),
            range(2, 50, 149, 1000),
            range(3, 900, 999, 1000),
            get(4, 50, "big.parquet", 200),
        ];
        let c = coverage(&run[1], &run).unwrap();
        assert_eq!((c.size, c.reads, c.read_bytes), (1000, 3, 300));
        assert_eq!((c.once, c.again), (200, 50));
        assert_eq!(c.this, (50, 149));
        assert_eq!(
            c.spans,
            [
                Span {
                    from: 0,
                    to: 49,
                    times: 1
                },
                Span {
                    from: 50,
                    to: 99,
                    times: 2
                },
                Span {
                    from: 100,
                    to: 149,
                    times: 1
                },
                Span {
                    from: 900,
                    to: 999,
                    times: 1
                }
            ]
        );
        // a whole read, and an object read by one ranged read alone: nothing to draw
        assert!(coverage(&run[3], &run).is_none());
        assert!(coverage(&run[0], &run[..1]).is_none());
        // an answer of no size said
        let mut star = range(5, 0, 9, 10);
        star.lists_mut().response_headers[0] = Header::new("Content-Range", "bytes 0-9/*");
        assert!(coverage(&star, [&star, &run[0]]).is_none());
    }
}
