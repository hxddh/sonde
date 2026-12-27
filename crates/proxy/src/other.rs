//! Sonde as another writer, for the trials that need one
//! ([`crate::fault::Effect::OtherWriter`]): an object stored again as it
//! is, its bytes, type and metadata, under a new ETag and a new time.

use http::Method;
use s3raw::{S3Client, S3Request};

/// The largest object stored again.
const MOST: u64 = 16 << 20;

/// What an object says of itself and a write of it has to say again.
const SAID: &[&str] = &[
    "content-type",
    "cache-control",
    "content-disposition",
    "content-encoding",
    "content-language",
    "expires",
    "x-amz-storage-class",
];

/// Whether `bucket/key` was stored again. As an upload of one part: its
/// ETag is then no hash of the bytes alone, and differs from the one a PUT
/// of them gave.
pub(crate) async fn store_again(client: &S3Client, bucket: &str, key: &str) -> bool {
    let to = |op: &str, method: Method| S3Request::new(op, method).bucket(bucket).key(key);
    let Ok(head) = client.send(to("HeadObject", Method::HEAD)).await else {
        return false;
    };
    let size = head.header("content-length").and_then(|n| n.parse().ok());
    if size.is_none_or(|n: u64| n > MOST) {
        return false;
    }
    let Ok(got) = client.send(to("GetObject", Method::GET)).await else {
        return false;
    };
    let mut start = to("CreateMultipartUpload", Method::POST).query("uploads", "");
    for (k, v) in &got.headers {
        let k = k.to_ascii_lowercase();
        if SAID.contains(&k.as_str()) || k.starts_with("x-amz-meta-") {
            start = start.header(&k, v.as_str());
        }
    }
    let Ok(begun) = client.send(start).await else {
        return false;
    };
    let text = String::from_utf8_lossy(&begun.body).into_owned();
    let Some((id, _)) =
        (text.split_once("<UploadId>")).and_then(|(_, t)| t.split_once("</UploadId>"))
    else {
        return false;
    };
    let id = quick_xml::escape::unescape(id).map_or_else(|_| id.to_string(), |t| t.into_owned());
    let part = to("UploadPart", Method::PUT)
        .query("partNumber", "1")
        .query("uploadId", id.as_str())
        .body(got.body.clone());
    let etag = match client.send(part).await {
        Ok(r) => r.header("etag").map(str::to_string),
        Err(_) => None,
    };
    let done = match etag {
        Some(etag) => {
            let doc = format!(
                "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{}</ETag></Part></CompleteMultipartUpload>",
                crate::xml_text(&etag)
            );
            let end = to("CompleteMultipartUpload", Method::POST)
                .query("uploadId", id.as_str())
                .body(bytes::Bytes::from(doc));
            client.send(end).await.is_ok()
        }
        None => false,
    };
    if !done {
        let abort = to("AbortMultipartUpload", Method::DELETE).query("uploadId", id.as_str());
        let _ = client.send(abort).await;
    }
    done
}
