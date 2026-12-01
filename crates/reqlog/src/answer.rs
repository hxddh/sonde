//! What a record says of the answer and the connection beyond its status:
//! the marks the proxy puts on it (`x-sonde-*` response headers, kept by an
//! analysis), and the reader of a 2xx answer that is an error all the same.
//!
//! S3 answers a CompleteMultipartUpload, a CopyObject or an UploadPartCopy
//! 200 before it knows how it ends, and says it failed in the body: an
//! `<Error>` root, after whitespace it sent to keep the connection. A
//! DeleteObjects is answered 200 with an `<Error>` for each key it did not
//! delete. Both are read as the body goes past ([`AnswerScan`]): a few KiB
//! of its start, never the whole, and the program waits for none of it.

use crate::Record;

/// The response header on the first request a client connection carried
/// (one value for all: such records share their header lists).
pub const CONN_HEADER: &str = "x-sonde-conn";
/// [`CONN_HEADER`]'s value.
pub const CONN_NEW: &str = "new";
/// The response header a 2xx answer whose body is an `<Error>` is marked
/// with: its `<Code>`. The body is the record's `errorBody`.
pub const ERROR_HEADER: &str = "x-sonde-error";
/// How many `<Error>`s a DeleteObjects' answer held: keys it did not delete.
pub const DELETE_ERRORS_HEADER: &str = "x-sonde-delete-errors";
/// One of those keys, a header each, at most [`NOT_DELETED_KEPT`].
pub const NOT_DELETED_HEADER: &str = "x-sonde-not-deleted";
/// The most keys not deleted a record names.
pub const NOT_DELETED_KEPT: usize = 100;

/// The most of an answer's start that is kept to read: an `<Error>` is a
/// few hundred bytes.
const HEAD_MAX: usize = 8 << 10;

/// Whether `op`'s 2xx answer may be an error all the same: its body is read
/// as it goes past ([`AnswerScan`]).
pub fn may_answer_error(op: &str) -> bool {
    matches!(
        op,
        "CompleteMultipartUpload" | "CopyObject" | "UploadPartCopy" | "DeleteObjects"
    )
}

/// A 2xx answer's body read as it goes past: its start (after the
/// whitespace S3 sends while it works), and a DeleteObjects' `<Error>`s.
#[derive(Debug, Default)]
pub struct AnswerScan {
    head: Vec<u8>,
    started: bool,
    /// In the XML declaration; then just past it, where its whitespace is
    /// read past too (S3 may send its keep-alive spaces after the
    /// declaration as well as before it).
    in_declaration: bool,
    declared: bool,
    batch: Option<BatchErrors>,
}

/// A DeleteObjects' `<Error>` elements, counted, and the keys of the first
/// [`NOT_DELETED_KEPT`].
#[derive(Debug, Default)]
struct BatchErrors {
    errors: usize,
    keys: Vec<String>,
    /// What is still to read: the open `<Error>` (to [`HEAD_MAX`]), or the
    /// few bytes a tag across two pieces needs.
    buf: Vec<u8>,
    inside: bool,
}

/// What an [`AnswerScan`] read.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Answered {
    /// The body is an `<Error>`: its `<Code>`, and the body (to 8 KiB).
    pub error: Option<(String, String)>,
    /// A DeleteObjects' `<Error>`s: how many, and the first keys.
    pub not_deleted: Option<(usize, Vec<String>)>,
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The text of the first `<name>` in `xml`, entities resolved.
fn field(xml: &str, name: &str) -> Option<String> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    let raw = &xml[start..end];
    Some(quick_xml::escape::unescape(raw).map_or_else(|_| raw.to_string(), |t| t.into_owned()))
}

/// Whether `head` is an `<Error>` document: its root, after an XML
/// declaration and whitespace.
fn is_error_root(head: &[u8]) -> bool {
    let mut rest = head.trim_ascii_start();
    if rest.starts_with(b"<?xml") {
        match find(rest, b"?>") {
            Some(i) => rest = rest[i + 2..].trim_ascii_start(),
            None => return false,
        }
    }
    rest.strip_prefix(b"<Error")
        .is_some_and(|r| matches!(r.first(), Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')))
}

impl AnswerScan {
    /// A scan of `op`'s answer: a DeleteObjects' counts its `<Error>`s.
    pub fn of(op: &str) -> AnswerScan {
        AnswerScan {
            batch: (op == "DeleteObjects").then(BatchErrors::default),
            ..Default::default()
        }
    }

    pub fn feed(&mut self, piece: &[u8]) {
        if let Some(b) = &mut self.batch {
            b.feed(piece);
        }
        let mut piece = piece;
        // the whitespace before the document is read past
        if !self.started {
            piece = piece.trim_ascii_start();
            if piece.is_empty() {
                return;
            }
            self.started = true;
            self.in_declaration = piece.starts_with(b"<?") || piece == b"<";
        }
        // and so is what follows a declaration: S3 may send its spaces
        // after it as well as before it
        if self.in_declaration {
            let end = if self.head.last() == Some(&b'?') && piece.first() == Some(&b'>') {
                Some(1)
            } else {
                find(piece, b"?>").map(|i| i + 2)
            };
            let Some(end) = end else {
                self.keep(piece);
                return;
            };
            self.keep(&piece[..end]);
            (self.in_declaration, self.declared) = (false, true);
            piece = &piece[end..];
        }
        if self.declared {
            piece = piece.trim_ascii_start();
            if piece.is_empty() {
                return;
            }
            self.declared = false;
        }
        self.keep(piece);
    }

    /// `piece` kept, to [`HEAD_MAX`] in all.
    fn keep(&mut self, piece: &[u8]) {
        if self.head.len() < HEAD_MAX {
            let take = piece.len().min(HEAD_MAX - self.head.len());
            self.head.extend_from_slice(&piece[..take]);
        }
    }

    /// What the whole body said.
    pub fn finish(self) -> Answered {
        if is_error_root(&self.head) {
            let body = String::from_utf8_lossy(&self.head).into_owned();
            let code = field(&body, "Code")
                .map(|c| {
                    c.chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
                        .take(64)
                        .collect::<String>()
                })
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| "Error".into());
            return Answered {
                error: Some((code, body)),
                not_deleted: None,
            };
        }
        Answered {
            error: None,
            not_deleted: self
                .batch
                .filter(|b| b.errors > 0)
                .map(|b| (b.errors, b.keys)),
        }
    }
}

impl BatchErrors {
    fn feed(&mut self, piece: &[u8]) {
        const OPEN: &[u8] = b"<Error>";
        const CLOSE: &[u8] = b"</Error>";
        self.buf.extend_from_slice(piece);
        loop {
            if !self.inside {
                match find(&self.buf, OPEN) {
                    Some(i) => {
                        self.buf.drain(..i + OPEN.len());
                        self.inside = true;
                        self.errors += 1;
                    }
                    None => {
                        let keep = self.buf.len().saturating_sub(OPEN.len() - 1);
                        self.buf.drain(..keep);
                        return;
                    }
                }
            } else {
                match find(&self.buf, CLOSE) {
                    Some(j) => {
                        if self.keys.len() < NOT_DELETED_KEPT
                            && let Some(k) = field(&String::from_utf8_lossy(&self.buf[..j]), "Key")
                        {
                            self.keys.push(k);
                        }
                        self.buf.drain(..j + CLOSE.len());
                        self.inside = false;
                    }
                    None => {
                        // one past any `<Error>` S3 writes: its key is not
                        // named, its end still looked for
                        if self.buf.len() > HEAD_MAX {
                            let keep = self.buf.len() - (CLOSE.len() - 1);
                            self.buf.drain(..keep);
                        }
                        return;
                    }
                }
            }
        }
    }
}

impl Answered {
    /// Puts what was read on `r`: an `<Error>` as its body and
    /// [`ERROR_HEADER`], a batch's keys not deleted as headers.
    pub fn mark(self, r: &mut Record) {
        if let Some((code, body)) = self.error {
            r.rare_mut().error_body = Some(body);
            r.lists_mut()
                .response_headers
                .push(crate::Header::new(ERROR_HEADER, code));
        }
        if let Some((errors, keys)) = self.not_deleted {
            let list = &mut r.lists_mut().response_headers;
            list.push(crate::Header::new(DELETE_ERRORS_HEADER, errors.to_string()));
            for k in keys {
                list.push(crate::Header::new(NOT_DELETED_HEADER, k));
            }
        }
    }
}

/// The keys a DeleteObjects' answer said it did not delete, by the marks
/// [`Answered::mark`] left.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct NotDeleted<'a> {
    pub keys: Vec<&'a str>,
    /// More were not deleted than are named: which is not known.
    pub unnamed: bool,
}

impl NotDeleted<'_> {
    /// Whether `key` may still stand: named, or among those not named.
    pub fn stands(&self, key: &str) -> bool {
        self.unnamed || self.keys.contains(&key)
    }
}

impl Record {
    /// Whether this is a 2xx whose body said it failed (an `<Error>` root):
    /// its body is kept as an error's is. Before 34.6.0 none was read.
    pub fn is_error_in_2xx(&self) -> bool {
        self.status.is_some_and(|s| (200..300).contains(&s)) && self.rare().error_body.is_some()
    }

    /// The keys this DeleteObjects' answer did not delete.
    pub fn not_deleted(&self) -> NotDeleted<'_> {
        let mut out = NotDeleted::default();
        let mut errors = 0usize;
        for h in self.response_headers() {
            if h.name.eq_ignore_ascii_case(NOT_DELETED_HEADER) {
                out.keys.push(h.value.as_str());
            } else if h.name.eq_ignore_ascii_case(DELETE_ERRORS_HEADER) {
                errors = h.value.parse().unwrap_or(usize::MAX);
            }
        }
        out.unnamed = errors > out.keys.len();
        out
    }

    /// Whether this request was the first its client connection carried.
    /// None for a record made before 34.6.0, or not by the proxy.
    pub fn opened_connection(&self) -> bool {
        self.header(CONN_HEADER).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(op: &str, body: &[u8], cut: usize) -> Answered {
        let mut s = AnswerScan::of(op);
        s.feed(&body[..cut]);
        s.feed(&body[cut..]);
        s.finish()
    }

    #[test]
    fn an_error_after_whitespace_is_read_wherever_the_pieces_break() {
        let mut body = vec![b' '; 20_000];
        body.extend_from_slice(b"\n<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>InternalError</Code><Message>We encountered an internal error.</Message></Error>");
        for cut in [0, 5, 19_999, 20_010, body.len()] {
            let a = scan("CompleteMultipartUpload", &body, cut);
            let (code, text) = a.error.expect("an error");
            assert_eq!(code, "InternalError");
            assert!(text.starts_with("<?xml"), "{text}");
        }
        // S3's spaces after the declaration, past the 8 KiB kept (the 34.6.0
        // review's find): read past as those before it are
        let mut after = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".to_vec();
        after.extend(vec![b' '; 20_000]);
        after.extend_from_slice(b"<Error><Code>InternalError</Code></Error>");
        for cut in [0, 10, 39, 40, 41, 5_000, 20_030, after.len()] {
            let a = scan("CompleteMultipartUpload", &after, cut);
            assert_eq!(
                a.error.expect("an error").0,
                "InternalError",
                "cut at {cut}"
            );
        }
        let ok = b"<?xml version=\"1.0\"?><CompleteMultipartUploadResult><ETag>x</ETag></CompleteMultipartUploadResult>";
        assert_eq!(scan("CompleteMultipartUpload", ok, 10), Answered::default());
        // an element whose name only starts so is no error
        let other = b"<ErrorDocument/>";
        assert_eq!(scan("CopyObject", other, 3), Answered::default());
    }

    #[test]
    fn a_batchs_errors_are_counted_and_their_keys_named_across_pieces() {
        let body = b"<DeleteResult><Deleted><Key>a</Key></Deleted><Error><Key>b&amp;c</Key><Code>AccessDenied</Code></Error><Deleted><Key>d</Key></Deleted><Error><Key>e</Key><VersionId>1</VersionId><Code>AccessDenied</Code></Error></DeleteResult>";
        for cut in 0..body.len() {
            let a = scan("DeleteObjects", body, cut);
            assert_eq!(a.error, None);
            assert_eq!(
                a.not_deleted,
                Some((2, vec!["b&c".to_string(), "e".to_string()])),
                "cut at {cut}"
            );
        }
        let clean = b"<DeleteResult><Deleted><Key>a</Key></Deleted></DeleteResult>";
        assert_eq!(scan("DeleteObjects", clean, 7).not_deleted, None);
    }

    #[test]
    fn a_batch_keeps_a_few_keys_and_a_few_kib() {
        let mut s = AnswerScan::of("DeleteObjects");
        s.feed(b"<DeleteResult>");
        for i in 0..1000 {
            s.feed(format!("<Error><Key>k{i}</Key><Code>AccessDenied</Code></Error>").as_bytes());
            assert!(s.batch.as_ref().unwrap().buf.len() < 64);
        }
        assert!(s.head.len() <= HEAD_MAX);
        let (n, keys) = s.finish().not_deleted.unwrap();
        assert_eq!((n, keys.len()), (1000, NOT_DELETED_KEPT));
    }

    #[test]
    fn marks_are_read_back() {
        let mut r = Record {
            kind: "DeleteObjects".into(),
            status: Some(200),
            ..Default::default()
        };
        Answered {
            error: None,
            not_deleted: Some((3, vec!["a".into(), "b".into()])),
        }
        .mark(&mut r);
        let nd = r.not_deleted();
        assert_eq!(nd.keys, ["a", "b"]);
        assert!(nd.unnamed && nd.stands("z"));
        assert!(!r.is_error());
        let mut c = Record {
            kind: "CompleteMultipartUpload".into(),
            status: Some(200),
            ..Default::default()
        };
        Answered {
            error: Some(("InternalError".into(), "<Error/>".into())),
            not_deleted: None,
        }
        .mark(&mut c);
        assert!(c.is_error() && c.is_error_in_2xx());
        assert_eq!(c.header(ERROR_HEADER), Some("InternalError"));
    }
}
