//! What a replay tried, and what it did not: a store said to answer a
//! program alike is said so of the requests sent there, framed as they
//! were, and of nothing else.

use std::collections::{BTreeMap, HashMap};

use reqlog::Record;
use serde::Serialize;

use crate::phrase::{Phrase, en, p, plural};
use crate::replay::{Comparison, keep_header, original_of};

/// How an upload's body is framed and signed, by its `x-amz-content-sha256`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    /// Whole, its hash signed.
    Whole,
    /// Whole, its hash not said (`UNSIGNED-PAYLOAD`).
    Unsigned,
    /// `aws-chunked`, each chunk signed.
    SignedChunks,
    /// … and a signed checksum after them.
    SignedTrailer,
    /// `aws-chunked`, no chunk signed, a checksum after them.
    UnsignedTrailer,
    /// Not known: a log's request, or a framing sonde has no word for.
    Unknown,
}

impl Shape {
    fn by_word(word: &str) -> Shape {
        match word {
            "UNSIGNED-PAYLOAD" => Shape::Unsigned,
            "STREAMING-AWS4-HMAC-SHA256-PAYLOAD" => Shape::SignedChunks,
            "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER" => Shape::SignedTrailer,
            "STREAMING-UNSIGNED-PAYLOAD-TRAILER" => Shape::UnsignedTrailer,
            w if w.starts_with("STREAMING-") => Shape::Unknown,
            _ => Shape::Whole,
        }
    }

    /// As the client framed it.
    pub fn of(r: &Record) -> Shape {
        if let Some(w) = said(r, "x-amz-content-sha256") {
            return Shape::by_word(w);
        }
        // a presigned URL's payload is never signed
        let presigned = r
            .query()
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("X-Amz-Signature"));
        if presigned {
            Shape::Unsigned
        } else {
            Shape::Unknown
        }
    }

    /// As the store it was recorded on was sent it: sonde cannot sign a
    /// program's chunks again, and sends their payload unsigned.
    fn stored(r: &Record) -> Shape {
        match said(r, reqlog::SENT_HEADER) {
            Some(w) => Shape::by_word(w),
            None => Shape::of(r),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Shape::Whole => "whole",
            Shape::Unsigned => "unsigned",
            Shape::SignedChunks => "signed chunks",
            Shape::SignedTrailer => "signed chunks and trailer",
            Shape::UnsignedTrailer => "unsigned chunks and trailer",
            Shape::Unknown => "not known",
        }
    }
}

fn said<'a>(r: &'a Record, name: &str) -> Option<&'a str> {
    r.request_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn chunk_of(r: &Record) -> Option<u64> {
    said(r, reqlog::CHUNK_HEADER)?.parse().ok()
}

/// Whether a request carries an object's bytes.
pub fn uploads(r: &Record) -> bool {
    matches!(r.kind.as_str(), "PutObject" | "UploadPart")
}

/// The uploads of one kind framed one way, and how the store of the
/// recording and the replay's were sent them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Framed {
    pub kind: String,
    pub requests: usize,
    /// As the program sent them.
    pub program: Shape,
    /// As the recording's store was sent them.
    pub recorded: Shape,
    /// As the replay's store was sent them.
    pub replayed: Shape,
    /// The payload a chunk held, in bytes, where it was recorded; 0: one
    /// chunk of all of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunk_bytes: Option<u64>,
    /// Whether the replay's store was asked as the program asks.
    pub as_program: bool,
    pub says: String,
    pub says_text: Vec<Phrase>,
}

/// "3 PutObject in signed chunks of 64 KiB, as the program sends them", and
/// how the recording's store had them where that is not so.
fn framed_says(f: &Framed) -> Vec<Phrase> {
    let mut args = vec![
        ("n", f.requests.to_string()),
        ("kind", f.kind.clone()),
        ("was", f.program.word().into()),
        ("now", f.replayed.word().into()),
    ];
    let mut out = Vec::new();
    match f.chunk_bytes {
        _ if !f.as_program => out.push(p("tried.framed.not", &args)),
        Some(0) => out.push(p("tried.framed.one", &args)),
        Some(b) => {
            args.push(("size", sonde_fmt::bytes(b)));
            out.push(p("tried.framed.chunks", &args));
        }
        None => out.push(p("tried.framed.as", &args)),
    }
    if f.recorded != f.program {
        out.push(p(
            "tried.framed.recorded",
            &[("recorded", f.recorded.word().into())],
        ));
    }
    out
}

/// Something of the program's a replay did not try, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Untried {
    pub what: What,
    /// How many requests.
    pub requests: usize,
    pub says: String,
    pub says_text: Vec<Phrase>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    /// Requests not sent there.
    Requests,
    /// Uploads framed otherwise than the program frames them.
    Framing,
    /// Headers left out.
    Headers,
    /// Requests at once: a replay sends one at a time.
    Concurrency,
}

/// What a replay tried of a run, and what it did not.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tried {
    /// The run's requests.
    pub requests: usize,
    /// Those sent to the other store, their answers compared.
    pub compared: usize,
    /// Those of them answered otherwise there.
    pub differ: usize,
    pub framing: Vec<Framed>,
    pub untried: Vec<Untried>,
}

/// The headers a replay leaves out that it need not say: the signature's,
/// the framing's, a checksum reckoned again, and an SDK's own words.
fn left_silently(name: &str) -> bool {
    !name.starts_with("x-amz-")
        || (name.starts_with("x-amz-checksum-")
            && s3raw::checksum::Algorithm::from_header(name).is_some())
        || matches!(
            name,
            "x-amz-date"
                | "x-amz-content-sha256"
                | "x-amz-security-token"
                | "x-amz-decoded-content-length"
                | "x-amz-trailer"
                | "x-amz-sdk-checksum-algorithm"
                | "x-amz-user-agent"
                | "x-amz-te"
        )
}

/// The most requests in flight at one time.
fn at_once(records: &[Record]) -> usize {
    let mut ends: Vec<(i64, i32)> = Vec::with_capacity(records.len() * 2);
    for r in records {
        let from = r.time.timestamp_micros();
        let us = (r.latency_ms * 1000.0) as i64;
        if us > 0 {
            ends.push((from, 1));
            ends.push((from + us, -1));
        }
    }
    // one that ends as another begins was not beside it
    ends.sort_unstable();
    let (mut now, mut most) = (0i32, 0i32);
    for (_, d) in ends {
        now += d;
        most = most.max(now);
    }
    most as usize
}

/// What the replay `sent` tried of the run `original`, compared as `c`.
pub fn tried(original: &[Record], sent: &[Record], c: &Comparison) -> Tried {
    let by: HashMap<u64, &Record> = sent
        .iter()
        .filter_map(|r| original_of(r).map(|o| (o, r)))
        .collect();
    type Way = (String, Shape, Shape, Shape, Option<u64>, bool);
    let mut ways: BTreeMap<Way, usize> = BTreeMap::new();
    let mut headers: BTreeMap<String, usize> = BTreeMap::new();
    let mut without = 0;
    for o in original {
        let Some(r) = by.get(&o.id) else { continue };
        if uploads(o) {
            let (program, replayed) = (Shape::of(o), Shape::of(r));
            let chunk = chunk_of(o);
            // chunks of a size not recorded are cut as SDKs cut them
            let sized = chunk.is_some()
                || !matches!(
                    program,
                    Shape::SignedChunks | Shape::SignedTrailer | Shape::UnsignedTrailer
                )
                || o.request_bytes.get() == Some(0);
            let same = program != Shape::Unknown && program == replayed && sized;
            let way = (
                o.kind.to_string(),
                program,
                Shape::stored(o),
                replayed,
                chunk,
                same,
            );
            *ways.entry(way).or_default() += 1;
        }
        let mut any = false;
        for h in o.request_headers() {
            let n = h.name.to_ascii_lowercase();
            if !keep_header(&n) && !left_silently(&n) {
                *headers.entry(n).or_default() += 1;
                any = true;
            }
        }
        without += usize::from(any);
    }
    let framing: Vec<Framed> = ways
        .into_iter()
        .map(
            |((kind, program, recorded, replayed, chunk_bytes, as_program), requests)| Framed {
                says: String::new(),
                says_text: Vec::new(),
                kind,
                requests,
                program,
                recorded,
                replayed,
                chunk_bytes,
                as_program,
            },
        )
        .map(|mut f| {
            f.says_text = framed_says(&f);
            f.says = en(&f.says_text);
            f
        })
        .collect();
    let mut untried = Vec::new();
    let mut add = |what, requests, phrase: Phrase| {
        let says_text = vec![phrase];
        untried.push(Untried {
            what,
            requests,
            says: en(&says_text),
            says_text,
        });
    };
    for (why, n) in &c.unmatched {
        let args = [
            ("n", n.to_string()),
            ("s", plural(*n)),
            ("why", why.clone()),
        ];
        add(What::Requests, *n, p("tried.requests", &args));
    }
    for f in framing.iter().filter(|f| !f.as_program) {
        let mut args = vec![
            ("n", f.requests.to_string()),
            ("s", plural(f.requests)),
            ("kind", f.kind.clone()),
        ];
        let key = if f.program == Shape::Unknown {
            "tried.framing.unknown"
        } else if f.program == f.replayed {
            "tried.framing.size"
        } else {
            args.push(("was", f.program.word().into()));
            args.push(("now", f.replayed.word().into()));
            "tried.framing.changed"
        };
        add(What::Framing, f.requests, p(key, &args));
    }
    if without > 0 {
        let names = headers.keys().cloned().collect::<Vec<_>>().join(", ");
        let args = [
            ("n", without.to_string()),
            ("s", plural(without)),
            ("names", names),
        ];
        add(What::Headers, without, p("tried.headers", &args));
    }
    let most = at_once(original);
    if most > 1 && c.compared > 1 {
        let args = [("most", most.to_string())];
        add(What::Concurrency, c.compared, p("tried.atOnce", &args));
    }
    Tried {
        requests: original.len(),
        compared: c.compared,
        differ: c.differ(),
        framing,
        untried,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::{compare, replay_tag};
    use reqlog::Header;

    fn put(id: u64, headers: &[(&str, &str)]) -> Record {
        let mut r = Record {
            id,
            kind: "PutObject".into(),
            method: "PUT".into(),
            bucket: Some("b".into()),
            key: Some("k".into()),
            status: Some(200),
            request_bytes: Some(20_000).into(),
            latency_ms: 5.0,
            ..Default::default()
        };
        r.lists_mut().request_headers = headers.iter().map(|(k, v)| Header::new(k, v)).collect();
        r
    }

    fn again(of: u64, headers: &[(&str, &str)]) -> Record {
        let mut r = put(100 + of, headers);
        r.rare_mut().job = Some(replay_tag(of));
        r
    }

    const SHA: &str = "x-amz-content-sha256";
    const SIGNED: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD";

    #[test]
    fn framing_tried_as_the_program_does_is_told_from_framing_that_was_not() {
        let (sent, chunk) = (reqlog::SENT_HEADER, reqlog::CHUNK_HEADER);
        let run = [
            put(
                1,
                &[(SHA, SIGNED), (sent, "UNSIGNED-PAYLOAD"), (chunk, "8192")],
            ),
            // recorded before chunks' sizes were
            put(2, &[(SHA, SIGNED)]),
            put(3, &[]),
        ];
        let there = [
            again(1, &[(SHA, SIGNED)]),
            again(2, &[(SHA, SIGNED)]),
            again(3, &[(SHA, "abc")]),
        ];
        let t = tried(&run, &there, &compare(&run, &there, &[]));
        let of = |shape, chunk| {
            let found = |f: &&Framed| f.program == shape && f.chunk_bytes == chunk;
            t.framing.iter().find(found).unwrap()
        };
        let kept = of(Shape::SignedChunks, Some(8192));
        assert!(kept.as_program);
        assert_eq!(kept.recorded, Shape::Unsigned);
        assert_eq!(
            kept.says,
            "1 PutObject: signed chunks of 8.0 KiB, as the program sends them (the recording's store was sent them unsigned)"
        );
        assert!(!of(Shape::SignedChunks, None).as_program);
        assert!(!of(Shape::Unknown, None).as_program);
        let framing = t.untried.iter().filter(|u| u.what == What::Framing);
        assert_eq!(framing.count(), 2, "{:?}", t.untried);
    }

    #[test]
    fn what_was_left_out_is_said() {
        let run = [
            put(1, &[(SHA, "abc"), ("x-amz-acl", "private")]),
            put(2, &[(SHA, "abc")]),
            put(3, &[(SHA, "abc")]),
        ];
        let there = [again(1, &[(SHA, "abc")]), again(3, &[(SHA, "abc")])];
        let left = crate::replay::Replayed {
            original: 2,
            replay: None,
            skipped: Some("names a version of the original endpoint".into()),
        };
        let t = tried(&run, &there, &compare(&run, &there, &[left]));
        assert_eq!((t.requests, t.compared), (3, 2));
        let says = |w| {
            let one = t.untried.iter().find(|u| u.what == w);
            one.map(|u| u.says.as_str()).unwrap_or("")
        };
        assert!(says(What::Requests).contains("names a version"), "{t:?}");
        assert!(says(What::Headers).contains("x-amz-acl"), "{t:?}");
        assert!(says(What::Concurrency).contains("up to 3"), "{t:?}");
    }
}
