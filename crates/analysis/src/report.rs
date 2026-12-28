//! A run made safe to hand to someone outside (`sonde share --redact`):
//! names of buckets and keys become stable tokens, the headers analysis reads
//! are kept with what names a thing in them a token, and everything else a
//! request carried besides its shape is dropped. The page itself is the viewer's
//! ([`crate::share`]).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::run::RunFile;

/// Path segments that say what a layout is, not what the data is: kept.
const STRUCTURAL: &[&str] = &[
    "_delta_log",
    "_last_checkpoint",
    "metadata",
    "data",
    "manifest",
    "manifests",
    "wal",
    "compacted",
    "compactions",
    "checkpoints",
    "gc",
    "snapshots",
    "_lakefs",
    "tmp",
];

/// File types a key keeps when redacted: the kind of data, not its name.
/// Anything else after a dot (`john.smith`) is part of the name.
const FILE_TYPES: &[&str] = &[
    "parquet",
    "orc",
    "avro",
    "arrow",
    "ipc",
    "json",
    "jsonl",
    "ndjson",
    "csv",
    "tsv",
    "txt",
    "log",
    "xml",
    "yaml",
    "yml",
    "md",
    "html",
    "sst",
    "wal",
    "manifest",
    "metadata",
    "checkpoint",
    "crc",
    "idx",
    "db",
    "sqlite",
    "pb",
    "bin",
    "dat",
    "gz",
    "zst",
    "lz4",
    "snappy",
    "bz2",
    "xz",
    "zip",
    "tar",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "webp",
    "mov",
    "mp4",
    "pdf",
];

/// Query parameters whose values say how, not what: kept as they are.
const PLAIN_QUERY: &[&str] = &[
    "list-type",
    "max-keys",
    "max-uploads",
    "max-parts",
    "delimiter",
    "encoding-type",
    "fetch-owner",
    "partNumber",
    "part-number-marker",
    "uploads",
    "versions",
    "versioning",
    "x-id",
    "acl",
    "tagging",
    "lifecycle",
    "location",
    "policy",
    "cors",
    "delete",
    "attributes",
    "restore",
    "object-lock",
    "retention",
    "legal-hold",
    "torrent",
    "select",
    "select-type",
];

/// The name a redacted page gives the run it is compared with: its file's
/// name is the user's own words (a customer, a ticket, an account).
pub const ANOTHER_RUN: &str = "another run";

/// Whether a name made of digits says where in a layout or when, not who:
/// a number of at most 8 digits (a year, a day, `20260102`, a small
/// count), a counter padded with zeros to 16 digits or more (a log's
/// `00000000000000000010`), or a date with what follows it in twos
/// (`2026-01-02`, `2026_01_02_15`). Any other is taken for an id: an
/// account's 12 digits, an address (`10.1.2.3`), a card's or a person's
/// number in groups (`1234-5678`, `123-45-6789`).
fn plain_number(name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if digits(name) {
        return name.len() <= 8 || (name.len() >= 16 && name.starts_with("00"));
    }
    let parts: Vec<&str> = name.split(['-', '_']).collect();
    (2..=6).contains(&parts.len())
        && parts[0].len() == 4
        && parts.iter().all(|p| digits(p))
        && parts[1..].iter().all(|p| p.len() == 2)
}

struct Redactor {
    salt: u64,
}

impl Redactor {
    fn token(&self, s: &str) -> String {
        let mut h = DefaultHasher::new();
        self.salt.hash(&mut h);
        s.hash(&mut h);
        format!("{:08x}", h.finish() as u32)
    }

    fn segment(&self, seg: &str) -> String {
        if seg.is_empty()
            || STRUCTURAL.contains(&seg)
            || seg.chars().all(|c| c == '.' || c == '-' || c == '_')
            || plain_number(seg)
        {
            return seg.to_string();
        }
        // keep what kind of file it is: `.parquet`, `.json`, `.sst`
        match seg.rsplit_once('.') {
            Some((stem, ext))
                if !stem.is_empty() && FILE_TYPES.contains(&ext.to_ascii_lowercase().as_str()) =>
            {
                // a numbered file keeps its number: 00000000000000000010.json
                if plain_number(stem) {
                    seg.to_string()
                } else {
                    format!("{}.{ext}", self.token(stem))
                }
            }
            _ => self.token(seg),
        }
    }

    fn path(&self, p: &str) -> String {
        p.split('/')
            .map(|s| self.segment(s))
            .collect::<Vec<_>>()
            .join("/")
    }

    fn bucket(&self, b: &str) -> String {
        format!("bucket-{}", self.token(b))
    }

    /// `n` hex digits standing for `s` (a trace's id keeps its form).
    fn hex(&self, s: &str, n: usize) -> String {
        (0..n.div_ceil(8))
            .map(|i| self.token(&format!("{i}:{s}")))
            .collect::<String>()[..n]
            .to_string()
    }

    /// A source a copy or a rename names (`/bucket/key?versionId=…`, or a
    /// rename's key alone), as the record's own bucket and key are
    /// redacted: what it names still compares with what the run wrote.
    fn source(&self, v: &str, bucket_first: bool) -> String {
        let (place, query) = v.split_once('?').map_or((v, None), |(p, q)| (p, Some(q)));
        let place = percent_encoding::percent_decode_str(place).decode_utf8_lossy();
        let slash = place.starts_with('/');
        let bare = place.trim_start_matches('/');
        let named = match bare.split_once('/') {
            Some((b, k)) if bucket_first || slash => {
                format!(
                    "{}{}/{}",
                    if slash { "/" } else { "" },
                    self.bucket(b),
                    self.path(k)
                )
            }
            _ if bucket_first => self.bucket(bare),
            _ => format!("{}{}", if slash { "/" } else { "" }, self.path(bare)),
        };
        match query {
            // a version: a token, as a `versionId` query's
            Some(q) => {
                let q: Vec<String> = q
                    .split('&')
                    .map(|p| match p.split_once('=') {
                        Some((k, v)) => format!("{k}={}", self.token(v)),
                        None => p.to_string(),
                    })
                    .collect();
                format!("{named}?{}", q.join("&"))
            }
            None => named,
        }
    }

    /// A user agent's products sonde reads (an SDK, an engine: [`known_product`]),
    /// and none other: an application's own name, a host's, are the user's.
    ///
    /// [`known_product`]: sonde_proxy::callers::known_product
    fn user_agent(&self, ua: &str) -> String {
        ua.split_whitespace()
            .filter(|p| {
                let product = p.split_once('/').map_or(*p, |(n, _)| n);
                p.eq_ignore_ascii_case("app/Trino")
                    || sonde_proxy::callers::known_product(product.trim_end_matches(','))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A header analysis reads, its value with nothing in it that names the
    /// data, the program or its user: what is a name becomes a token, as
    /// the record's own names do; how a request went is kept.
    fn header(&self, name: &str, value: &str) -> String {
        let n = name.to_ascii_lowercase();
        match n.as_str() {
            "user-agent" => self.user_agent(value),
            "x-amz-copy-source" => self.source(value, true),
            "x-amz-rename-source" => self.source(value, false),
            reqlog::NOT_DELETED_HEADER | "x-sonde-hidden" | sonde_proxy::fault::OTHER_HEADER => {
                self.path(value)
            }
            "traceparent" => {
                let p: Vec<&str> = value.split('-').collect();
                let hex2 = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit());
                match p.as_slice() {
                    [v, trace, span, flags] if hex2(v) && hex2(flags) => format!(
                        "{v}-{}-{}-{flags}",
                        self.hex(trace, trace.len()),
                        self.hex(span, span.len())
                    ),
                    _ => self.token(value),
                }
            }
            reqlog::LISTED_HEADER => reqlog::renamed(value, &|k| self.path(k)),
            // a version, an ETag, a call, a caller's place, a body's hash: an
            // id, or one that names a file and line
            "x-amz-version-id"
            | "x-amz-copy-source-version-id"
            | "amz-sdk-invocation-id"
            | "x-sonde-body-sha256" => self.token(value),
            // a condition on an ETag: `*` says create, any other is an id
            _ if (n.starts_with("if-") || n.starts_with("x-amz-copy-source-if-"))
                && n.ends_with("match") =>
            {
                if value.trim() == "*" {
                    value.to_string()
                } else {
                    self.token(value)
                }
            }
            "if-range" => {
                let t = value.trim();
                if t.starts_with('"') || t.starts_with("W/") {
                    self.token(value)
                } else {
                    value.to_string()
                }
            }
            // frame by frame: a line of one path is the same line of another
            "x-sonde-caller" | "x-sonde-path" => crate::vitals::by_frame(value, &|f| self.token(f)),
            "x-sonde-pid" => value.to_string(),
            // (a package the reader knows; the user's own is its name)
            "x-sonde-caller-by" => crate::vitals::redacted_by(value),
            // known safe sonde metadata headers; any unknown x-sonde-* is tokenized
            "x-sonde-conn"
            | "x-sonde-error"
            | "x-sonde-delete-errors"
            | "x-sonde-keys"
            | "x-sonde-more"
            | reqlog::UNLISTED_HEADER
            | "x-sonde-content"
            | "x-sonde-given-up"
            | "x-sonde-proxy"
            | "x-sonde-policy"
            | "x-sonde-fault"
            | "x-sonde-store-status"
            | "x-sonde-cut-at"
            | "x-sonde-chunk"
            | "x-sonde-sent"
            | "x-sonde-note" => value.to_string(),
            _ if n.starts_with("x-sonde-") => self.token(value),
            _ => value.to_string(),
        }
    }
}

/// Whether a header analysis reads may go on a redacted page: none that
/// carries a secret (a copy's SSE-C key).
fn kept_redacted(name: &str) -> bool {
    crate::run::read_by_analysis(name)
        && !name
            .to_ascii_lowercase()
            .starts_with("x-amz-copy-source-server-side-encryption")
}

/// Makes a run safe to hand on: bucket names and every key segment
/// become tokens (the same name, the same token, within this run; the
/// layout's own names, file types and the numbers that are no one's id
/// ([`plain_number`]) are kept); the headers analysis reads are kept
/// ([`crate::run::read_by_analysis`]), their names tokens (34.8: a run read
/// with none had no connections, listed keys, retries or sonde's own
/// answers); other headers, bodies, request ids, URLs, the program's output
/// and its arguments are dropped.
pub fn redact(s: &mut RunFile) {
    redact_all(&mut [s]);
}

/// [`redact`] of runs shown together (a run and its baseline): the same
/// name, the same token, in each, so what they share still compares.
pub fn redact_all(runs: &mut [&mut RunFile]) {
    let r = Redactor {
        salt: rand::random(),
    };
    for s in runs {
        redact_with(s, &r);
    }
}

fn redact_with(s: &mut RunFile, r: &Redactor) {
    s.header.url = String::new();
    s.header.endpoint = "endpoint".into();
    s.header.region = String::new();
    s.header.name = None;
    s.header.cwd = None;
    s.header.ca_file = None;
    // a trial's clean run by its file's name: the user's words (a name given
    // with `-o`), as the compared run's file is never named
    s.header.trial_of = None;
    // the commit says which change; a branch's name may say whose
    if let Some(g) = &mut s.header.git {
        g.branch = None;
    }
    // the program's name only: never a variable set before it (a key, say)
    s.header.command = s
        .header
        .command
        .as_deref()
        .map(|c| crate::program::program_name(c).unwrap_or_default());
    s.logs.clear();
    s.vitals.rename(&|place| r.token(place));
    // (which reads got another content is told without the ETags)
    crate::run::mark_contents_of(&mut s.records);
    crate::moved::mark_of(&mut s.records);
    for rec in &mut s.records {
        rec.bucket = rec.bucket.as_deref().map(|b| r.bucket(b).into());
        rec.key = rec.key.as_deref().map(|k| r.path(k).into());
        if rec.lists.is_some() {
            let l = rec.lists_mut();
            for (k, v) in &mut l.query {
                if matches!(
                    k.as_str(),
                    "prefix" | "start-after" | "marker" | "key-marker"
                ) {
                    *v = r.path(v).into();
                } else if !PLAIN_QUERY.contains(&k.as_str()) && !v.is_empty() {
                    // ids, tokens, response-* overrides (a file name), an app's own
                    *v = r.token(v).into();
                }
            }
            // the headers analysis reads (connections, keys listed, retries,
            // sonde's own answers, conditions, copies), their names tokens
            l.request_headers.retain(|h| kept_redacted(&h.name));
            l.response_headers.retain(|h| kept_redacted(&h.name));
            for h in l.request_headers.iter_mut().chain(&mut l.response_headers) {
                h.value = r.header(&h.name, &h.value).into();
            }
            // who asked (an IAM ARN: account and user)
            l.requester = None;
        }
        let x = rec.rare_mut();
        x.endpoint = "endpoint".into();
        x.url = String::new();
        x.job = None;
        // what failed, not where: the message names the URL
        x.transport_error = x
            .transport_error
            .as_ref()
            .map(|_| "the request did not reach the store".to_string());
        x.request_body = None;
        x.request_id = None;
        x.host_id = None;
        // from where
        x.region = None;
        // the S3 error code says what went wrong; the message may name things
        x.error_body = x.error_body.as_deref().and_then(|b| {
            let (_, after) = b.split_once("<Code>")?;
            let (code, _) = after.split_once("</Code>")?;
            Some(format!("<Error><Code>{code}</Code></Error>"))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::RequestPrices;
    use crate::run::RunHeader;
    use chrono::DateTime;
    use reqlog::Record;

    fn run() -> RunFile {
        let rec = |id: u64, key: &str| {
            Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10).unwrap(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("acme-payroll".into()),
            key: Some(key.into()),
            status: Some(404),
            latency_ms: 4.0,
            rare: reqlog::Rare {
                url: "https://acme-payroll.s3.amazonaws.com/x".into(),
                error_body: Some("<Error><Code>NoSuchKey</Code><Message>acme-payroll/2026/alice.parquet</Message></Error>".into()),
                request_id: Some("REQ".into()),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        }
        };
        RunFile {
            header: RunHeader::new(
                "prod",
                "https://s3.amazonaws.com",
                "us-east-1",
                Some("/opt/etl/run --secret=x".into()),
            ),
            records: vec![
                rec(1, "2026/alice.parquet"),
                rec(2, "2026/alice.parquet"),
                rec(3, "tables/t/_delta_log/00000000000000000010.json"),
            ],
            logs: vec![],
            vitals: Default::default(),
            afresh: false,
        }
    }

    #[test]
    fn a_redacted_run_keeps_its_shape_and_none_of_its_names() {
        let mut s = run();
        redact(&mut s);
        let page =
            serde_json::to_string(&crate::share::run_json(&s, &RequestPrices::default())).unwrap();
        for secret in [
            "acme",
            "alice",
            "payroll",
            "prod",
            "--secret",
            "REQ",
            "amazonaws",
        ] {
            assert!(!page.contains(secret), "{secret} leaked");
        }
        // the same key, the same token; the layout's names and numbers kept
        assert_eq!(s.records[0].key, s.records[1].key);
        assert!(s.records[0].key.as_deref().unwrap().starts_with("2026/"));
        assert!(s.records[0].key.as_deref().unwrap().ends_with(".parquet"));
        assert!(
            s.records[2]
                .key
                .as_deref()
                .unwrap()
                .ends_with("/_delta_log/00000000000000000010.json")
        );
        assert_eq!(
            s.records[0].rare().error_body.as_deref(),
            Some("<Error><Code>NoSuchKey</Code></Error>")
        );
        assert_eq!(s.header.command.as_deref(), Some("run"));
    }

    /// 34.8: a redacted run keeps the headers analysis reads, their names
    /// tokens: its connections, the keys its listings returned, its retries,
    /// what it was billed, the keys a batch did not delete and its copies'
    /// sources read as before (34.7 cleared every header first), and no
    /// secret or name survives on the page.
    #[test]
    fn a_redacted_run_reads_as_it_did_and_names_nothing() {
        use reqlog::Header;
        let rec = |id: u64,
                   method: &str,
                   kind: &str,
                   key: Option<&str>,
                   status: u16,
                   mut req: Vec<Header>,
                   resp: Vec<Header>| {
            let mut r = Record {
                id,
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10).unwrap(),
                method: method.into(),
                kind: kind.into(),
                bucket: Some("acme-payroll".into()),
                key: key.map(Into::into),
                status: Some(status),
                latency_ms: 4.0,
                ..Default::default()
            };
            req.push(Header::new(
                "authorization",
                "AWS4-HMAC-SHA256 Credential=AKIASECRETKEY/x",
            ));
            req.push(Header::new(
                "user-agent",
                "acme-etl/2.1 boto3/1.34.5 md/hostname#alice-laptop",
            ));
            req.push(Header::new(
                "x-sonde-caller",
                "/home/alice/etl/payroll.py:42",
            ));
            req.push(Header::new(
                "traceparent",
                "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
            ));
            r.lists_mut().request_headers = req;
            r.lists_mut().response_headers = resp;
            r
        };
        let call = |id: &str, n: u32| {
            vec![
                Header::new("amz-sdk-invocation-id", id),
                Header::new("amz-sdk-request", format!("attempt={n}; max=3")),
            ]
        };
        let mut s = run();
        s.records = vec![
            rec(
                1,
                "GET",
                "ListObjectsV2",
                None,
                200,
                vec![],
                vec![
                    Header::new(reqlog::CONN_HEADER, reqlog::CONN_NEW),
                    Header::new(reqlog::KEYS_HEADER, "120"),
                    Header::new(
                        reqlog::LISTED_HEADER,
                        "1700000000 7 2026/bob.parquet\n1700000000 9 2026/alice.parquet\n",
                    ),
                ],
            ),
            rec(
                2,
                "PUT",
                "PutObject",
                Some("2026/alice.parquet"),
                503,
                call("call-alice-1", 1),
                vec![],
            ),
            rec(
                3,
                "PUT",
                "PutObject",
                Some("2026/alice.parquet"),
                200,
                call("call-alice-1", 2),
                vec![
                    Header::new(reqlog::CONN_HEADER, reqlog::CONN_NEW),
                    Header::new("x-amz-version-id", "v-alice-1"),
                ],
            ),
            rec(
                4,
                "PUT",
                "CopyObject",
                Some("2026/bob.parquet"),
                200,
                vec![
                    Header::new(
                        "x-amz-copy-source",
                        "/acme-payroll/2026/alice.parquet?versionId=v-alice-1",
                    ),
                    Header::new(
                        "x-amz-copy-source-server-side-encryption-customer-key",
                        "c2VjcmV0LWtleQ==",
                    ),
                    Header::new("if-none-match", "*"),
                ],
                vec![],
            ),
            rec(
                5,
                "POST",
                "DeleteObjects",
                None,
                200,
                vec![],
                vec![
                    Header::new(reqlog::DELETE_ERRORS_HEADER, "1"),
                    Header::new(reqlog::NOT_DELETED_HEADER, "2026/bob.parquet"),
                ],
            ),
        ];
        let before = s.records.clone();
        redact(&mut s);
        let prices = RequestPrices::default();
        let (a, b) = (
            crate::signals::signals(&before, &prices),
            crate::signals::signals(&s.records, &prices),
        );
        assert_eq!(a.connections, Some(2));
        assert_eq!((b.connections, &b.listing), (a.connections, &a.listing));
        assert_eq!(b.listing.as_ref().map(|l| l.keys), Some(120));
        assert_eq!(a.errors.retries_total, 1);
        assert_eq!(
            (b.errors.retries_total, &b.errors.retries),
            (a.errors.retries_total, &a.errors.retries)
        );
        assert_eq!(b.cost, a.cost);
        assert_eq!(b.statuses, a.statuses);
        // the batch's key not deleted, and the copy's source: the keys the
        // run wrote, as they are redacted
        assert_eq!(
            s.records[4].not_deleted().keys,
            [s.records[3].key.as_deref().unwrap()]
        );
        assert_eq!(
            crate::stored::copy_source(&s.records[3]),
            Some((
                s.records[2].bucket.as_deref().unwrap().to_string(),
                s.records[2].key.as_deref().unwrap().to_string()
            ))
        );
        // what the listing named: the keys the run wrote, as they are redacted
        let listed = s.records[0].header(reqlog::LISTED_HEADER).unwrap();
        let named: Vec<(String, u64)> = reqlog::named(listed)
            .map(|(k, _, size)| (k.into_owned(), size))
            .collect();
        let key = |i: usize| s.records[i].key.as_deref().unwrap().to_string();
        assert_eq!(named, [(key(3), 7), (key(2), 9)]);
        // the SDK said, the program's own name and its host not
        let header = |i: usize, n: &str| {
            s.records[i]
                .request_headers()
                .iter()
                .find(|h| h.name.as_str() == n)
                .map(|h| h.value.as_str().to_string())
        };
        assert_eq!(header(1, "user-agent").as_deref(), Some("boto3/1.34.5"));
        assert_eq!(header(3, "if-none-match").as_deref(), Some("*"));
        // the attempts of one call are still one call's
        assert_eq!(
            header(1, "amz-sdk-invocation-id"),
            header(2, "amz-sdk-invocation-id")
        );
        // a trace's id keeps its form, so the run's traces still read
        assert!(sonde_proxy::callers::trace(&s.records[1]).is_some());
        let page = serde_json::to_string(&crate::share::run_json(&s, &prices)).unwrap()
            + &serde_json::to_string(&s.records).unwrap();
        for secret in [
            "acme",
            "alice",
            "payroll",
            "bob",
            "AKIA",
            "SECRET",
            "c2VjcmV0",
            "authorization",
            "server-side-encryption",
            "hostname",
            "laptop",
            "payroll.py",
            "call-alice",
            "v-alice",
            "0af7651916cd43dd8448eb211c80319c",
        ] {
            assert!(!page.contains(secret), "{secret} leaked");
        }
    }

    /// A trial names its clean run by that file's name, the user's words
    /// (`-o acct-123456789012-alice.sonde`): a redacted page does not.
    #[test]
    fn a_redacted_trial_does_not_name_its_clean_runs_file() {
        let mut s = run();
        s.header.scenario = Some("slowdown".into());
        s.header.trial_of = Some("acct-123456789012-alice.sonde".into());
        redact(&mut s);
        let page =
            serde_json::to_string(&crate::share::run_json(&s, &RequestPrices::default())).unwrap();
        for held in ["acct-", "123456789012", "alice"] {
            assert!(!page.contains(held), "{held}: {page}");
        }
        assert!(page.contains("slowdown"));
    }

    #[test]
    fn nothing_that_names_the_data_survives_redaction() {
        let mut s = run();
        let r = &mut s.records[0];
        r.key = Some("hr/john.smith".into());
        r.rare_mut().job = Some("payroll-alice".into());
        r.rare_mut().transport_error = Some(
            "error sending request for url (https://acme-payroll.s3.amazonaws.com/hr/alice)".into(),
        );
        r.lists_mut().query = vec![
            (
                "response-content-disposition".into(),
                "attachment; filename=alice-salary.csv".into(),
            ),
            ("list-type".into(), "2".into()),
        ];
        redact(&mut s);
        let doc = serde_json::to_string(&s.records).unwrap();
        for secret in ["smith", "alice", "payroll", "amazonaws"] {
            assert!(!doc.contains(secret), "{secret} leaked: {doc}");
        }
        assert!(doc.contains("\"list-type\",\"2\""));
    }

    /// 33.0's review: a segment of digits, dots and dashes was kept as the
    /// layout's own, so an account id, an address or a person's number in a
    /// key reached the page.
    #[test]
    fn an_id_made_of_digits_does_not_survive_redaction() {
        let ids = [
            "123456789012",
            "10.1.2.3",
            "550-12-3456",
            "4111-1111-1111-1111",
            "1234-5678",
            "0f8fad5b-d9cb-469f-a165-70867728950e",
            "555_010_9999",
            "1650000000123",
        ];
        let mut s = run();
        let like = s.records[0].clone();
        s.records.clear();
        let mut add = |key: String, prefix: Option<String>| {
            let mut r = like.clone();
            r.id = s.records.len() as u64 + 1;
            r.key = Some(key.into());
            if let Some(p) = prefix {
                r.kind = "ListObjectsV2".into();
                r.lists_mut().query = vec![("prefix".into(), p.into())];
            }
            s.records.push(r);
        };
        for id in ids {
            add(
                format!("AWSLogs/{id}/CloudTrail/2026/01/02/{id}_x.json"),
                None,
            );
            add(format!("hosts/{id}"), None);
            add(format!("by-id/{id}.json"), None);
            add("list".into(), Some(format!("accounts/{id}/")));
        }
        // what says when and where in a layout, kept
        add("t/_delta_log/00000000000000000010.json".into(), None);
        add("logs/2026/01/02/2026-01-02-15/part-7.parquet".into(), None);
        add("days/20260102/2026_01_02.csv".into(), None);
        let kept = s.records.len() - 3;
        redact(&mut s);
        let doc =
            serde_json::to_string(&crate::share::run_json(&s, &RequestPrices::default())).unwrap();
        let mut page = Vec::new();
        // (a build without the viewer refuses the page: the document is what it holds)
        let page = match crate::share::write_page(
            &s,
            None,
            &RequestPrices::default(),
            None,
            None,
            &mut page,
        ) {
            Ok(()) => String::from_utf8_lossy(&page).into_owned(),
            Err(_) => String::new(),
        };
        for id in ids {
            assert!(!doc.contains(id), "{id} leaked");
            assert!(!page.contains(id), "{id} leaked into the page");
        }
        let key = |i: usize| s.records[kept + i].key.as_deref().unwrap().to_string();
        assert!(
            key(0).ends_with("/_delta_log/00000000000000000010.json"),
            "{}",
            key(0)
        );
        assert!(key(1).contains("/2026/01/02/2026-01-02-15/"), "{}", key(1));
        assert_eq!(key(2).split_once('/').unwrap().1, "20260102/2026_01_02.csv");
    }

    #[test]
    fn who_sent_a_request_and_from_which_region_do_not_survive_redaction() {
        let mut s = run();
        s.records[0].lists_mut().requester = Some("arn:aws:iam::123456789012:user/alice".into());
        s.records[0].rare_mut().region = Some("eu-west-3".into());
        s.header.region = "eu-west-3".into();
        redact(&mut s);
        let doc =
            serde_json::to_string(&crate::share::run_json(&s, &RequestPrices::default())).unwrap();
        for secret in ["123456789012", "alice", "eu-west-3"] {
            assert!(!doc.contains(secret), "{secret} leaked");
        }
    }

    #[test]
    fn redaction_clears_program_name_unclosed_code_and_sensitive_headers() {
        let mut s = run();
        s.header.name = Some("acme-secret-pipeline".into());
        s.records[0].rare_mut().error_body = Some("<Error><Code>secret-unclosed-payload".into());
        s.records[0].lists_mut().request_headers.extend([
            reqlog::Header::new("if-range", "\"deadbeef-secret-etag\""),
            reqlog::Header::new("traceparent", "secret-trace-id-01"),
            reqlog::Header::new("x-sonde-custom", "secret-custom-val"),
        ]);
        s.records[0]
            .lists_mut()
            .response_headers
            .push(reqlog::Header::new("x-sonde-keys", "42"));
        redact(&mut s);
        assert_eq!(s.header.name, None);
        assert_eq!(s.records[0].rare().error_body, None);
        let doc =
            serde_json::to_string(&crate::share::run_json(&s, &RequestPrices::default())).unwrap();
        for secret in [
            "acme-secret-pipeline",
            "secret-unclosed-payload",
            "deadbeef-secret-etag",
            "secret-trace-id",
            "secret-custom-val",
        ] {
            assert!(!doc.contains(secret), "{secret} leaked");
        }
        assert_eq!(s.records[0].header("x-sonde-keys"), Some("42"));
    }

    #[test]
    fn redaction_leaves_no_line_of_the_program_in_what_it_was_doing() {
        use crate::vitals::{Line, PlacesLine};
        let mut s = run();
        let start = s.records[0].time.timestamp_micros() - 50_000;
        s.header.program_start = chrono::DateTime::from_timestamp_micros(start);
        s.header.program_ms = Some(60_000.0);
        s.vitals.add(Line::Places(PlacesLine {
            pid: 1,
            time: start,
            known: 0,
            names: vec!["acme_payroll/salaries.py:7 pay_everyone".into()],
            at: vec![[0, 59_000_000, 0, -1]],
            ..Default::default()
        }));
        s.vitals.settle();
        s.vitals.name_callers(&mut s.records);
        let doc = |s: &RunFile| {
            serde_json::to_string(&crate::share::run_json(s, &RequestPrices::default())).unwrap()
        };
        let why = |d: &str| {
            serde_json::from_str::<serde_json::Value>(d).unwrap()["why"]["timeline"]["lines"]
                .as_array()
                .map_or(0, Vec::len)
        };
        let open = doc(&s);
        assert!(open.contains("salaries.py:7"));
        assert_eq!(why(&open), 1);
        redact(&mut s);
        let shut = doc(&s);
        for secret in ["acme_payroll", "salaries", "pay_everyone"] {
            assert!(!shut.contains(secret), "{secret} leaked");
        }
        // the line is still one, by a token
        assert_eq!(why(&shut), 1);
    }
}
