use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use md5::Digest as _;

use super::meta;
use crate::Probe;
use crate::cx::{ProbeCx, data};
use crate::model::{Category, Judgement, Needs, ProbeMeta, Steps, Verdict};
use crate::phrase::ph;

pub fn probes() -> Vec<Box<dyn Probe>> {
    vec![
        Box::new(PresignExpiry),
        Box::new(ClockSkew),
        Box::new(MetadataLimit),
        Box::new(VersionIdFormat),
        Box::new(ObjectLock),
        Box::new(SseC),
        Box::new(ExpressAppend),
        Box::new(ExpressRename),
    ]
}

pub struct PresignExpiry;

#[async_trait]
impl Probe for PresignExpiry {
    fn meta(&self) -> ProbeMeta {
        meta("presign.expiry", Category::Presign, &[Needs::Slow])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("presign");
        let put = cx.put("put", &k, "presigned", &[]).await;
        // the store's clock, from its Date header: the URL expires by it
        let skew = put
            .as_ref()
            .and_then(|r| r.header("date"))
            .and_then(|d| chrono::DateTime::parse_from_rfc2822(d).ok())
            .map(|d| (d.with_timezone(&chrono::Utc) - chrono::Utc::now()).num_seconds());
        let Some((valid, wait)) = presign_timing(skew) else {
            cx.note(
                "clock",
                format!(
                    "the store's clock differs from this one by {} s",
                    skew.unwrap_or(0)
                ),
            );
            return;
        };
        let Ok(url) = cx.client.presign("GET", &cx.bucket, &k, valid, &[]).await else {
            cx.note("presign", "no credentials");
            return;
        };
        cx.record(
            "fresh",
            cx.client
                .send_url("GetObject (presigned)", http::Method::GET, &url)
                .await,
        );
        tokio::time::sleep(Duration::from_secs(wait)).await;
        cx.record(
            "expired",
            cx.client
                .send_url("GetObject (presigned)", http::Method::GET, &url)
                .await,
        );
        if let Ok(long) = cx.client.presign("GET", &cx.bucket, &k, 604_800, &[]).await {
            let long = long.replace("X-Amz-Expires=604800", "X-Amz-Expires=604801");
            cx.record(
                "too-long",
                cx.client
                    .send_url("GetObject (presigned)", http::Method::GET, &long)
                    .await,
            );
        }
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let (fresh, expired, long) = (s.at("fresh"), s.at("expired"), s.at("too-long"));
        if let Some(j) = super::setup_failed(s, &["put"]) {
            return j;
        }
        if let Some(clock) = s.get("clock") {
            return Judgement::say(
                Verdict::Error,
                ph!("judge.presign.expiry.error", p1 = clock.body),
                s,
            );
        }
        if !fresh.ok() {
            return Judgement::say(
                Verdict::Fail,
                ph!("judge.presign.expiry.fail", p1 = fresh.describe()),
                s,
            );
        }
        if expired.ok() {
            return Judgement::say(Verdict::Fail, ph!("judge.presign.expiry.fail.2"), s);
        }
        if expired.is(403) && (long.is(400) || long.is(403)) {
            Judgement::say(Verdict::Pass, ph!("judge.presign.expiry.pass"), s)
        } else if expired.is(403) {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.presign.expiry.differs",
                    p1 = crate::model::status_text(long.status)
                ),
                s,
            )
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.presign.expiry.differs.2",
                    p1 = crate::model::status_text(expired.status)
                ),
                s,
            )
        }
    }
}

/// How long the presigned URL is valid and how long to wait before it
/// must have expired, in seconds, given how far the store's clock is ahead
/// of this one (`None`: unknown). The URL is signed with this clock and
/// expires by the store's, so a store `d` seconds ahead sees it `d` seconds
/// old at once: the validity grows by `d`, the wait by `-d`. Either way
/// about 8 seconds of real validity (a rate limit may delay the first use)
/// and 3 of margin past the expiry. `None` when the clocks are too far
/// apart to time anything.
fn presign_timing(store_ahead: Option<i64>) -> Option<(u64, u64)> {
    const LIVE: i64 = 8;
    const MARGIN: i64 = 3;
    match store_ahead {
        // unknown: a longer validity and wait absorb a few seconds either way
        None => Some((10, 15)),
        Some(d) if d.abs() > 45 => None,
        Some(d) => Some(((LIVE + d.max(0)) as u64, (LIVE + MARGIN - d.min(0)) as u64)),
    }
}

pub struct ClockSkew;

#[async_trait]
impl Probe for ClockSkew {
    fn meta(&self) -> ProbeMeta {
        meta("presign.clock-skew", Category::Presign, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("skew");
        cx.put("put", &k, "x", &[]).await;
        for (label, secs) in [
            ("ahead-5m", 300),
            ("ahead-20m", 1200),
            ("behind-20m", -1200),
        ] {
            let c = cx.client.with_clock_skew(secs);
            let r = c
                .send_raw(
                    s3raw::S3Request::new("HeadObject", http::Method::HEAD)
                        .bucket(&cx.bucket)
                        .key(&k)
                        .no_retry(),
                )
                .await;
            cx.record(label, r);
        }
        let c = cx.client.with_clock_skew(1200);
        let r = c
            .send_raw(
                s3raw::S3Request::new("GetObject", http::Method::GET)
                    .bucket(&cx.bucket)
                    .key(&k)
                    .no_retry(),
            )
            .await;
        cx.record("ahead-20m-get", r);
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let (small, big, behind, get) = (
            s.at("ahead-5m"),
            s.at("ahead-20m"),
            s.at("behind-20m"),
            s.at("ahead-20m-get"),
        );
        if let Some(j) = super::setup_failed(s, &["put"]) {
            return j;
        }
        if !small.ok() {
            return Judgement::say(
                Verdict::Differs,
                ph!("judge.presign.clock-skew.differs", p1 = small.describe()),
                s,
            );
        }
        if big.ok() || behind.ok() {
            return Judgement::say(
                Verdict::Differs,
                ph!("judge.presign.clock-skew.differs.2"),
                s,
            );
        }
        if get.code.as_deref() == Some("RequestTimeTooSkewed") {
            Judgement::say(Verdict::Pass, ph!("judge.presign.clock-skew.pass"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.presign.clock-skew.differs.3",
                    p1 = crate::model::status_text(get.status),
                    p2 = crate::model::or_none(get.code.as_deref())
                ),
                s,
            )
        }
    }
}

pub struct MetadataLimit;

#[async_trait]
impl Probe for MetadataLimit {
    fn meta(&self) -> ProbeMeta {
        meta("meta.size-limit", Category::Metadata, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let small = "v".repeat(1900);
        let big = "v".repeat(2150);
        cx.put(
            "under",
            &cx.key("meta-under"),
            "x",
            &[("x-amz-meta-m", small.as_str())],
        )
        .await;
        cx.head("head", &cx.key("meta-under"), &[]).await;
        cx.put(
            "over",
            &cx.key("meta-over"),
            "x",
            &[("x-amz-meta-m", big.as_str())],
        )
        .await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let (under, head, over) = (s.at("under"), s.at("head"), s.at("over"));
        if let Some(j) = super::write_refused(s, &["under"]) {
            return j;
        }
        if !under.ok() {
            return Judgement::say(
                Verdict::Differs,
                ph!("judge.meta.size-limit.differs", p1 = under.describe()),
                s,
            );
        }
        if head.header("x-amz-meta-m").map(|v| v.len()) != Some(1900) {
            return Judgement::say(Verdict::Fail, ph!("judge.meta.size-limit.fail"), s);
        }
        if over.ok() {
            Judgement::say(Verdict::Differs, ph!("judge.meta.size-limit.differs.2"), s)
        } else if over.code.as_deref() == Some("MetadataTooLarge") {
            Judgement::say(Verdict::Pass, ph!("judge.meta.size-limit.pass"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.meta.size-limit.differs.3",
                    p1 = crate::model::status_text(over.status),
                    p2 = crate::model::or_none(over.code.as_deref())
                ),
                s,
            )
        }
    }
}

pub struct VersionIdFormat;

/// Whether a version id is what S3 promises of one: an opaque string that
/// is URL-ready (letters, digits, `-`, `.`, `_`, `~`) and at most 1,024
/// bytes long. Its shape beyond that is the store's own.
pub fn version_id_is_opaque(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 1024
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// What a version id looks like: a note for the reader, not a verdict.
pub fn version_id_shape(id: &str) -> &'static str {
    if id == "null" {
        "null"
    } else if id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        "aws-like (32 URL-safe characters)"
    } else if id.len() == 36 && id.chars().filter(|c| *c == '-').count() == 4 {
        "uuid"
    } else if id.bytes().all(|b| b.is_ascii_digit()) {
        "numeric"
    } else {
        "other"
    }
}

#[async_trait]
impl Probe for VersionIdFormat {
    fn meta(&self) -> ProbeMeta {
        meta(
            "version.id-format",
            Category::Versioning,
            &[Needs::TempBucket],
        )
    }
    async fn run(&self, cx: &ProbeCx) {
        let Some(b) = cx.temp_bucket("create-bucket", false).await else {
            return;
        };
        cx.record(
            "enable",
            cx.client.put_bucket_versioning(&b, "Enabled").await,
        );
        let mut ids = vec![];
        for i in 0..2 {
            let r = cx
                .client
                .put_object(&b, "k", bytes::Bytes::from(format!("{i}")), &[])
                .await;
            if let Some(r) = cx.record(&format!("put-{i}"), r) {
                ids.push(r.header("x-amz-version-id").unwrap_or("").to_string());
            }
        }
        cx.note("ids", ids.join(" "));
    }
    fn judge(&self, s: &Steps) -> Judgement {
        if s.get("create-bucket").is_none() {
            return Judgement::say(Verdict::Skipped, ph!("judge.version.id-format.skipped"), s);
        }
        if !s.at("create-bucket").ok() {
            return Judgement::say(Verdict::Error, ph!("judge.version.id-format.error"), s);
        }
        if !s.at("enable").ok() {
            return Judgement::say(
                Verdict::Unsupported,
                ph!("judge.version.id-format.unsupported"),
                s,
            );
        }
        let ids: Vec<String> = s
            .at("ids")
            .body
            .split(' ')
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect();
        if ids.len() < 2 || ids.iter().any(|i| i.is_empty()) {
            return Judgement::say(Verdict::Fail, ph!("judge.version.id-format.fail"), s);
        }
        if ids[0] == ids[1] {
            return Judgement::say(Verdict::Fail, ph!("judge.version.id-format.fail.2"), s);
        }
        // an id is opaque: a UUID or a number is as good as AWS's 32
        // characters, and its shape is said, not judged
        let mut j = match ids.iter().find(|i| !version_id_is_opaque(i)) {
            None => Judgement::say(
                Verdict::Pass,
                ph!(
                    "judge.version.id-format.pass",
                    shape = version_id_shape(&ids[0])
                ),
                s,
            ),
            Some(id) => Judgement::say(
                Verdict::Differs,
                ph!("judge.version.id-format.differs", p1 = id),
                s,
            ),
        };
        j.observe(ph!("obs.ids", ids = ids.join(", ")));
        j
    }
}

pub struct ObjectLock;

#[async_trait]
impl Probe for ObjectLock {
    fn meta(&self) -> ProbeMeta {
        meta("lock.retention", Category::ObjectLock, &[Needs::TempBucket])
    }
    async fn run(&self, cx: &ProbeCx) {
        let Some(b) = cx.temp_bucket("create-bucket", true).await else {
            return;
        };
        let until = (chrono::Utc::now() + chrono::Duration::days(1))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let body = bytes::Bytes::from_static(b"locked");
        let md5 = base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(&body));
        let r = cx
            .client
            .put_object(
                &b,
                "locked",
                body,
                &[
                    ("x-amz-object-lock-mode", "GOVERNANCE"),
                    ("x-amz-object-lock-retain-until-date", until.as_str()),
                    ("content-md5", md5.as_str()),
                ],
            )
            .await;
        let version = cx
            .record("put-locked", r)
            .and_then(|r| r.header("x-amz-version-id").map(String::from));
        cx.send(
            "get-retention",
            s3raw::S3Request::new("GetObjectRetention", http::Method::GET)
                .bucket(&b)
                .key("locked")
                .query("retention", ""),
        )
        .await;
        if let Some(v) = version {
            cx.send(
                "delete-version",
                s3raw::S3Request::new("DeleteObject", http::Method::DELETE)
                    .bucket(&b)
                    .key("locked")
                    .query("versionId", v.as_str()),
            )
            .await;
            cx.note("version", v);
        }
    }
    fn judge(&self, s: &Steps) -> Judgement {
        if s.get("create-bucket").is_none() {
            return Judgement::say(Verdict::Skipped, ph!("judge.lock.retention.skipped"), s);
        }
        let (create, put, ret, del) = (
            s.at("create-bucket"),
            s.at("put-locked"),
            s.at("get-retention"),
            s.at("delete-version"),
        );
        if !create.ok() {
            return Judgement::say(
                Verdict::Unsupported,
                ph!("judge.lock.retention.unsupported", p1 = create.describe()),
                s,
            );
        }
        if !put.ok() {
            return Judgement::say(
                Verdict::Unsupported,
                ph!("judge.lock.retention.unsupported.2", p1 = put.describe()),
                s,
            );
        }
        if del.ok() {
            return Judgement::say(Verdict::Fail, ph!("judge.lock.retention.fail"), s);
        }
        if del.is(403) && ret.ok() && ret.body.contains("GOVERNANCE") {
            Judgement::say(Verdict::Pass, ph!("judge.lock.retention.pass"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.lock.retention.differs",
                    p1 = crate::model::status_text(del.status),
                    p2 = crate::model::status_text(ret.status)
                ),
                s,
            )
        }
    }
}

pub struct SseC;

#[async_trait]
impl Probe for SseC {
    fn meta(&self) -> ProbeMeta {
        meta("sse-c", Category::Encryption, &[Needs::Https])
    }
    async fn run(&self, cx: &ProbeCx) {
        let key = [7u8; 32];
        let wrong = [8u8; 32];
        let b64 = |k: &[u8]| base64::engine::general_purpose::STANDARD.encode(k);
        let md5 = |k: &[u8]| base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(k));
        let (k64, kmd5, w64, wmd5) = (b64(&key), md5(&key), b64(&wrong), md5(&wrong));
        let hs = |k: &str, m: &str| {
            vec![
                (
                    "x-amz-server-side-encryption-customer-algorithm".to_string(),
                    "AES256".to_string(),
                ),
                (
                    "x-amz-server-side-encryption-customer-key".to_string(),
                    k.to_string(),
                ),
                (
                    "x-amz-server-side-encryption-customer-key-md5".to_string(),
                    m.to_string(),
                ),
            ]
        };
        let k = cx.key("ssec");
        let right = hs(&k64, &kmd5);
        let right_ref: Vec<(&str, &str)> = right
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        cx.note("https", cx.https.to_string());
        let put = cx.put("put", &k, "secret", &right_ref).await;
        // refused as no access: a bucket that blocks SSE-C (S3's default for
        // new buckets since April 2026) answers so, as one that may not be
        // written at all does. A plain write and the bucket's encryption
        // setting (`BlockedEncryptionTypes`) tell them apart
        if put.as_ref().is_some_and(|r| r.status == 403) {
            cx.put("plain-put", &cx.key("ssec-plain"), "plain", &[])
                .await;
            cx.send(
                "encryption",
                s3raw::S3Request::new("GetBucketEncryption", http::Method::GET)
                    .bucket(&cx.bucket)
                    .query("encryption", ""),
            )
            .await;
        }
        cx.get("no-key", &k, &[]).await;
        let w = hs(&w64, &wmd5);
        let w_ref: Vec<(&str, &str)> = w.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        cx.get("wrong-key", &k, &w_ref).await;
        cx.get("right-key", &k, &right_ref).await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let https = s.at("https").body == "true";
        let (put, none, wrong, right) = (
            s.at("put"),
            s.at("no-key"),
            s.at("wrong-key"),
            s.at("right-key"),
        );
        if let Some(j) = sse_c_blocked(s) {
            return j;
        }
        if let Some(j) = super::write_refused(s, &["put"]) {
            return j;
        }
        if !put.ok() {
            if !https && put.is(400) {
                return Judgement::say(Verdict::Pass, ph!("judge.sse-c.pass"), s);
            }
            return Judgement::say(
                Verdict::Unsupported,
                ph!("judge.sse-c.unsupported", p1 = put.describe()),
                s,
            );
        }
        if none.ok() || wrong.ok() {
            return Judgement::say(Verdict::Fail, ph!("judge.sse-c.fail"), s);
        }
        if !right.ok() || right.body != "secret" {
            return Judgement::say(Verdict::Fail, ph!("judge.sse-c.fail.2"), s);
        }
        let mut j = if none.is(400) && wrong.is(403) {
            Judgement::say(Verdict::Pass, ph!("judge.sse-c.pass.2"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.sse-c.differs",
                    p1 = crate::model::status_text(none.status),
                    p2 = crate::model::status_text(wrong.status)
                ),
                s,
            )
        };
        if !https {
            j.verdict = Verdict::Differs;
            j.preface(ph!("judge.sse-c.http"));
        }
        j
    }
}

/// `Skipped` when the SSE-C write was refused 403 AccessDenied and a plain
/// write was not: the bucket blocks SSE-C (`BlockedEncryptionTypes`, S3's
/// default for new general purpose buckets since April 2026), a setting
/// and not a store without SSE-C. Said as confirmed when the bucket's
/// encryption setting names SSE-C blocked.
fn sse_c_blocked(s: &Steps) -> Option<Judgement> {
    let (put, plain) = (s.at("put"), s.get("plain-put")?);
    if !(put.is(403) && put.code.as_deref() == Some("AccessDenied") && plain.ok()) {
        return None;
    }
    let setting = s.at("encryption");
    let blocked = setting.ok()
        && setting
            .body
            .split("<BlockedEncryptionTypes>")
            .nth(1)
            .and_then(|b| b.split("</BlockedEncryptionTypes>").next())
            .is_some_and(|b| b.contains("<EncryptionType>SSE-C</EncryptionType>"));
    Some(Judgement::say(
        Verdict::Skipped,
        if blocked {
            ph!("judge.sse-c.blocked")
        } else {
            ph!("judge.sse-c.blocked.2", p1 = put.describe())
        },
        s,
    ))
}

pub struct ExpressAppend;

#[async_trait]
impl Probe for ExpressAppend {
    fn meta(&self) -> ProbeMeta {
        meta("express.append", Category::Express, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("append");
        cx.put("create", &k, data(5, 1), &[]).await;
        cx.put(
            "append",
            &k,
            data(3, 2),
            &[("x-amz-write-offset-bytes", "5")],
        )
        .await;
        cx.put(
            "wrong-offset",
            &k,
            data(3, 2),
            &[("x-amz-write-offset-bytes", "2")],
        )
        .await;
        cx.head("head", &k, &[]).await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let (append, wrong, head) = (s.at("append"), s.at("wrong-offset"), s.at("head"));
        if let Some(j) = super::setup_failed(s, &["create"]) {
            return j;
        }
        let len = head.header("content-length").unwrap_or("?");
        // a write at an offset that replaced the object lost its first five
        // bytes, whatever the other write was answered
        if len == "3" {
            return Judgement::say(Verdict::Fail, ph!("judge.express.append.fail.2"), s);
        }
        if append.not_implemented() || (!append.ok() && len == "5") {
            return Judgement::say(
                Verdict::Unsupported,
                ph!("judge.express.append.unsupported", p1 = append.describe()),
                s,
            );
        }
        match len {
            "8" if !wrong.ok() => {
                Judgement::say(Verdict::Pass, ph!("judge.express.append.pass"), s)
            }
            "8" => Judgement::say(Verdict::Fail, ph!("judge.express.append.fail"), s),
            other => Judgement::say(
                Verdict::Differs,
                ph!("judge.express.append.differs", other = other),
                s,
            ),
        }
    }
}

/// RenameObject (S3 Express One Zone directory buckets, 2025-06):
/// `PUT /new?renameObject` with `x-amz-rename-source`, the source gone and
/// the object at its new key in one step; `If-None-Match: *` refuses a new
/// key that is taken (412). General purpose buckets do not have it.
pub struct ExpressRename;

#[async_trait]
impl Probe for ExpressRename {
    fn meta(&self) -> ProbeMeta {
        meta("express.rename", Category::Express, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let (src, dst, taken) = (cx.key("rn-src"), cx.key("rn-dst"), cx.key("rn-taken"));
        let rename = |label: &'static str, from: String, to: String, if_none: bool| {
            let mut req = s3raw::S3Request::new("RenameObject", http::Method::PUT)
                .bucket(&cx.bucket)
                .key(&to)
                .query("renameObject", "")
                .header(
                    "x-amz-rename-source",
                    format!("/{}/{}", cx.bucket, s3raw::client::encode_key(&from)),
                );
            if if_none {
                req = req.header("if-none-match", "*");
            }
            cx.send(label, req)
        };
        cx.put("create", &src, data(8, 1), &[]).await;
        cx.put("create-taken", &taken, data(3, 2), &[]).await;
        rename("rename", src.clone(), dst.clone(), false).await;
        cx.head("source", &src, &[]).await;
        cx.head("renamed", &dst, &[]).await;
        // onto a key that is taken, with If-None-Match: *
        rename("rename-taken", dst.clone(), taken.clone(), true).await;
        cx.head("taken", &taken, &[]).await;
        for k in [&src, &dst, &taken] {
            let _ = cx.client.delete_object(&cx.bucket, k, None).await;
        }
    }
    fn judge(&self, s: &Steps) -> Judgement {
        if let Some(j) = super::setup_failed(s, &["create", "create-taken"]) {
            return j;
        }
        let (rename, source, renamed) = (s.at("rename"), s.at("source"), s.at("renamed"));
        let (onto, taken) = (s.at("rename-taken"), s.at("taken"));
        if !rename.ok() {
            // nothing moved: the store has no rename (a general purpose bucket)
            return if source.ok() && renamed.is(404) {
                Judgement::say(
                    Verdict::Unsupported,
                    ph!("judge.express.rename.unsupported", p1 = rename.describe()),
                    s,
                )
            } else {
                Judgement::say(Verdict::Fail, ph!("judge.express.rename.fail"), s)
            };
        }
        // said done, but the source is still there and the new key empty: the
        // store took it as a plain write and ignored the rename (a general
        // purpose bucket that does not know `renameObject`)
        if source.ok() && renamed.header("content-length") == Some("0") {
            return Judgement::say(Verdict::Unsupported, ph!("judge.express.rename.ignored"), s);
        }
        // said renamed: the source gone, the object at its new key
        if !source.is(404) || renamed.header("content-length") != Some("8") {
            return Judgement::say(Verdict::Fail, ph!("judge.express.rename.fail"), s);
        }
        if onto.ok() || taken.header("content-length") != Some("3") {
            return Judgement::say(Verdict::Fail, ph!("judge.express.rename.fail.2"), s);
        }
        if onto.is(412) {
            Judgement::say(Verdict::Pass, ph!("judge.express.rename.pass"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.express.rename.differs",
                    p1 = crate::model::status_text(onto.status)
                ),
                s,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::presign_timing;

    #[test]
    fn the_presigned_url_outlives_a_few_seconds_of_clock_difference() {
        // by the store's clock the URL is fresh at once and expired after the wait
        for d in [-45i64, -3, -2, 0, 2, 3, 45] {
            let (valid, wait) = presign_timing(Some(d)).unwrap();
            let (valid, wait) = (valid as i64, wait as i64);
            assert!(valid - d >= 8, "skew {d}: fresh for {} s", valid - d);
            assert!(wait + d >= valid + 3, "skew {d}: expired at the second use");
        }
        // unknown clocks: 4 s either way is absorbed
        let (valid, wait) = presign_timing(None).unwrap();
        assert!(valid >= 10 && wait >= valid + 5);
        assert_eq!(presign_timing(Some(600)), None);
    }
}
