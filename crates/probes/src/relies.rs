//! What a program relies on, and how a store answers: the probes that match
//! the features a run's requests used (checksums, conditional writes,
//! ranges, multipart, batch deletes, SSE-C, presigned URLs, paged listings),
//! run against one store. A replay ends with them; `probe` is the whole
//! catalogue.

use std::collections::BTreeMap;
use std::sync::Arc;

use reqlog::Record;
use serde::{Deserialize, Serialize};
use sonde_core::Sonde;

use crate::model::{ProbeMeta, ProbeResult, Run, Verdict};
use crate::phrase::{Phrase, en, ph, raw};
use crate::runner::RunOptions;

/// A feature a run used, and the probe that checks it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reliance {
    pub probe: String,
    /// The kind of request that showed it first, and how many requests did.
    pub kind: String,
    pub requests: usize,
    /// What showed it: a header as sent, a batch's size.
    pub seen: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen_text: Vec<Phrase>,
}

/// A [`Reliance`] and the store's verdict on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Relied {
    #[serde(flatten)]
    pub on: Reliance,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub title_text: Vec<Phrase>,
    pub verdict: Verdict,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary_text: Vec<Phrase>,
}

fn header<'a>(r: &'a Record, name: &str) -> Option<&'a str> {
    r.request_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn has_query(r: &Record, name: &str) -> bool {
    r.query().iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

/// The probes `r` calls for, each with what showed it.
fn features(r: &Record) -> Vec<(String, Phrase)> {
    let mut out: Vec<(String, Phrase)> = Vec::new();
    let mut add = |id: String, seen: Phrase| out.push((id, seen));
    let said = |name: &str| header(r, name).map(|v| raw(format!("{name}: {v}")));
    let kind = r.kind.as_str();
    // checksums: a single object's, a trailing one, a multipart upload's
    if kind == "PutObject" || kind == "UploadPart" {
        // how the body is framed and signed: only the framing it was sent in
        if let Some(v) = header(r, "x-amz-content-sha256") {
            let id = match v {
                s3raw::sigv4::STREAMING_SIGNED if kind == "UploadPart" => "framing.part",
                s3raw::sigv4::STREAMING_SIGNED => "framing.signed-chunks",
                s3raw::sigv4::STREAMING_SIGNED_TRAILER => "framing.signed-trailer",
                s3raw::sigv4::UNSIGNED_PAYLOAD => "framing.unsigned",
                _ => "",
            };
            // (an unsigned body with a trailer is the trailing checksum's)
            if !id.is_empty() {
                add(id.into(), raw(format!("x-amz-content-sha256: {v}")));
            }
        }
        if let Some(t) = header(r, "x-amz-trailer") {
            add(
                "checksum.trailing".into(),
                raw(format!("x-amz-trailer: {t}")),
            );
        } else if kind == "PutObject" {
            for a in s3raw::checksum::ALL {
                let name = a.header();
                if header(r, &name).is_some() {
                    let a = a.name().to_ascii_lowercase();
                    add(format!("checksum.{a}.single"), raw(name));
                }
            }
        }
    }
    if kind == "CreateMultipartUpload"
        && let Some(a) = header(r, "x-amz-checksum-algorithm")
    {
        let a = a.trim().to_ascii_lowercase();
        let t = header(r, "x-amz-checksum-type").map(|t| t.trim().to_ascii_uppercase());
        // AWS's own default: full-object for CRC64NVME, composite for the rest
        let full = match t.as_deref() {
            Some(t) => t == "FULL_OBJECT",
            None => a == "crc64nvme",
        };
        let seen = match &t {
            Some(t) => format!(
                "x-amz-checksum-algorithm: {}, x-amz-checksum-type: {t}",
                a.to_ascii_uppercase()
            ),
            None => format!("x-amz-checksum-algorithm: {}", a.to_ascii_uppercase()),
        };
        let mode = if full { "full-object" } else { "composite" };
        add(format!("checksum.{a}.mpu-{mode}"), raw(seen));
    }
    // conditional writes
    match kind {
        "PutObject" => {
            if let Some(s) = said("if-none-match") {
                add("cond.put-if-none-match".into(), s);
            }
            if let Some(s) = said("if-match") {
                add("cond.put-if-match".into(), s);
            }
        }
        "CopyObject" => {
            if let Some(s) = said("x-amz-copy-source-if-match") {
                add("cond.copy-if-match".into(), s);
            }
            // on the destination: If-None-Match is the copy probe's too
            if let Some(s) = said("if-none-match") {
                add("cond.copy-if-match".into(), s);
            }
            if let Some(s) = said("if-match") {
                add("cond.copy-dest-if-match".into(), s);
            }
        }
        "DeleteObject" => {
            if let Some(s) = said("if-match") {
                add("cond.delete-if-match".into(), s);
            }
        }
        "DeleteObjects"
            if r.rare()
                .request_body
                .as_deref()
                .is_some_and(|b| b.contains("<ETag>")) =>
        {
            add("cond.delete-if-match".into(), raw("<ETag>"));
        }
        "CompleteMultipartUpload" => {
            if let Some(s) = said("if-none-match") {
                add("cond.complete-if-none-match".into(), s);
            }
        }
        _ => {}
    }
    // ranges
    if kind == "GetObject"
        && let Some(v) = header(r, "range")
    {
        let id = if v.contains(',') {
            "range.multi"
        } else {
            "range.bounds"
        };
        add(id.into(), raw(format!("range: {v}")));
    }
    // multipart
    match kind {
        "CreateMultipartUpload" => add("mpu.min-part-size".into(), raw(kind)),
        "UploadPartCopy" => add("mpu.upload-part-copy".into(), raw(kind)),
        "GetPart" => add("mpu.get-part".into(), raw(kind)),
        _ => {}
    }
    // a batch delete, by its size
    if kind == "DeleteObjects" {
        let n = r
            .rare()
            .request_body
            .as_deref()
            .map_or(0, |b| reqlog::deleted_objects(b).len());
        add(
            "delete.batch-limit".into(),
            ph!("relies.batch", n = n, s = crate::phrase::plural(n)),
        );
    }
    // appends and renames: S3 Express One Zone's
    if kind == "RenameObject" {
        add("express.rename".into(), raw(kind));
    }
    // encryption with the client's own key
    if let Some(a) = header(r, "x-amz-server-side-encryption-customer-algorithm") {
        add(
            "sse-c".into(),
            raw(format!(
                "x-amz-server-side-encryption-customer-algorithm: {a}"
            )),
        );
    }
    // a presigned URL: its signature in the query
    if has_query(r, "X-Amz-Signature") {
        add("presign.clock-skew".into(), raw("X-Amz-Signature"));
    }
    // a listing read page by page
    if reqlog::is_listing(kind) {
        if has_query(r, "continuation-token") {
            add("list.token-stability".into(), raw("continuation-token"));
        }
        if has_query(r, "start-after") {
            add("list.start-after".into(), raw("start-after"));
        }
    }
    out
}

/// What `records` rely on: each probe that matches a feature they used,
/// once, in the catalogue's order, with the kind of request that showed it first
/// and how many requests did. A batch delete says its largest batch.
pub fn relied_on(records: &[Record]) -> Vec<Reliance> {
    let catalog = crate::catalog();
    let mut found: BTreeMap<String, Reliance> = BTreeMap::new();
    for r in records {
        for (id, seen) in features(r) {
            if !catalog.iter().any(|m| m.id == id) {
                continue;
            }
            let first = !found.contains_key(&id);
            let e = found.entry(id.clone()).or_insert_with(|| Reliance {
                probe: id,
                kind: r.kind.to_string(),
                requests: 0,
                seen: String::new(),
                seen_text: Vec::new(),
            });
            e.requests += 1;
            // a batch says its largest; the rest, what showed it first
            let n = |p: &Phrase| p.args.get("n").and_then(|n| n.parse::<usize>().ok());
            let larger = seen.key == "relies.batch" && e.seen_text.first().and_then(n) < n(&seen);
            if first || larger {
                e.seen = en(std::slice::from_ref(&seen));
                // words only where there are words to translate: a header is itself
                e.seen_text = if seen.key == "raw" {
                    Vec::new()
                } else {
                    vec![seen]
                };
            }
        }
    }
    catalog.iter().filter_map(|m| found.remove(&m.id)).collect()
}

/// Runs the probes of `relies` against `endpoint`, in `bucket` (under
/// `sonde-probe/`, removed after; audited as any probe run), and gives each
/// its verdict.
pub async fn answer(
    s: &Arc<Sonde>,
    endpoint: &str,
    bucket: &str,
    relies: &[Reliance],
) -> Result<Vec<Relied>, String> {
    if relies.is_empty() {
        return Ok(Vec::new());
    }
    let opts = RunOptions {
        bucket: bucket.to_string(),
        include_slow: false,
        only: relies.iter().map(|r| r.probe.clone()).collect(),
        ..Default::default()
    };
    let id = crate::runner::spawn(s, endpoint, opts);
    let v = s.jobs().wait(&id).await.map_err(|e| e.message)?;
    let run: Run = serde_json::from_value(v).map_err(|e| e.to_string())?;
    Ok(verdicts(relies, &run.results, &crate::catalog()))
}

/// `relies` where the probes could not be run at all: not one is checked.
pub fn unasked(relies: &[Reliance]) -> Vec<Relied> {
    verdicts(relies, &[], &crate::catalog())
}

/// Each reliance with its probe's result in `run` (one that did not run is
/// skipped).
fn verdicts(relies: &[Reliance], results: &[ProbeResult], catalog: &[ProbeMeta]) -> Vec<Relied> {
    relies
        .iter()
        .map(|on| {
            let meta = catalog.iter().find(|m| m.id == on.probe);
            let result = results.iter().find(|x| x.id == on.probe);
            Relied {
                on: on.clone(),
                title: meta.map(|m| m.title.clone()).unwrap_or_default(),
                title_text: meta.map(|m| m.title_text.clone()).unwrap_or_default(),
                verdict: result.map_or(Verdict::Skipped, |x| x.verdict),
                summary: result.map(|x| x.summary.clone()).unwrap_or_default(),
                summary_text: result.map(|x| x.summary_text.clone()).unwrap_or_default(),
            }
        })
        .collect()
}

/// What a replay asked of a store: the run's requests, those sent there and
/// compared, and those answered otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Asked {
    pub requests: usize,
    pub compared: usize,
    pub differ: usize,
}

/// Whether a program fits a store, by what was tried there: all of it
/// holds, it runs with caveats (something answered otherwise, or a check
/// that could not run), it will not run as it is (a feature fails or is not
/// there), or nothing was tried that could tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fits {
    Fits,
    Caveats,
    Breaks,
    Untried,
}

/// The verdict on a store in a line, and the reasons for it: a reliance
/// that does not pass, the worst first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    pub fit: Fits,
    pub says: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub says_text: Vec<Phrase>,
    pub reasons: Vec<FitReason>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FitReason {
    pub probe: String,
    pub verdict: Verdict,
    pub says: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub says_text: Vec<Phrase>,
}

/// A checksum newer AWS SDKs send unasked (CRC32 on every upload since
/// early 2025, trailing on a streamed one): a setting of the SDK's, not the
/// program's code, stops it.
fn sent_by_default(probe: &str) -> bool {
    probe == "checksum.trailing"
        || ["crc32", "crc32c", "crc64nvme"]
            .iter()
            .any(|a| probe.starts_with(&format!("checksum.{a}.")))
}

/// A guarantee the store does not enforce, though it takes what the
/// program sends and answers as S3 would to a program that sends it right:
/// a wrong checksum accepted, an SSE-C object read without its key, a
/// locked version deleted, an expired URL served. The program runs; what
/// it loses is a check, a caveat, not a reason it will not run.
fn unenforced(r: &Relied) -> bool {
    r.summary_text.first().is_some_and(|p| {
        [
            "judge.checksum.fail",
            "judge.sse-c.fail",
            "judge.lock.retention.fail",
            "judge.presign.expiry.fail.2",
        ]
        .contains(&p.key.as_str())
    })
}

/// Whether the program fits `store`, by the requests replayed there and its
/// [`Relied`]. It will not run as it is when the store refuses what it sends
/// or answers it otherwise (a condition ignored, a feature missing); a check
/// the store does not make, an answer that differs in what the program does
/// not read, a replayed answer that differs, or a probe that could not tell,
/// are caveats. The line says how much was tried: no more is held to be so.
pub fn fit(relied: &[Relied], store: &str, asked: Asked) -> Fit {
    let rank = |r: &Relied| match r.verdict {
        Verdict::Fail if unenforced(r) => 1,
        Verdict::Fail | Verdict::Unsupported => 0,
        Verdict::Differs => 1,
        Verdict::Error | Verdict::Skipped => 2,
        Verdict::Pass => 3,
    };
    let mut not: Vec<&Relied> = relied
        .iter()
        .filter(|r| r.verdict != Verdict::Pass)
        .collect();
    not.sort_by_key(|r| rank(r));
    let fits = match not.first().map(|r| rank(r)) {
        Some(0) => Fits::Breaks,
        // no answer to compare: checks alone do not say the program runs
        _ if asked.compared == 0 => Fits::Untried,
        None if asked.differ == 0 => Fits::Fits,
        _ => Fits::Caveats,
    };
    let of = relied.len();
    let held = relied.iter().filter(|r| r.verdict == Verdict::Pass).count();
    let line = match fits {
        Fits::Fits if of == 0 => ph!(
            "fit.fits.requests",
            store = store,
            compared = asked.compared,
            requests = asked.requests
        ),
        Fits::Fits => ph!(
            "fit.fits",
            store = store,
            compared = asked.compared,
            requests = asked.requests,
            of = of
        ),
        Fits::Caveats if of == 0 => ph!(
            "fit.caveats.requests",
            store = store,
            differ = asked.differ,
            compared = asked.compared
        ),
        Fits::Caveats => ph!(
            "fit.caveats",
            store = store,
            differ = asked.differ,
            compared = asked.compared,
            held = held,
            of = of
        ),
        Fits::Untried if of == 0 => ph!(
            "fit.untried.requests",
            store = store,
            requests = asked.requests
        ),
        Fits::Untried => ph!(
            "fit.untried",
            store = store,
            requests = asked.requests,
            held = held,
            of = of
        ),
        Fits::Breaks => ph!(
            "fit.breaks",
            store = store,
            n = not.iter().filter(|r| rank(r) == 0).count(),
            of = of
        ),
    };
    let reasons = not
        .iter()
        .map(|r| {
            let mut text = vec![ph!(
                "fit.reason",
                probe = r.on.probe,
                kind = r.on.kind,
                requests = r.on.requests
            )];
            let broken = rank(r) == 0;
            if broken && sent_by_default(&r.on.probe) {
                text.push(ph!("fit.checksum"));
            } else if broken && r.on.probe.starts_with("cond.") {
                text.push(ph!("fit.conditional"));
            } else if rank(r) == 2 {
                text.push(ph!("fit.unchecked"));
            } else if !r.summary_text.is_empty() {
                text.extend(r.summary_text.iter().cloned());
            } else {
                text.push(raw(if r.summary.is_empty() {
                    r.verdict.label().to_string()
                } else {
                    r.summary.clone()
                }));
            }
            FitReason {
                probe: r.on.probe.clone(),
                verdict: r.verdict,
                says: en(&text),
                says_text: text,
            }
        })
        .collect();
    Fit {
        fit: fits,
        says: en(std::slice::from_ref(&line)),
        says_text: vec![line],
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALIKE: Asked = Asked {
        requests: 10,
        compared: 9,
        differ: 0,
    };

    fn relied(probe: &str, verdict: Verdict) -> Relied {
        Relied {
            on: Reliance {
                probe: probe.into(),
                kind: "PutObject".into(),
                requests: 3,
                seen: String::new(),
                seen_text: Vec::new(),
            },
            title: String::new(),
            title_text: Vec::new(),
            verdict,
            summary: "answered 501 NotImplemented".into(),
            summary_text: Vec::new(),
        }
    }

    #[test]
    fn a_store_fits_breaks_or_has_caveats_by_the_worst_of_what_the_program_relies_on() {
        // nothing was sent there: whatever the checks say, nothing is known
        // of the program (45.0: "Fits: everything … holds there")
        let none = fit(
            &[relied("range.bounds", Verdict::Pass)],
            "r2",
            Asked::default(),
        );
        assert_eq!(none.fit, Fits::Untried);
        assert!(none.says.starts_with("Not tried on r2"), "{}", none.says);
        let bare = fit(&[], "r2", ALIKE);
        assert_eq!(bare.fit, Fits::Fits);
        assert!(bare.says.contains("9 of the run's 10"), "{}", bare.says);
        // an answer that differs is a caveat, whatever the checks say
        let differ = Asked { differ: 1, ..ALIKE };
        assert_eq!(fit(&[], "r2", differ).fit, Fits::Caveats);
        let all = fit(&[relied("range.bounds", Verdict::Pass)], "r2", ALIKE);
        assert_eq!((all.fit, all.reasons.len()), (Fits::Fits, 0));
        assert!(all.says.contains("r2"), "{}", all.says);
        let some = fit(
            &[
                relied("range.bounds", Verdict::Skipped),
                relied("list.start-after", Verdict::Differs),
                relied("range.multi", Verdict::Pass),
            ],
            "r2",
            ALIKE,
        );
        assert_eq!(some.fit, Fits::Caveats);
        // the worst first: what differs, then what was not checked
        let ids: Vec<&str> = some.reasons.iter().map(|r| r.probe.as_str()).collect();
        assert_eq!(ids, ["list.start-after", "range.bounds"]);
        assert!(some.says.contains("1 of 3 checks"), "{}", some.says);
        assert!(
            some.reasons[0].says.contains("answered 501"),
            "{}",
            some.reasons[0].says
        );
        // a checksum the SDK sends unasked: the setting that stops it
        let bad = fit(
            &[
                relied("cond.put-if-none-match", Verdict::Unsupported),
                relied("checksum.crc32.single", Verdict::Fail),
                relied("range.bounds", Verdict::Differs),
            ],
            "gcs",
            ALIKE,
        );
        assert_eq!(bad.fit, Fits::Breaks);
        assert!(bad.says.contains("2 of the 3"), "{}", bad.says);
        let says = |id: &str| &bad.reasons.iter().find(|r| r.probe == id).unwrap().says;
        assert!(
            says("checksum.crc32.single")
                .contains("AWS_REQUEST_CHECKSUM_CALCULATION=when_required"),
            "{}",
            says("checksum.crc32.single")
        );
        assert!(says("cond.put-if-none-match").contains("PutObject ×3"));
        assert!(!sent_by_default("checksum.sha256.single"));
        // a store that takes a wrong checksum does not stop the program: a
        // caveat (34.9 said it would not run on the store it ran on)
        let mut unverified = relied("checksum.crc32.single", Verdict::Fail);
        unverified.summary_text = vec![ph!("judge.checksum.fail")];
        let lax = fit(
            &[unverified, relied("range.bounds", Verdict::Pass)],
            "minio",
            ALIKE,
        );
        assert_eq!(lax.fit, Fits::Caveats, "{}", lax.says);
        assert!(
            lax.reasons[0].says.contains("not verified"),
            "{}",
            lax.reasons[0].says
        );
    }

    fn rec(kind: &str, headers: &[(&str, &str)]) -> Record {
        let mut r = Record {
            kind: kind.into(),
            method: "PUT".into(),
            bucket: Some("b".into()),
            key: Some("k".into()),
            status: Some(200),
            ..Default::default()
        };
        r.lists_mut().request_headers = headers
            .iter()
            .map(|(n, v)| reqlog::Header::new(n, v))
            .collect();
        r
    }

    #[test]
    fn a_crc32_composite_multipart_upload_relies_on_its_probe() {
        let runs = [
            rec(
                "CreateMultipartUpload",
                &[
                    ("x-amz-checksum-algorithm", "CRC32"),
                    ("x-amz-checksum-type", "COMPOSITE"),
                ],
            ),
            rec("UploadPart", &[("x-amz-checksum-crc32", "AAAAAA==")]),
            rec("UploadPart", &[("x-amz-checksum-crc32", "AAAAAA==")]),
        ];
        let r = relied_on(&runs);
        let ids: Vec<&str> = r.iter().map(|x| x.probe.as_str()).collect();
        assert_eq!(ids, ["checksum.crc32.mpu-composite", "mpu.min-part-size"]);
        assert_eq!(r[0].kind, "CreateMultipartUpload");
        assert_eq!(
            r[0].seen,
            "x-amz-checksum-algorithm: CRC32, x-amz-checksum-type: COMPOSITE"
        );
    }

    #[test]
    fn only_what_the_run_used_is_listed_once_each() {
        let mut del = rec("DeleteObjects", &[]);
        del.rare_mut().request_body = Some(
            "<s3:Delete xmlns:s3=\"http://s3.amazonaws.com/doc/2006-03-01/\"><s3:Object><s3:Key>a</s3:Key></s3:Object>\
             <s3:Object><s3:Key>b</s3:Key></s3:Object></s3:Delete>"
                .into(),
        );
        let runs = [
            rec(
                "PutObject",
                &[("if-none-match", "*"), ("x-amz-checksum-crc32c", "x")],
            ),
            rec("PutObject", &[("if-none-match", "*")]),
            rec("GetObject", &[("range", "bytes=0-99")]),
            rec("GetObject", &[]),
            del,
        ];
        let r = relied_on(&runs);
        let ids: Vec<&str> = r.iter().map(|x| x.probe.as_str()).collect();
        assert_eq!(
            ids,
            [
                "cond.put-if-none-match",
                "checksum.crc32c.single",
                "range.bounds",
                "delete.batch-limit"
            ]
        );
        assert_eq!(r[0].requests, 2);
        assert_eq!(r[3].seen, "2 keys in one DeleteObjects at most");
        assert!(relied_on(&[rec("GetObject", &[])]).is_empty());
    }

    #[test]
    fn a_part_read_and_a_rename_rely_on_their_probes() {
        let ids: Vec<String> = relied_on(&[rec("GetPart", &[]), rec("RenameObject", &[])])
            .into_iter()
            .map(|x| x.probe)
            .collect();
        assert_eq!(ids, ["mpu.get-part", "express.rename"]);
    }

    #[test]
    fn the_newer_checksums_rely_on_their_probes() {
        let runs = [
            rec("PutObject", &[("x-amz-checksum-xxhash64", "AAAAAAAAAAA=")]),
            rec(
                "CreateMultipartUpload",
                &[("x-amz-checksum-algorithm", "XXHASH3")],
            ),
        ];
        let ids: Vec<String> = relied_on(&runs).into_iter().map(|x| x.probe).collect();
        assert!(
            ids.contains(&"checksum.xxhash64.single".to_string()),
            "{ids:?}"
        );
        assert!(
            ids.contains(&"checksum.xxhash3.mpu-composite".to_string()),
            "{ids:?}"
        );
    }

    #[test]
    fn a_conditional_delete_and_a_copy_on_its_destination_rely_on_their_probes() {
        let mut batch = rec("DeleteObjects", &[]);
        batch.rare_mut().request_body =
            Some("<Delete><Object><Key>a</Key><ETag>\"e\"</ETag></Object></Delete>".into());
        let runs = [
            rec("DeleteObject", &[("if-match", "\"e\"")]),
            rec("CopyObject", &[("if-match", "\"e\"")]),
            rec("CopyObject", &[("if-none-match", "*")]),
            batch,
        ];
        let r = relied_on(&runs);
        let by = |id: &str| r.iter().find(|x| x.probe == id).map(|x| x.requests);
        assert_eq!(by("cond.delete-if-match"), Some(2));
        assert_eq!(by("cond.copy-dest-if-match"), Some(1));
        assert_eq!(by("cond.copy-if-match"), Some(1));
        // a batch without ETags relies on none of them
        let mut plain = rec("DeleteObjects", &[]);
        plain.rare_mut().request_body =
            Some("<Delete><Object><Key>a</Key></Object></Delete>".into());
        assert!(
            relied_on(&[plain])
                .iter()
                .all(|x| x.probe != "cond.delete-if-match")
        );
    }
}
