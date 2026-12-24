//! What S3 refuses, and how a store answers the same request: whether it
//! refuses it, with the same status and error code (what a client decides
//! by: whether to retry, sign again, or give up), and whether anything was
//! stored all the same. Messages are never compared: every store words its
//! own. Every request here is well-formed HTTP, its length said once.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use s3raw::checksum::Algorithm;
use s3raw::{Body, Chunked, Credentials, S3Request, StaticProvider};

use super::meta;
use crate::cx::data;
use crate::model::{Category, Judgement, ProbeMeta, Step, Steps, Verdict};
use crate::phrase::ph;
use crate::{Probe, ProbeCx};

/// One request S3 refuses: its step's label, and S3's status and code.
type Case = (&'static str, u16, &'static str);

pub fn probes() -> Vec<Box<dyn Probe>> {
    ALL.iter()
        .map(|(id, cases)| Box::new(Refusal { id, cases }) as Box<dyn Probe>)
        .collect()
}

const ALL: &[(&str, &[Case])] = &[
    (
        "refuse.credentials",
        &[
            ("wrong-secret", 403, "SignatureDoesNotMatch"),
            ("unknown-key", 403, "InvalidAccessKeyId"),
        ],
    ),
    (
        "refuse.payload-hash",
        &[("another-hash", 400, "XAmzContentSHA256Mismatch")],
    ),
    (
        "refuse.content-md5",
        &[
            ("another-md5", 400, "BadDigest"),
            ("malformed-md5", 400, "InvalidDigest"),
        ],
    ),
    (
        "refuse.chunk-signature",
        &[("forged-chunk", 403, "SignatureDoesNotMatch")],
    ),
    (
        "refuse.trailing-checksum",
        &[("another-trailer", 400, "BadDigest")],
    ),
    (
        "refuse.missing",
        &[
            ("no-key", 404, "NoSuchKey"),
            ("no-bucket", 404, "NoSuchBucket"),
            ("no-upload", 404, "NoSuchUpload"),
        ],
    ),
    (
        "refuse.arguments",
        &[
            ("max-keys", 400, "InvalidArgument"),
            ("part-number", 400, "InvalidArgument"),
            ("malformed-xml", 400, "MalformedXML"),
        ],
    ),
];

struct Refusal {
    id: &'static str,
    cases: &'static [Case],
}

fn req(op: &str, method: http::Method, cx: &ProbeCx, key: &str) -> S3Request {
    S3Request::new(op, method).bucket(&cx.bucket).key(key)
}

/// Sends an upload S3 refuses as step `label`, then looks whether it was
/// stored all the same (step `{label}-after`).
async fn upload(cx: &ProbeCx, label: &str, body: Body, headers: &[(&str, &str)]) {
    let k = cx.key(label);
    let mut put = req("PutObject", http::Method::PUT, cx, &k).body(body);
    for (n, v) in headers {
        put = put.header(n, *v);
    }
    cx.send(label, put).await;
    cx.head(&format!("{label}-after"), &k, &[]).await;
}

async fn ask(cx: &ProbeCx, label: &str) {
    let small = || data(1000, 19);
    match label {
        "wrong-secret" | "unknown-key" => {
            let k = cx.key("there");
            let own = cx.client.credentials().await.ok().flatten();
            let Some(own) = own else {
                cx.note("unsigned", "no credentials");
                return;
            };
            let creds = if label == "wrong-secret" {
                let token = own.session_token.as_ref().map(|t| t.expose().to_string());
                Credentials::new(
                    &own.access_key_id,
                    "sonde-probe-wrong-secret",
                    token.as_deref(),
                )
            } else {
                Credentials::new("AKIASONDEPROBENOSUCH", "sonde-probe-wrong-secret", None)
            };
            let c = cx
                .client
                .with_credentials(Arc::new(StaticProvider(Some(creds))));
            let get = req("GetObject", http::Method::GET, cx, &k).no_retry();
            cx.record(label, c.send_raw(get).await);
        }
        "another-hash" => upload(cx, label, Body::Misnamed(small()), &[]).await,
        "another-md5" => {
            let md5 = Algorithm::Md5.compute(b"another body");
            upload(cx, label, Body::Bytes(small()), &[("content-md5", &md5)]).await;
        }
        "malformed-md5" => {
            let md5 = [("content-md5", "not-a-digest")];
            upload(cx, label, Body::Bytes(small()), &md5).await;
        }
        "forged-chunk" => {
            let body = Chunked {
                data: data(65_000, 23),
                signed: true,
                forged: true,
                ..Default::default()
            };
            upload(cx, label, Body::Chunked(body), &[]).await;
        }
        "another-trailer" => {
            let crc = Algorithm::Crc32.compute(b"another body");
            let body = Chunked {
                data: small(),
                trailer: Some((Algorithm::Crc32.header(), crc)),
                ..Default::default()
            };
            upload(cx, label, Body::Chunked(body), &[]).await;
        }
        "no-key" => {
            cx.get(label, &cx.key("never-written"), &[]).await;
        }
        "no-bucket" => {
            // (a name no one has: hashed from this run's own prefix)
            let hash = s3raw::sigv4::sha256_hex(cx.prefix.as_bytes());
            let list = S3Request::new("ListObjectsV2", http::Method::GET)
                .bucket(&format!("sonde-probe-none-{}", &hash[..20]))
                .query("list-type", "2");
            cx.send(label, list).await;
        }
        "no-upload" => {
            let list = req("ListParts", http::Method::GET, cx, &cx.key("never-written"))
                .query("uploadId", "sonde-probe-no-such-upload");
            cx.send(label, list).await;
        }
        "max-keys" => {
            let list = S3Request::new("ListObjectsV2", http::Method::GET)
                .bucket(&cx.bucket)
                .query("list-type", "2")
                .query("prefix", &cx.prefix)
                .query("max-keys", "many");
            cx.send(label, list).await;
        }
        "part-number" => {
            let k = cx.key("part-number");
            let Some(id) = cx.create_upload("create", &k, &[]).await else {
                return;
            };
            let part = req("UploadPart", http::Method::PUT, cx, &k)
                .query("partNumber", "10001")
                .query("uploadId", &id)
                .body(small());
            cx.send(label, part).await;
            let _ = cx.client.abort_multipart_upload(&cx.bucket, &k, &id).await;
        }
        "malformed-xml" => {
            let doc = Bytes::from_static(b"<Delete><Object><Key>");
            let md5 = Algorithm::Md5.compute(&doc);
            let delete = S3Request::new("DeleteObjects", http::Method::POST)
                .bucket(&cx.bucket)
                .query("delete", "")
                .header("content-md5", md5)
                .body(doc);
            cx.send(label, delete).await;
        }
        other => unreachable!("{other}: no request of that name"),
    }
}

#[async_trait]
impl Probe for Refusal {
    fn meta(&self) -> ProbeMeta {
        meta(self.id, Category::Refusals, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        if self.id == "refuse.credentials" {
            cx.put("put", &cx.key("there"), "x", &[]).await;
        }
        for (label, ..) in self.cases {
            ask(cx, label).await;
        }
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let setup: Vec<&str> = ["put", "create"]
            .into_iter()
            .filter(|l| s.get(l).is_some())
            .collect();
        if let Some(j) = super::setup_failed(s, &setup) {
            return j;
        }
        if s.get("unsigned").is_some() {
            return Judgement::say(Verdict::Skipped, ph!("judge.refuse.unsigned"), s);
        }
        let mut worst: Option<Judgement> = None;
        let rank = |v: Verdict| match v {
            Verdict::Pass => 0,
            Verdict::Differs => 1,
            Verdict::Unsupported => 2,
            Verdict::Error => 3,
            _ => 4,
        };
        for case in self.cases {
            let j = one(s, case);
            if worst
                .as_ref()
                .is_none_or(|w| rank(j.verdict) > rank(w.verdict))
            {
                worst = Some(j);
            }
        }
        worst.unwrap_or_else(|| Judgement::say(Verdict::Skipped, ph!("judge.refuse.unsigned"), s))
    }
}

/// The verdict on one request S3 refuses.
fn one(s: &Steps, (label, status, code): &Case) -> Judgement {
    let got = s.at(label);
    let want = format!("{status} {code}");
    let after = s.get(&format!("{label}-after"));
    let kept = after.is_some_and(Step::ok);
    // a store without the framing a refusal is asked in cannot be asked
    let framed = matches!(*label, "forged-chunk" | "another-trailer");
    let (verdict, says) = if got.status.is_none() {
        (
            Verdict::Error,
            ph!("judge.refuse.no-answer", p1 = got.describe()),
        )
    } else if got.ok() {
        let says = ph!("judge.refuse.accepted", p1 = got.describe(), want = want);
        (Verdict::Fail, says)
    } else if kept {
        (Verdict::Fail, ph!("judge.refuse.kept", p1 = got.describe()))
    } else if framed && got.not_implemented() {
        let says = ph!("judge.framing.refused", p1 = got.describe());
        (Verdict::Unsupported, says)
    } else if got.is(*status) && got.code.as_deref() == Some(*code) {
        (Verdict::Pass, ph!("judge.refuse.pass"))
    } else if got.status.is_some_and(|s| s >= 500) {
        // a client takes it for the store's trouble, and tries again
        let says = ph!("judge.refuse.retried", p1 = got.describe(), want = want);
        (Verdict::Differs, says)
    } else {
        let says = ph!("judge.refuse.differs", p1 = got.describe(), want = want);
        (Verdict::Differs, says)
    };
    Judgement::say(verdict, says, s)
}
