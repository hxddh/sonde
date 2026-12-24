//! How an upload's body is framed: whole and unsigned, or `aws-chunked`,
//! its chunks signed or not, with a checksum after them or none, in chunks
//! of several sizes. A store may take one and refuse the next, and an SDK
//! picks between them by the protocol and the body, not by the program.

use async_trait::async_trait;
use bytes::Bytes;
use s3raw::checksum::Algorithm;
use s3raw::{Body, Chunked, S3Request};

use super::meta;
use crate::cx::data;
use crate::model::{Category, Judgement, ProbeMeta, Step, Steps, Verdict};
use crate::phrase::ph;
use crate::{Probe, ProbeCx};

pub fn probes() -> Vec<Box<dyn Probe>> {
    vec![
        Box::new(Framing("framing.unsigned")),
        Box::new(Framing("framing.signed-chunks")),
        Box::new(Framing("framing.signed-trailer")),
        Box::new(Framing("framing.empty")),
        Box::new(ChunkSizes),
        Box::new(Part),
    ]
}

/// What SDKs cut a body into, and what S3 recommends at least.
const USUAL: usize = 64 << 10;
/// The sizes tried of the chunks before the last, largest first.
const SIZES: [usize; 5] = [USUAL, 16 << 10, 8 << 10, 4 << 10, 1 << 10];

fn signed(data: Bytes, chunk: usize) -> Body {
    Body::Chunked(Chunked {
        data,
        chunk,
        signed: true,
        ..Default::default()
    })
}

fn upload(cx: &ProbeCx, key: &str, body: Body) -> S3Request {
    S3Request::new("PutObject", http::Method::PUT)
        .bucket(&cx.bucket)
        .key(key)
        .body(body)
}

/// Reads `key` back and notes whether it holds `sent` (`same`), or how
/// many bytes it does hold, as step `{label}-stored`.
async fn stored(cx: &ProbeCx, label: &str, key: &str, sent: &[u8]) {
    let got = cx.get(&format!("{label}-get"), key, &[]).await;
    let said = match got {
        Some(r) if r.is_success() && r.body[..] == *sent => "same".to_string(),
        Some(r) if r.is_success() => r.body.len().to_string(),
        _ => "unread".into(),
    };
    cx.note(&format!("{label}-stored"), said);
}

/// The verdict on one framing: taken and stored as its payload, taken and
/// stored as something else, or refused.
fn judged(s: &Steps, put: &Step, label: &str) -> Judgement {
    if let Some(j) = super::write_refused(s, &[&put.label]) {
        return j;
    }
    if !put.ok() {
        return Judgement::say(
            Verdict::Unsupported,
            ph!("judge.framing.refused", p1 = put.describe()),
            s,
        );
    }
    match s.at(&format!("{label}-stored")).body.as_str() {
        "same" => Judgement::say(Verdict::Pass, ph!("judge.framing.pass"), s),
        "unread" => Judgement::say(
            Verdict::Error,
            ph!(
                "judge.framing.unread",
                p1 = s.at(&format!("{label}-get")).describe()
            ),
            s,
        ),
        n => Judgement::say(Verdict::Fail, ph!("judge.framing.kept", n = n), s),
    }
}

/// One framing of a body of two chunks (or of none), by the probe's id.
struct Framing(&'static str);

#[async_trait]
impl Probe for Framing {
    fn meta(&self) -> ProbeMeta {
        meta(self.0, Category::Framing, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let sent = match self.0 {
            "framing.empty" => Bytes::new(),
            _ => data(USUAL + 1000, 11),
        };
        let body = match self.0 {
            "framing.unsigned" => Body::Unsigned(sent.clone()),
            "framing.signed-trailer" => Body::Chunked(Chunked {
                data: sent.clone(),
                chunk: USUAL,
                signed: true,
                trailer: Some((Algorithm::Crc32.header(), Algorithm::Crc32.compute(&sent))),
                ..Default::default()
            }),
            _ => signed(sent.clone(), USUAL),
        };
        let k = cx.key("framed");
        let put = cx.send("put", upload(cx, &k, body)).await;
        if put.is_some_and(|r| r.is_success()) {
            stored(cx, "put", &k, &sent).await;
        }
    }
    fn judge(&self, s: &Steps) -> Judgement {
        judged(s, &s.at("put"), "put")
    }
}

/// The smallest chunk a store takes before the last: looked for, and said;
/// S3 documents none a store must hold to, so only the usual size judges.
struct ChunkSizes;

fn size_label(n: usize) -> String {
    format!("chunk-{n}")
}

#[async_trait]
impl Probe for ChunkSizes {
    fn meta(&self) -> ProbeMeta {
        meta("framing.chunk-size", Category::Framing, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        for n in SIZES {
            let label = size_label(n);
            let sent = data(2 * n + 100, 13);
            let k = cx.key(&label);
            let r = cx
                .send(&label, upload(cx, &k, signed(sent.clone(), n)))
                .await;
            if !r.is_some_and(|r| r.is_success()) {
                break;
            }
            stored(cx, &label, &k, &sent).await;
        }
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let label = size_label(USUAL);
        let usual = judged(s, &s.at(&label), &label);
        if usual.verdict != Verdict::Pass {
            return usual;
        }
        let same = |n: &usize| s.at(&format!("{}-stored", size_label(*n))).body == "same";
        let least = SIZES
            .iter()
            .copied()
            .take_while(same)
            .last()
            .unwrap_or(USUAL);
        let next = SIZES
            .iter()
            .find(|n| **n < least)
            .map(|n| s.at(&size_label(*n)));
        let least = least >> 10;
        match next {
            None => Judgement::say(
                Verdict::Pass,
                ph!("judge.framing.chunk-size.all", kib = least),
                s,
            ),
            // taken, and stored as something else
            Some(n) if n.ok() => Judgement::say(
                Verdict::Fail,
                ph!(
                    "judge.framing.chunk-size.kept",
                    kib = least,
                    p1 = n.describe()
                ),
                s,
            ),
            Some(n) => Judgement::say(
                Verdict::Pass,
                ph!(
                    "judge.framing.chunk-size.least",
                    kib = least,
                    p1 = n.describe()
                ),
                s,
            ),
        }
    }
}

/// A part of a multipart upload in signed chunks: another path through a
/// store than an object's.
struct Part;

#[async_trait]
impl Probe for Part {
    fn meta(&self) -> ProbeMeta {
        meta("framing.part", Category::Framing, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("part");
        let Some(id) = cx.create_upload("create", &k, &[]).await else {
            return;
        };
        let sent = data(USUAL + 1000, 17);
        let part = S3Request::new("UploadPart", http::Method::PUT)
            .bucket(&cx.bucket)
            .key(&k)
            .query("partNumber", "1")
            .query("uploadId", &id)
            .body(signed(sent.clone(), USUAL));
        let put = cx.send("part", part).await;
        let etag = put
            .filter(|r| r.is_success())
            .and_then(|r| r.header("etag").map(str::to_string));
        let Some(etag) = etag else {
            let _ = cx.client.abort_multipart_upload(&cx.bucket, &k, &id).await;
            return;
        };
        cx.complete("complete", &k, &id, &[(1, etag, None)], &[])
            .await;
        stored(cx, "part", &k, &sent).await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        if let Some(j) = super::setup_failed(s, &["create"]) {
            return j;
        }
        judged(s, &s.at("part"), "part")
    }
}
