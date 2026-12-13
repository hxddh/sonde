use async_trait::async_trait;
use bytes::Bytes;

use super::meta;
use crate::Probe;
use crate::cx::{ProbeCx, data, etag_of};
use crate::model::{Category, Judgement, ProbeMeta, Steps, Verdict};
use crate::phrase::ph;

pub fn probes() -> Vec<Box<dyn Probe>> {
    vec![
        Box::new(MinPartSize),
        Box::new(OutOfOrder),
        Box::new(DuplicateComplete),
        Box::new(ConcurrentUploads),
        Box::new(UploadPartCopy),
        Box::new(GetPart),
    ]
}

const MIB: usize = 1024 * 1024;

pub struct MinPartSize;

#[async_trait]
impl Probe for MinPartSize {
    fn meta(&self) -> ProbeMeta {
        meta("mpu.min-part-size", Category::Multipart, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("minpart");
        let Some(up) = cx.create_upload("create", &k, &[]).await else {
            return;
        };
        let e1 = cx
            .upload_part("small-part", &k, &up, 1, data(MIB, 1), &[])
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        let e2 = cx
            .upload_part("last-part", &k, &up, 2, data(10, 2), &[])
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        cx.complete(
            "complete-small",
            &k,
            &up,
            &[(1, e1, None), (2, e2, None)],
            &[],
        )
        .await;
        let _ = cx.client.abort_multipart_upload(&cx.bucket, &k, &up).await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        if let Some(j) = super::setup_failed(s, &["create", "small-part", "last-part"]) {
            return j;
        }
        let c = s.at("complete-small");
        if c.ok() {
            Judgement::say(Verdict::Differs, ph!("judge.mpu.min-part-size.differs"), s)
        } else if c.code.as_deref() == Some("EntityTooSmall") {
            Judgement::say(Verdict::Pass, ph!("judge.mpu.min-part-size.pass"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.mpu.min-part-size.differs.2",
                    p1 = crate::model::status_text(c.status),
                    p2 = crate::model::or_none(c.code.as_deref())
                ),
                s,
            )
        }
    }
}

pub struct OutOfOrder;

#[async_trait]
impl Probe for OutOfOrder {
    fn meta(&self) -> ProbeMeta {
        meta("mpu.out-of-order", Category::Multipart, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("ooo");
        let Some(up) = cx.create_upload("create", &k, &[]).await else {
            return;
        };
        let e2 = cx
            .upload_part(
                "part-2-first",
                &k,
                &up,
                2,
                Bytes::from_static(b"WORLD"),
                &[],
            )
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        let e1 = cx
            .upload_part("part-1-second", &k, &up, 1, data(5 * MIB, 1), &[])
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        cx.complete(
            "complete-descending",
            &k,
            &up,
            &[(2, e2.clone(), None), (1, e1.clone(), None)],
            &[],
        )
        .await;
        cx.complete(
            "complete-ascending",
            &k,
            &up,
            &[(1, e1, None), (2, e2, None)],
            &[],
        )
        .await;
        cx.get("tail", &k, &[("range", "bytes=-5")]).await;
        let _ = cx.client.abort_multipart_upload(&cx.bucket, &k, &up).await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let (desc, asc, tail) = (
            s.at("complete-descending"),
            s.at("complete-ascending"),
            s.at("tail"),
        );
        if let Some(j) = super::setup_failed(s, &["create", "part-1-second"]) {
            return j;
        }
        if let Some(j) = super::write_refused(s, &["part-2-first"]) {
            return j;
        }
        if !asc.ok() && !desc.ok() {
            return Judgement::say(Verdict::Fail, ph!("judge.mpu.out-of-order.fail"), s);
        }
        if asc.ok() && tail.body != "WORLD" {
            return Judgement::say(Verdict::Fail, ph!("judge.mpu.out-of-order.fail.2"), s);
        }
        if desc.ok() {
            Judgement::say(Verdict::Differs, ph!("judge.mpu.out-of-order.differs"), s)
        } else if desc.code.as_deref() == Some("InvalidPartOrder") {
            Judgement::say(Verdict::Pass, ph!("judge.mpu.out-of-order.pass"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.mpu.out-of-order.differs.2",
                    p1 = crate::model::status_text(desc.status),
                    p2 = crate::model::or_none(desc.code.as_deref())
                ),
                s,
            )
        }
    }
}

pub struct DuplicateComplete;

#[async_trait]
impl Probe for DuplicateComplete {
    fn meta(&self) -> ProbeMeta {
        meta("mpu.duplicate-complete", Category::Multipart, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("dup");
        let Some(up) = cx.create_upload("create", &k, &[]).await else {
            return;
        };
        let e = cx
            .upload_part("part", &k, &up, 1, data(1024, 3), &[])
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        cx.complete("first", &k, &up, &[(1, e.clone(), None)], &[])
            .await;
        cx.complete("second", &k, &up, &[(1, e, None)], &[]).await;
        cx.send(
            "list-parts",
            s3raw::S3Request::new("ListParts", http::Method::GET)
                .bucket(&cx.bucket)
                .key(&k)
                .query("uploadId", up.as_str()),
        )
        .await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let (first, second) = (s.at("first"), s.at("second"));
        if let Some(j) = super::setup_failed(s, &["create", "part"]) {
            return j;
        }
        if !first.ok() {
            return Judgement::say(Verdict::Error, ph!("judge.mpu.duplicate-complete.error"), s);
        }
        let etag = |st: &crate::model::Step| {
            st.body
                .split("<ETag>")
                .nth(1)
                .and_then(|r| r.split("</ETag>").next())
                .map(String::from)
        };
        if second.ok() && etag(&first) == etag(&second) {
            Judgement::say(Verdict::Pass, ph!("judge.mpu.duplicate-complete.pass"), s)
        } else if second.ok() {
            Judgement::say(Verdict::Fail, ph!("judge.mpu.duplicate-complete.fail"), s)
        } else if second.code.as_deref() == Some("NoSuchUpload") {
            Judgement::say(
                Verdict::Differs,
                ph!("judge.mpu.duplicate-complete.differs"),
                s,
            )
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.mpu.duplicate-complete.differs.2",
                    p1 = crate::model::status_text(second.status),
                    p2 = crate::model::or_none(second.code.as_deref())
                ),
                s,
            )
        }
    }
}

pub struct ConcurrentUploads;

#[async_trait]
impl Probe for ConcurrentUploads {
    fn meta(&self) -> ProbeMeta {
        meta("mpu.concurrent-same-key", Category::Multipart, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("concurrent");
        let (Some(a), Some(b)) = (
            cx.create_upload("create-a", &k, &[]).await,
            cx.create_upload("create-b", &k, &[]).await,
        ) else {
            return;
        };
        cx.note("ids", format!("{a} {b}"));
        let ea = cx
            .upload_part("part-a", &k, &a, 1, Bytes::from_static(b"AAAA"), &[])
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        let eb = cx
            .upload_part("part-b", &k, &b, 1, Bytes::from_static(b"BBBB"), &[])
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        cx.complete("complete-a", &k, &a, &[(1, ea, None)], &[])
            .await;
        cx.complete("complete-b", &k, &b, &[(1, eb, None)], &[])
            .await;
        cx.get("read", &k, &[]).await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        if let Some(j) = super::setup_failed(s, &["create-a"]) {
            return j;
        }
        // a second upload that started needs both parts to say who wins
        if s.at("create-b").ok()
            && let Some(j) = super::setup_failed(s, &["part-a", "part-b"])
        {
            return j;
        }
        if let Some(j) = super::write_refused(s, &["create-b"]) {
            return j;
        }
        let ids = s.at("ids").body;
        let mut it = ids.split(' ');
        if it.next() == it.next() {
            return Judgement::say(Verdict::Fail, ph!("judge.mpu.concurrent-same-key.fail"), s);
        }
        let (ca, cb, read) = (s.at("complete-a"), s.at("complete-b"), s.at("read"));
        if ca.ok() && cb.ok() && read.body == "BBBB" {
            Judgement::say(Verdict::Pass, ph!("judge.mpu.concurrent-same-key.pass"), s)
        } else if ca.ok() && cb.ok() {
            Judgement::say(
                Verdict::Fail,
                ph!(
                    "judge.mpu.concurrent-same-key.fail.2",
                    p1 = format!("{:?}", read.body)
                ),
                s,
            )
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!("judge.mpu.concurrent-same-key.differs"),
                s,
            )
        }
    }
}

pub struct UploadPartCopy;

#[async_trait]
impl Probe for UploadPartCopy {
    fn meta(&self) -> ProbeMeta {
        meta("mpu.upload-part-copy", Category::Multipart, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let src = cx.key("upc-src");
        let dst = cx.key("upc-dst");
        cx.put("source", &src, data(6 * MIB, 4), &[]).await;
        let Some(up) = cx.create_upload("create", &dst, &[]).await else {
            return;
        };
        let source = format!("{}/{}", cx.bucket, s3raw::client::encode_key(&src));
        let r = cx
            .client
            .upload_part_copy(
                &cx.bucket,
                &dst,
                &up,
                1,
                &source,
                Some(&format!("bytes=0-{}", 5 * MIB - 1)),
            )
            .await;
        let copied = cx.record("copy-part", r);
        let e1 = copied
            .as_ref()
            .and_then(|r| s3raw::xml::copy_result(&r.text()).ok())
            .and_then(|c| c.etag)
            .unwrap_or_default();
        let e2 = cx
            .upload_part("part-2", &dst, &up, 2, Bytes::from_static(b"END"), &[])
            .await
            .map(|r| etag_of(&r))
            .unwrap_or_default();
        cx.complete("complete", &dst, &up, &[(1, e1, None), (2, e2, None)], &[])
            .await;
        cx.head("head", &dst, &[]).await;
        let _ = cx
            .client
            .abort_multipart_upload(&cx.bucket, &dst, &up)
            .await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        let (copy, complete, head) = (s.at("copy-part"), s.at("complete"), s.at("head"));
        if let Some(j) = super::setup_failed(s, &["source", "create"]) {
            return j;
        }
        if copy.not_implemented() {
            return Judgement::say(
                Verdict::Unsupported,
                ph!("judge.mpu.upload-part-copy.unsupported"),
                s,
            );
        }
        if !copy.ok() {
            return Judgement::say(
                Verdict::Fail,
                ph!("judge.mpu.upload-part-copy.fail", p1 = copy.describe()),
                s,
            );
        }
        let want = (5 * MIB + 3).to_string();
        if complete.ok() && head.header("content-length") == Some(want.as_str()) {
            Judgement::say(Verdict::Pass, ph!("judge.mpu.upload-part-copy.pass"), s)
        } else {
            Judgement::say(
                Verdict::Fail,
                ph!(
                    "judge.mpu.upload-part-copy.fail.2",
                    p1 = crate::model::or_none(head.header("content-length")),
                    want = want
                ),
                s,
            )
        }
    }
}

/// GetPart (S3, 2026-11-29): `GET /key?part&partNumber=N&uploadId=X` reads
/// one part of an upload still in progress (or completed), whole or a range
/// of it. A store that does not know `part` answers ListParts' XML for the
/// same upload id: the program reads a listing as its bytes.
pub struct GetPart;

/// The part the probe uploads: text, so its body reads back as it went.
fn part_text() -> String {
    (0..64).map(|i| format!("part-{i:010}\n")).collect()
}

#[async_trait]
impl Probe for GetPart {
    fn meta(&self) -> ProbeMeta {
        meta("mpu.get-part", Category::Multipart, &[])
    }
    async fn run(&self, cx: &ProbeCx) {
        let k = cx.key("getpart");
        let Some(up) = cx.create_upload("create", &k, &[]).await else {
            return;
        };
        cx.upload_part("part", &k, &up, 1, Bytes::from(part_text()), &[])
            .await;
        let get = |label: &'static str, n: u32, range: Option<&'static str>| {
            let mut req = s3raw::S3Request::new("GetPart", http::Method::GET)
                .bucket(&cx.bucket)
                .key(&k)
                .query("part", "")
                .query("partNumber", n.to_string())
                .query("uploadId", up.as_str());
            if let Some(r) = range {
                req = req.header("range", r);
            }
            cx.send(label, req)
        };
        get("get-part", 1, None).await;
        get("get-range", 1, Some("bytes=5-14")).await;
        get("missing-part", 2, None).await;
        let _ = cx.client.abort_multipart_upload(&cx.bucket, &k, &up).await;
    }
    fn judge(&self, s: &Steps) -> Judgement {
        if let Some(j) = super::setup_failed(s, &["create", "part"]) {
            return j;
        }
        let (whole, range, missing) = (s.at("get-part"), s.at("get-range"), s.at("missing-part"));
        let text = part_text();
        // `part` not known: the upload's listing, or a refusal
        if whole.body.contains("<ListPartsResult") {
            return Judgement::say(Verdict::Unsupported, ph!("judge.mpu.get-part.listed"), s);
        }
        if !whole.ok() {
            return Judgement::say(
                Verdict::Unsupported,
                ph!("judge.mpu.get-part.unsupported", p1 = whole.describe()),
                s,
            );
        }
        if whole.body != text || (range.ok() && range.body != text[5..15]) {
            return Judgement::say(Verdict::Fail, ph!("judge.mpu.get-part.fail"), s);
        }
        let in_progress = whole.header("x-amz-multipart-upload-status") == Some("IN_PROGRESS");
        if range.is(206) && missing.code.as_deref() == Some("NoSuchPart") && in_progress {
            Judgement::say(Verdict::Pass, ph!("judge.mpu.get-part.pass"), s)
        } else {
            Judgement::say(
                Verdict::Differs,
                ph!(
                    "judge.mpu.get-part.differs",
                    p1 = crate::model::status_text(range.status),
                    p2 = crate::model::status_text(missing.status),
                    p3 = crate::model::or_none(missing.code.as_deref()),
                    p4 = crate::model::or_none(whole.header("x-amz-multipart-upload-status"))
                ),
                s,
            )
        }
    }
}
