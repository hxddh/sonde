use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use std::borrow::Cow;

use crate::{Lists, Millis, Name, Size};

/// A header's name or value: text that the records repeating it share. A
/// run of a million requests says `user-agent` and its value a million
/// times; kept once each, a record's headers are a third of the size. It
/// reads as a `str` everywhere, and is written to a file as one.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Text(arcstr::ArcStr);

/// How many texts a thread remembers to share (the newest at each place).
const SHARED: usize = 2048;
/// Longer texts are not looked for: they are seldom repeated.
const SHARED_LEN: usize = 512;

thread_local! {
    static RECENT: std::cell::RefCell<Vec<Option<arcstr::ArcStr>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl Text {
    /// `s` as a text: the one a recent equal text is kept as, when there is one.
    pub fn new(s: &str) -> Text {
        if s.len() > SHARED_LEN {
            return Text(s.into());
        }
        // FNV-1a
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in s.as_bytes() {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        let at = (h ^ (h >> 32)) as usize % SHARED;
        RECENT
            .try_with(|recent| {
                let mut recent = recent.borrow_mut();
                if recent.is_empty() {
                    recent.resize(SHARED, None);
                }
                match &recent[at] {
                    Some(t) if **t == *s => Text(t.clone()),
                    _ => {
                        let t: arcstr::ArcStr = s.into();
                        recent[at] = Some(t.clone());
                        Text(t)
                    }
                }
            })
            .unwrap_or_else(|_| Text(s.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Text {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl Default for Text {
    fn default() -> Self {
        Text::new("")
    }
}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Text::new(s)
    }
}

impl From<String> for Text {
    fn from(s: String) -> Self {
        Text::new(&s)
    }
}

impl From<&String> for Text {
    fn from(s: &String) -> Self {
        Text::new(s)
    }
}

impl From<Text> for String {
    fn from(t: Text) -> Self {
        t.0.as_str().to_owned()
    }
}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        &*self.0 == other.as_str()
    }
}

impl PartialEq<Text> for str {
    fn eq(&self, other: &Text) -> bool {
        self == &*other.0
    }
}

impl PartialEq<Text> for &str {
    fn eq(&self, other: &Text) -> bool {
        *self == &*other.0
    }
}

impl PartialEq<Text> for String {
    fn eq(&self, other: &Text) -> bool {
        self.as_str() == &*other.0
    }
}

impl Serialize for Text {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = Text;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a string")
            }
            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<Text, E> {
                Ok(Text::new(s))
            }
        }
        d.deserialize_str(V)
    }
}

/// One header, as sent or received (names keep their case on the wire;
/// comparisons ignore it).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Header {
    pub name: Text,
    pub value: Text,
}

impl Header {
    pub fn new(name: impl AsRef<str>, value: impl AsRef<str>) -> Self {
        Header {
            name: Text::new(name.as_ref()),
            value: Text::new(value.as_ref()),
        }
    }
}

/// One HTTP exchange with an object store. Every field is redacted when the
/// record is built ([`Record::redacted`]), never later.
///
/// What every request has is held here, in 104 bytes. Its query and
/// headers are behind one pointer ([`Record::lists`]) that the records
/// holding the same share. What few have (an error's body, a transport
/// error, a fault's mark) and what no analysis reads (the URL, the store's
/// ids, the endpoint and region) is behind another ([`Record::rare`]),
/// which a record read for its analysis has only when it failed or was
/// marked. Written to a file and sent to the app as one flat object.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Record {
    /// Monotonic id within the log (assigned by [`crate::RequestLog::push`]).
    pub id: u64,
    pub time: DateTime<Utc>,
    /// `None` when no response arrived (a transport error).
    pub status: Option<u16>,
    /// The request's kind: the S3 API call, such as `ListObjectsV2`.
    pub kind: Name,
    pub method: Name,
    /// Its bucket: data, not a word of a small vocabulary ([`Name`]), so a
    /// text the run's records share, gone with the run (41.0, D-3: past
    /// 65,533 buckets, a process's names read `…`).
    pub bucket: Option<Text>,
    /// How many times sonde's own client (a replay, sonde's own calls) sent
    /// the request again before this outcome. A program's SDK retrying
    /// through the proxy sends each attempt as a record of its own: 0 here,
    /// numbered in its `amz-sdk-request` header (sonde counts those records
    /// as retries: one here too would be counted twice).
    pub retries: u16,
    pub latency_ms: f64,
    /// How long until the response's first byte: the proxy's measure, or the
    /// turnaround an access log gives (S3's time to its first byte).
    pub first_byte_ms: Millis,
    /// What of its time went on the program ([`Waited`]).
    pub waited: Waited,
    /// Bytes of the request body, when known.
    pub request_bytes: Size,
    /// Bytes of the response body read, when known.
    pub response_bytes: Size,
    pub key: Option<Text>,
    /// Its query and headers ([`Lists`]): `None` when they would be empty.
    pub lists: Option<std::sync::Arc<Lists>>,
    /// The rest ([`Rare`]): `None` when it would be empty.
    pub rare: Option<Box<Rare>>,
}

/// How long, in ms, a request waited for the program rather than for the
/// store: for the pieces of its body (`sending`, before the answer's first
/// byte), and for the program to take the answer (`taking`, after it). Zero
/// where there was none, or the recording does not say (before 52.0, an
/// imported log's).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Waited {
    pub sending: f32,
    pub taking: f32,
}

/// A request's time, split between who it waited for: the parts add up to
/// its [`Record::latency_ms`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Split {
    /// The program: its body to come, its answer to be taken.
    pub program: f64,
    /// The store, until the answer's first byte (all of its time where the
    /// record does not say when that came).
    pub store: f64,
    /// The answer's bytes, after the first.
    pub transfer: f64,
}

impl Record {
    /// Its time by who it waited for.
    pub fn split(&self) -> Split {
        let all = if self.latency_ms.is_finite() {
            self.latency_ms.max(0.0)
        } else {
            0.0
        };
        let first = self.first_byte_ms.get().map_or(all, |f| f.clamp(0.0, all));
        let within = |ms: f32, of: f64| if ms > 0.0 { (ms as f64).min(of) } else { 0.0 };
        let sending = within(self.waited.sending, first);
        let taking = within(self.waited.taking, all - first);
        Split {
            program: sending + taking,
            store: first - sending,
            transfer: all - first - taking,
        }
    }
}

/// What of a record few requests have, or no analysis reads.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rare {
    /// The endpoint's configured id (never its credentials).
    pub endpoint: String,
    /// The full URL, with presign / signature query parameters masked.
    pub url: String,
    /// The region used for signing, for "copy as aws cli".
    pub region: Option<String>,
    pub request_id: Option<String>,
    pub host_id: Option<String>,
    /// The raw error body (XML usually), kept verbatim up to 64 KiB.
    pub error_body: Option<String>,
    /// A control request's body (the XML of DeleteObjects, a lifecycle rule,
    /// …), kept so the request can be replayed; never object data.
    pub request_body: Option<String>,
    /// The body was longer than what is kept: replaying it would send another document.
    pub request_body_truncated: bool,
    /// A transport error (DNS, TLS, timeout), when there was no response.
    pub transport_error: Option<String>,
    /// The job this request belongs to, if any.
    pub job: Option<String>,
    /// The fault scenario that answered this request in the store's place
    /// (or delayed it, or lost its answer): sonde's doing, not the store's.
    pub injected: Option<String>,
}

/// A record's rare part with nothing in it: what [`Record::rare`] reads
/// when the record has none.
static NO_RARE: Rare = Rare {
    endpoint: String::new(),
    url: String::new(),
    region: None,
    request_id: None,
    host_id: None,
    error_body: None,
    request_body: None,
    request_body_truncated: false,
    transport_error: None,
    job: None,
    injected: None,
};

impl Rare {
    pub fn is_empty(&self) -> bool {
        *self == NO_RARE
    }
}

/// A record's rare part as a field: `rare: Rare { … }.into()`.
impl From<Rare> for Option<Box<Rare>> {
    fn from(r: Rare) -> Self {
        (!r.is_empty()).then(|| Box::new(r))
    }
}

/// A record as it is written: one flat object, its fields in this order.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Written<'a> {
    id: u64,
    time: &'a DateTime<Utc>,
    endpoint: &'a str,
    kind: Name,
    method: Name,
    url: &'a str,
    bucket: &'a Option<Text>,
    key: &'a Option<Text>,
    query: &'a [(Text, Text)],
    status: Option<u16>,
    latency_ms: f64,
    retries: u16,
    request_id: &'a Option<String>,
    host_id: &'a Option<String>,
    request_headers: &'a [Header],
    response_headers: &'a [Header],
    request_bytes: Size,
    response_bytes: Size,
    error_body: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_body: &'a Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    request_body_truncated: bool,
    transport_error: &'a Option<String>,
    region: &'a Option<String>,
    job: &'a Option<String>,
    #[serde(skip_serializing_if = "is_none")]
    first_byte_ms: Millis,
    #[serde(skip_serializing_if = "no_wait")]
    sending_ms: f64,
    #[serde(skip_serializing_if = "no_wait")]
    taking_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    requester: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    injected: &'a Option<String>,
}

/// A record as it is read: its text borrowed from the line where it can be,
/// so that what a lean reading lets go is never made.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Read<'a> {
    id: u64,
    time: DateTime<Utc>,
    #[serde(default, borrow)]
    endpoint: Cow<'a, str>,
    kind: Name,
    method: Name,
    #[serde(default, borrow)]
    url: Cow<'a, str>,
    bucket: Option<Text>,
    key: Option<Text>,
    #[serde(default)]
    query: Vec<(Text, Text)>,
    status: Option<u16>,
    latency_ms: f64,
    #[serde(default)]
    retries: u16,
    #[serde(borrow)]
    request_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    host_id: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    request_headers: Vec<ReadHeader<'a>>,
    #[serde(default, borrow)]
    response_headers: Vec<ReadHeader<'a>>,
    #[serde(default)]
    request_bytes: Size,
    #[serde(default)]
    response_bytes: Size,
    error_body: Option<String>,
    request_body: Option<String>,
    #[serde(default)]
    request_body_truncated: bool,
    transport_error: Option<String>,
    #[serde(borrow)]
    region: Option<Cow<'a, str>>,
    job: Option<String>,
    #[serde(default)]
    first_byte_ms: Millis,
    #[serde(default)]
    sending_ms: f64,
    #[serde(default)]
    taking_ms: f64,
    requester: Option<Text>,
    injected: Option<String>,
}

fn hundredth(ms: f32) -> f64 {
    (ms as f64 * 100.0).round() / 100.0
}

/// A wait under a hundredth of a millisecond is none, and not written.
fn no_wait(ms: &f64) -> bool {
    !ms.is_finite() || *ms < 0.01
}

fn is_none(ms: &Millis) -> bool {
    ms.get().is_none()
}

#[derive(Deserialize)]
struct ReadHeader<'a> {
    #[serde(borrow)]
    name: Cow<'a, str>,
    #[serde(borrow)]
    value: Cow<'a, str>,
}

/// The longest a field read from a file is kept (a URL, a header's name or
/// value, a key, a transport error): far past any sonde writes.
pub const MAX_FIELD: usize = 8 * 1024;
/// The longest a listing's names are kept ([`crate::LISTED_HEADER`], one a
/// record): a page's 1,000 keys of 1,024 bytes, each with its time and size.
pub const MAX_LISTED: usize = 1100 * 1024;
/// The most entries a record's query, or one of its header lists, keeps
/// when read from a file.
const MAX_LIST_ITEMS: usize = 256;
/// The most bytes of a bucket's name a record read keeps.
const MAX_BUCKET: usize = 255;
/// The most bytes of names and values one of those lists keeps.
const MAX_LIST_BYTES: usize = 64 * 1024;

/// `s` cut to [`MAX_FIELD`] bytes (at a character's edge).
fn cut(s: &str) -> &str {
    &s[..s.floor_char_boundary(MAX_FIELD)]
}

/// A listing's names cut to [`MAX_LISTED`] bytes, at a line's end.
fn cut_listed(s: &str) -> &str {
    if s.len() <= MAX_LISTED {
        return s;
    }
    let s = &s[..s.floor_char_boundary(MAX_LISTED)];
    &s[..s.rfind('\n').map_or(0, |i| i + 1)]
}

fn cut_text(t: &mut Text) {
    if t.len() > MAX_FIELD {
        *t = Text::new(cut(t));
    }
}

fn cut_string(s: &mut String, max: usize) {
    if s.len() > max {
        s.truncate(s.floor_char_boundary(max));
        s.shrink_to_fit();
    }
}

impl Read<'_> {
    /// The record; with `keep`, as [`Record::lean`] leaves it.
    fn record(self, keep: Option<&dyn Fn(&str) -> bool>) -> Record {
        self.record_seen(keep, &mut |_, _| {})
    }

    /// [`Read::record`], each header `keep` lets go shown to
    /// `dropped` (its name and value) as it goes, never made.
    fn record_seen(
        mut self,
        keep: Option<&dyn Fn(&str) -> bool>,
        dropped: &mut dyn FnMut(&str, &str),
    ) -> Record {
        if let Some(keep) = keep {
            let all = self.request_headers.iter().chain(&self.response_headers);
            for h in all.filter(|h| !keep(&h.name)) {
                dropped(&h.name, &h.value);
            }
        }
        // what the file says is kept no larger than sonde writes it: a few
        // bytes of gzip can say a field is gigabytes (D-1, 41.0)
        let headers = |hs: Vec<ReadHeader>| -> Vec<Header> {
            let mut room = MAX_LIST_BYTES;
            // (the first of them alone: a record has one)
            let names = (hs.iter())
                .find(|h| h.name == crate::LISTED_HEADER)
                .map(|h| cut_listed(&h.value))
                .filter(|_| keep.is_none_or(|keep| keep(crate::LISTED_HEADER)))
                .map(|v| Header::new(crate::LISTED_HEADER, v));
            let mut kept: Vec<Header> = (hs.into_iter())
                .filter(|h| h.name != crate::LISTED_HEADER)
                .filter(|h| keep.is_none_or(|keep| keep(&h.name)))
                .take(MAX_LIST_ITEMS)
                .take_while(|h| {
                    let size = cut(&h.name).len() + cut(&h.value).len();
                    room = room.saturating_sub(size);
                    room > 0
                })
                .map(|h| Header::new(cut(&h.name), cut(&h.value)))
                .collect();
            // (put after: a chain would make every record's list anew, four
            // headers of room at the least)
            kept.extend(names);
            kept
        };
        let request_headers = std::mem::take(&mut self.request_headers);
        let owned = |t: Option<Cow<str>>| t.filter(|_| keep.is_none()).map(|t| cut(&t).to_owned());
        let mut room = MAX_LIST_BYTES;
        self.query.truncate(MAX_LIST_ITEMS);
        for (k, v) in &mut self.query {
            cut_text(k);
            cut_text(v);
        }
        let fits = self
            .query
            .iter()
            .take_while(|(k, v)| {
                room = room.saturating_sub(k.len() + v.len());
                room > 0
            })
            .count();
        self.query.truncate(fits);
        if let Some(k) = &mut self.key {
            cut_text(k);
        }
        // a bucket's name is at most 63 bytes; a file's longer one is cut
        // where a name was (41 review)
        if let Some(b) = &mut self.bucket
            && b.len() > MAX_BUCKET
        {
            *b = Text::new(&b[..b.floor_char_boundary(MAX_BUCKET)]);
        }
        if let Some(r) = &mut self.requester {
            cut_text(r);
        }
        for t in [&mut self.transport_error, &mut self.job, &mut self.injected]
            .into_iter()
            .flatten()
        {
            cut_string(t, MAX_FIELD);
        }
        if let Some(body) = &mut self.error_body
            && body.len() > MAX_ERROR_BODY + TRUNCATED.len()
        {
            cut_string(body, MAX_ERROR_BODY);
            body.push_str(TRUNCATED);
        }
        if let Some(body) = &mut self.request_body
            && body.len() > MAX_REQUEST_BODY
        {
            cut_string(body, MAX_REQUEST_BODY);
            self.request_body_truncated = true;
        }
        let mut r = Record {
            id: self.id,
            time: self.time,
            status: self.status,
            kind: self.kind,
            method: self.method,
            bucket: self.bucket,
            retries: self.retries,
            latency_ms: self.latency_ms,
            first_byte_ms: self.first_byte_ms,
            waited: Waited {
                sending: self.sending_ms as f32,
                taking: self.taking_ms as f32,
            },
            request_bytes: self.request_bytes,
            response_bytes: self.response_bytes,
            key: self.key,
            lists: Lists {
                query: self.query,
                request_headers: headers(request_headers),
                response_headers: headers(self.response_headers),
                requester: self.requester,
            }
            .into(),
            rare: Rare {
                endpoint: owned(Some(self.endpoint)).unwrap_or_default(),
                url: owned(Some(self.url)).unwrap_or_default(),
                region: owned(self.region),
                request_id: owned(self.request_id),
                host_id: owned(self.host_id),
                error_body: self.error_body,
                request_body: self.request_body,
                request_body_truncated: self.request_body_truncated,
                transport_error: self.transport_error,
                job: self.job,
                injected: self.injected,
            }
            .into(),
        };
        if let Some(keep) = keep {
            r.lean(keep);
        }
        r
    }
}

impl Serialize for Record {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let x = self.rare();
        Written {
            id: self.id,
            time: &self.time,
            endpoint: &x.endpoint,
            kind: self.kind,
            method: self.method,
            url: &x.url,
            bucket: &self.bucket,
            key: &self.key,
            query: self.query(),
            status: self.status,
            latency_ms: self.latency_ms,
            retries: self.retries,
            request_id: &x.request_id,
            host_id: &x.host_id,
            request_headers: self.request_headers(),
            response_headers: self.response_headers(),
            request_bytes: self.request_bytes,
            response_bytes: self.response_bytes,
            error_body: &x.error_body,
            request_body: &x.request_body,
            request_body_truncated: x.request_body_truncated,
            transport_error: &x.transport_error,
            region: &x.region,
            job: &x.job,
            first_byte_ms: self.first_byte_ms,
            sending_ms: hundredth(self.waited.sending),
            taking_ms: hundredth(self.waited.taking),
            requester: self.requester(),
            injected: &x.injected,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Read::deserialize(d)?.record(None))
    }
}

impl Record {
    /// A record from its line in a run's file; with `keep`, as an analysis
    /// reads it ([`Record::lean`]), what that lets go never made.
    pub fn from_line(
        line: &str,
        keep: Option<&dyn Fn(&str) -> bool>,
    ) -> serde_json::Result<Record> {
        Ok(serde_json::from_str::<Read>(line)?.record(keep))
    }

    /// [`Record::from_line`] with `keep`, each header it lets go shown to
    /// `dropped` (its name and value) as it goes, the request's first: what
    /// an analysis needs of one header no record holds (a call's id, an
    /// ETag, hashed).
    pub fn from_line_seen(
        line: &str,
        keep: &dyn Fn(&str) -> bool,
        dropped: &mut dyn FnMut(&str, &str),
    ) -> serde_json::Result<Record> {
        Ok(serde_json::from_str::<Read>(line)?.record_seen(Some(keep), dropped))
    }

    /// What an analysis reads of it: of its headers those `keep` names, its
    /// lists held as recent records holding the same hold them
    /// ([`Lists::shared`]), and none of its URL, endpoint, region and the
    /// store's ids. Most of a record's size, most of the time.
    pub fn lean(&mut self, keep: &dyn Fn(&str) -> bool) {
        if let Some(l) = &mut self.lists
            && (l.request_headers.iter())
                .chain(&l.response_headers)
                .any(|h| !keep(&h.name))
        {
            let l = std::sync::Arc::make_mut(l);
            l.request_headers.retain(|h| keep(&h.name));
            l.response_headers.retain(|h| keep(&h.name));
        }
        self.lists = Lists::shared(self.lists.take());
        if let Some(x) = self.rare.as_deref_mut() {
            x.endpoint = String::new();
            x.url = String::new();
            x.region = None;
            x.host_id = None;
            x.request_id = None;
            if x.is_empty() {
                self.rare = None;
            }
        }
    }
}

/// A compact view for list rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordSummary {
    pub id: u64,
    pub time: DateTime<Utc>,
    pub endpoint: String,
    pub kind: String,
    pub method: String,
    pub target: String,
    pub status: Option<u16>,
    pub latency_ms: f64,
    pub retries: u16,
    pub request_id: Option<String>,
    /// Time to the response's first byte, when measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_byte_ms: Option<f64>,
    /// The fault scenario sonde answered this request under (a trial's
    /// injected failure or delay): the row is marked, not the store blamed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub injected: Option<String>,
    /// A 2xx whose body said it failed ([`Record::is_error_in_2xx`]): its
    /// mark takes a failure's tone, not a success's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub error_in_2xx: bool,
    /// An UploadPart's `partNumber`: its retries told from its siblings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    /// A listing's `prefix`: where in the bucket it looked (its target is
    /// the bucket alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// How long it waited for its body to come from the program, in ms
    /// ([`Waited::sending`]).
    #[serde(default, skip_serializing_if = "no_wait")]
    pub sending_ms: f64,
}

/// Operations whose body is a small control document (XML or JSON) rather
/// than object data: their bodies are kept on records, for replay.
pub fn is_control_operation(op: &str) -> bool {
    matches!(
        op,
        "DeleteObjects"
            | "CompleteMultipartUpload"
            | "CreateBucket"
            | "PutObjectTagging"
            | "PutObjectAcl"
            | "PutObjectRetention"
            | "PutObjectLegalHold"
            | "RestoreObject"
    ) || (op.starts_with("PutBucket")
        || op.starts_with("PutObjectLock")
        || op == "PutPublicAccessBlock")
}

/// The header a listing's record says how many keys it listed in: the
/// body is not kept, and a replay compares listings by it.
pub const KEYS_HEADER: &str = "x-sonde-keys";

/// The response header of a listing the store cut short (`IsTruncated`): its
/// next page is there for the asking.
pub const MORE_HEADER: &str = "x-sonde-more";

/// The request header of an `aws-chunked` upload: the payload each of its
/// chunks held, in bytes (its first; the last may be shorter), or 0 for one
/// chunk of all of it (a value for all such: records share their headers).
pub const CHUNK_HEADER: &str = "x-sonde-chunk";

/// The request header of an upload the store was sent framed otherwise than
/// the program framed it: how (`UNSIGNED-PAYLOAD`, `SHA256`, or a
/// `STREAMING-…` word). Chunks signed by the program cannot be signed again.
pub const SENT_HEADER: &str = "x-sonde-sent";

/// The header a read's record names the read whose object named its key
/// in: that record's id. Its key was not known before that answer.
pub const NAMED_HEADER: &str = "x-sonde-named-by";

/// Whether `op` lists keys (its record gets [`KEYS_HEADER`]).
pub fn is_listing(op: &str) -> bool {
    matches!(op, "ListObjects" | "ListObjectsV2" | "ListObjectVersions")
}

/// `<Key>`s in a listing's body, read a piece at a time: a tag across two
/// pieces is counted once.
#[derive(Debug, Default, Clone)]
pub struct KeyCounter {
    pub keys: usize,
    /// The store said it has more (`<IsTruncated>true`).
    pub more: bool,
    tail: Vec<u8>,
}

impl KeyCounter {
    pub fn feed(&mut self, piece: &[u8]) {
        const TAG: &[u8] = b"<Key>";
        const MORE: &[u8] = b"<IsTruncated>true<";
        let before = self.tail.len();
        let mut seen = std::mem::take(&mut self.tail);
        seen.extend_from_slice(piece);
        // (a tag that ended in the piece before was counted there)
        self.keys += (seen.windows(TAG.len()).enumerate())
            .filter(|(at, w)| *w == TAG && at + TAG.len() > before)
            .count();
        self.more = self.more || seen.windows(MORE.len()).any(|w| w == MORE);
        self.tail = seen[seen.len().saturating_sub(MORE.len() - 1)..].to_vec();
    }

    /// What a listing's record says of its answer: [`KEYS_HEADER`], and
    /// [`MORE_HEADER`] when it was cut.
    pub fn headers(&self) -> impl Iterator<Item = Header> {
        std::iter::once(Header::new(KEYS_HEADER, self.keys.to_string()))
            .chain(self.more.then(|| Header::new(MORE_HEADER, "true")))
    }
}

/// Largest error body kept on a record.
pub const MAX_ERROR_BODY: usize = 64 * 1024;
/// What ends an error body cut at [`MAX_ERROR_BODY`].
pub const TRUNCATED: &str = "\n… (truncated)";
/// Largest control body kept on a record.
pub const MAX_REQUEST_BODY: usize = 256 * 1024;

/// The longest a request is taken to have lasted (a day): a latency past it is
/// a bad record, and kept from overflowing the times built from it.
pub const MAX_LATENCY_MS: f64 = 86_400_000.0;

impl Record {
    /// The request's latency in microseconds, never negative and never past a day.
    pub fn latency_us(&self) -> i64 {
        (self.latency_ms.clamp(0.0, MAX_LATENCY_MS) * 1000.0) as i64
    }
}

impl Record {
    /// Its rare part ([`Rare`]): an empty one when it has none.
    pub fn rare(&self) -> &Rare {
        self.rare.as_deref().unwrap_or(&NO_RARE)
    }

    /// Its rare part, to change: made when it has none.
    pub fn rare_mut(&mut self) -> &mut Rare {
        self.rare.get_or_insert_with(Box::default)
    }

    /// Query parameters, masked like the URL.
    pub fn query(&self) -> &[(Text, Text)] {
        self.lists.as_deref().map_or(&[], |l| &l.query)
    }

    pub fn request_headers(&self) -> &[Header] {
        self.lists.as_deref().map_or(&[], |l| &l.request_headers)
    }

    pub fn response_headers(&self) -> &[Header] {
        self.lists.as_deref().map_or(&[], |l| &l.response_headers)
    }

    /// Who sent it, as an imported log names them ([`Lists::requester`]).
    pub fn requester(&self) -> Option<&str> {
        self.lists.as_deref().and_then(|l| l.requester.as_deref())
    }

    /// Its lists held as recent records holding the same hold them
    /// ([`Lists::shared`]): after a change that made them alike again.
    pub fn share_lists(&mut self) {
        self.lists = Lists::shared(self.lists.take());
    }

    /// Its query and headers, to change: its own (copied when shared),
    /// made when it has none.
    pub fn lists_mut(&mut self) -> &mut Lists {
        std::sync::Arc::make_mut(self.lists.get_or_insert_with(Default::default))
    }

    /// Redacts every field that can carry a secret. Idempotent.
    pub fn redacted(mut self) -> Self {
        if self.lists.is_some() {
            let l = self.lists_mut();
            for (k, v) in &mut l.query {
                *v = crate::redact::redact_query_value(k, v).into();
            }
            for h in l.request_headers.iter_mut().chain(&mut l.response_headers) {
                h.value = crate::redact::redact_header(&h.name, &h.value).into();
            }
        }
        let Some(x) = self.rare.as_deref_mut() else {
            return self;
        };
        x.url = crate::redact::redact_url(&x.url);
        if let Some(body) = &mut x.error_body {
            // cut, then redacted (an element cut open is masked to the
            // end), then marked: the mark is not part of what is redacted,
            // and a body already cut keeps its redacted length on a second pass
            let had_mark = body.ends_with(TRUNCATED);
            let core = body.strip_suffix(TRUNCATED).unwrap_or(body.as_str());
            let cut = had_mark || core.len() > MAX_ERROR_BODY;
            let slice = if !had_mark && core.len() > MAX_ERROR_BODY {
                &core[..core.floor_char_boundary(MAX_ERROR_BODY)]
            } else {
                core
            };
            let mut out = crate::redact::redact_text(slice);
            if cut {
                out.push_str(TRUNCATED);
            }
            *body = out;
        }
        if let Some(e) = &mut x.transport_error {
            // it can name the URL it failed on
            *e = crate::redact::redact_text(e);
        }
        if let Some(body) = &mut x.request_body {
            if !x.request_body_truncated && body.len() > MAX_REQUEST_BODY {
                body.truncate(body.floor_char_boundary(MAX_REQUEST_BODY));
                x.request_body_truncated = true;
            }
            *body = crate::redact::redact_text(body);
        }
        self
    }

    /// Whether [`Record::redacted`] would change nothing. Asked of every
    /// record on its way to a file ([`crate::Sink`]), so a header or a
    /// query value that holds no secret costs a comparison of names; only
    /// a record with a body or an error to read is redacted to find out.
    pub fn is_redacted(&self) -> bool {
        use crate::redact::{header_is_redacted, query_value_is_redacted, redact_url};
        if !self
            .query()
            .iter()
            .all(|(k, v)| query_value_is_redacted(k, v))
            || !self
                .request_headers()
                .iter()
                .chain(self.response_headers())
                .all(|h| header_is_redacted(&h.name, &h.value))
        {
            return false;
        }
        match self.rare.as_deref() {
            None => true,
            Some(x)
                if x.error_body.is_some()
                    || x.transport_error.is_some()
                    || x.request_body.is_some() =>
            {
                self.clone().redacted() == *self
            }
            Some(x) => {
                (!x.url.contains('?') && !x.url.contains('@')) || redact_url(&x.url) == x.url
            }
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.response_headers()
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }

    pub fn is_error(&self) -> bool {
        // an answer that began and was cut is an error too: it has a status
        // and a transport error
        // and a 2xx whose body said it failed ([`Record::is_error_in_2xx`])
        self.status.is_none_or(|s| s >= 400)
            || self.rare().transport_error.is_some()
            || self.is_error_in_2xx()
    }

    pub fn summary(&self) -> RecordSummary {
        let target = match (&self.bucket, &self.key) {
            (Some(b), Some(k)) => format!("{b}/{k}"),
            (Some(b), None) => b.to_string(),
            _ => String::from("/"),
        };
        let x = self.rare();
        let query = |name: &str| {
            self.query()
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        RecordSummary {
            id: self.id,
            time: self.time,
            endpoint: x.endpoint.clone(),
            kind: self.kind.to_string(),
            method: self.method.to_string(),
            target,
            status: self.status,
            latency_ms: self.latency_ms,
            retries: self.retries,
            request_id: x.request_id.clone(),
            first_byte_ms: self.first_byte_ms.get(),
            injected: x.injected.clone(),
            error_in_2xx: self.is_error_in_2xx(),
            sending_ms: hundredth(self.waited.sending),
            part: query("partNumber").and_then(|v| v.parse().ok()),
            prefix: self
                .kind
                .starts_with("List")
                .then(|| query("prefix"))
                .flatten()
                .map(str::to_string),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requests_time_is_split_by_who_it_waited_for() {
        let mut r = Record {
            latency_ms: 100.0,
            first_byte_ms: Some(60.0).into(),
            waited: Waited {
                sending: 45.0,
                taking: 10.0,
            },
            ..Default::default()
        };
        let of = |r: &Record| {
            let s = r.split();
            (s.program, s.store, s.transfer)
        };
        assert_eq!(of(&r), (55.0, 15.0, 30.0));
        // written, and read as it was; none is not written
        let line = serde_json::to_string(&r).unwrap();
        assert!(
            line.contains(r#""sendingMs":45.0,"takingMs":10.0"#),
            "{line}"
        );
        assert_eq!(serde_json::from_str::<Record>(&line).unwrap(), r);
        // never more than the time there was, nor less than none
        r.waited = Waited {
            sending: 900.0,
            taking: f32::NAN,
        };
        assert_eq!(of(&r), (60.0, 0.0, 40.0));
        r.waited = Waited::default();
        assert_eq!(of(&r), (0.0, 60.0, 40.0));
        assert!(!serde_json::to_string(&r).unwrap().contains("sendingMs"));
        // (a first byte not recorded: all of it the store's)
        r.first_byte_ms = None.into();
        assert_eq!(of(&r), (0.0, 100.0, 0.0));
    }

    #[test]
    fn a_listing_cut_short_says_so_wherever_its_pieces_break() {
        let body = b"<R><IsTruncated>true</IsTruncated><Key>a</Key><Key>b</Key></R>";
        for at in 0..body.len() {
            let mut k = KeyCounter::default();
            k.feed(&body[..at]);
            k.feed(&body[at..]);
            assert_eq!((k.keys, k.more), (2, true), "{at}");
            assert_eq!(k.headers().count(), 2);
        }
        let mut whole = KeyCounter::default();
        whole.feed(b"<R><IsTruncated>false</IsTruncated></R>");
        assert!(!whole.more);
    }

    #[test]
    fn keys_are_counted_across_pieces_once() {
        let body = b"<R><Contents><Key>a</Key></Contents><Contents><Key>b</Key></Contents></R>";
        for cut in 0..body.len() {
            let mut k = KeyCounter::default();
            k.feed(&body[..cut]);
            k.feed(&body[cut..]);
            assert_eq!(k.keys, 2, "cut at {cut}");
        }
    }

    /// 39.0's scale review: an imported access log's requests each had a
    /// rare part for their requester alone, half their memory. The
    /// requester is with the lists now, held once by the records that
    /// share it, and written where it was.
    #[test]
    fn a_requester_is_held_once_by_the_records_that_share_it() {
        let line = |id: u64| {
            format!(
                r#"{{"id":{id},"time":"2026-12-01T00:00:00Z","kind":"GetObject","method":"GET","status":200,"latencyMs":5.0,"requestHeaders":[{{"name":"user-agent","value":"aws-cli/2.17"}}],"requester":"arn:aws:iam::1:user/etl"}}"#
            )
        };
        let keep = |_: &str| true;
        let a = Record::from_line(&line(1), Some(&keep)).unwrap();
        let b = Record::from_line(&line(2), Some(&keep)).unwrap();
        assert_eq!(a.requester(), Some("arn:aws:iam::1:user/etl"));
        assert!(a.rare.is_none(), "no rare part for a requester");
        assert!(std::sync::Arc::ptr_eq(
            a.lists.as_ref().unwrap(),
            b.lists.as_ref().unwrap()
        ));
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["requester"], "arn:aws:iam::1:user/etl");
    }

    /// D-1 (41.0): a few bytes of gzip can say a field is gigabytes; what
    /// a reading keeps of each is no more than sonde writes, lean or not.
    #[test]
    fn a_record_read_keeps_its_fields_to_what_sonde_writes() {
        let big = "x".repeat(1 << 19);
        let headers: Vec<String> = (0..2_000)
            .map(|i| format!(r#"{{"name":"x-h{i}","value":"{}"}}"#, "v".repeat(64)))
            .collect();
        let query: Vec<String> = (0..4).map(|i| format!(r#"["q{i}","{big}"]"#)).collect();
        let line = format!(
            r#"{{"id":1,"time":"2026-12-01T00:00:00Z","kind":"GetObject","method":"GET","bucket":"{big}","key":"{big}","url":"{big}","status":500,"latencyMs":5.0,"requestHeaders":[{h},{{"name":"user-agent","value":"{big}"}}],"responseHeaders":[{h}],"query":[{q}],"errorBody":"<Error>{big}","requestBody":"{big}","transportError":"{big}","job":"{big}","injected":"{big}","requester":"{big}","endpoint":"{big}","requestId":"{big}"}}"#,
            h = headers.join(","),
            q = query.join(","),
        );
        let all = |_: &str| true;
        for keep in [None, Some(&all as &dyn Fn(&str) -> bool)] {
            let r = Record::from_line(&line, keep).unwrap();
            let x = r.rare();
            let body = x.error_body.as_deref().unwrap();
            assert!(body.starts_with("<Error>xx") && body.ends_with(TRUNCATED));
            assert_eq!(body.len(), MAX_ERROR_BODY + TRUNCATED.len());
            assert_eq!(x.request_body.as_deref().unwrap().len(), MAX_REQUEST_BODY);
            assert!(x.request_body_truncated);
            for f in [&x.transport_error, &x.job, &x.injected] {
                assert_eq!(f.as_deref().unwrap().len(), MAX_FIELD);
            }
            assert!(x.url.len() <= MAX_FIELD && x.endpoint.len() <= MAX_FIELD);
            assert!(x.request_id.as_deref().is_none_or(|i| i.len() <= MAX_FIELD));
            assert_eq!(r.key.as_deref().unwrap().len(), MAX_FIELD);
            assert_eq!(r.bucket.as_deref().unwrap().len(), MAX_BUCKET);
            assert_eq!(r.requester().unwrap().len(), MAX_FIELD);
            for list in [r.request_headers(), r.response_headers()] {
                assert!(list.len() <= MAX_LIST_ITEMS);
                let bytes: usize = list.iter().map(|h| h.name.len() + h.value.len()).sum();
                assert!(bytes <= MAX_LIST_BYTES, "{bytes}");
            }
            let bytes: usize = r.query().iter().map(|(k, v)| k.len() + v.len()).sum();
            assert!(bytes <= MAX_LIST_BYTES, "{bytes}");
            assert!(!r.query().is_empty());
        }
        // a listing's names, longer than any other field: a page of the
        // longest keys whole, and no more than that, cut at a line's end
        let of = |n: usize| -> String {
            (0..n)
                .map(|i| format!("1700000000 5000000000 {i:01024}\n"))
                .collect()
        };
        for (n, kept) in [(1000, 1000), (1200, 1075)] {
            let mut r = Record {
                id: 3,
                kind: "ListObjectsV2".into(),
                ..Default::default()
            };
            let more = [
                Header::new("x-sonde-keys", "1000"),
                Header::new(crate::LISTED_HEADER, of(n)),
            ];
            r.lists_mut().response_headers.extend(more);
            let line = serde_json::to_string(&r).unwrap();
            let back = Record::from_line(&line, Some(&all)).unwrap();
            let said = back.header(crate::LISTED_HEADER).unwrap();
            assert!(said.len() <= MAX_LISTED && said.ends_with('\n'));
            assert_eq!(crate::named(said).count(), kept);
            assert_eq!(back.header("x-sonde-keys"), Some("1000"));
        }
        // what sonde writes reads back the same
        let mut r = Record {
            id: 2,
            kind: "GetObject".into(),
            status: Some(500),
            ..Default::default()
        };
        r.rare_mut().error_body = Some("y".repeat(MAX_ERROR_BODY + 10));
        let r = r.redacted();
        let back: Record = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }

    /// D-3 (41.0): a run of more buckets than a process has names keeps
    /// each one's name (before: past 65,533, every new one read `…`, in
    /// that run and in every run the app read after it).
    #[test]
    fn every_bucket_keeps_its_name_however_many_there_are() {
        let line = |b: &str| {
            format!(
                r#"{{"id":1,"time":"2026-12-01T00:00:00Z","kind":"GetObject","method":"GET","bucket":"{b}","status":200,"latencyMs":5.0}}"#
            )
        };
        let all = |_: &str| true;
        let records: Vec<Record> = (0..70_000)
            .map(|i| Record::from_line(&line(&format!("b{i}")), Some(&all)).unwrap())
            .collect();
        assert!(
            records
                .iter()
                .enumerate()
                .all(|(i, r)| r.bucket.as_deref() == Some(&*format!("b{i}")))
        );
        let after = Record::from_line(&line("zz-real-bucket"), None).unwrap();
        assert_eq!(after.bucket.as_deref(), Some("zz-real-bucket"));
        // a run's records in one bucket hold its name once
        let (a, b) = (
            Record::from_line(&line("lake"), None).unwrap(),
            Record::from_line(&line("lake"), None).unwrap(),
        );
        assert!(std::ptr::eq(
            a.bucket.as_deref().unwrap(),
            b.bucket.as_deref().unwrap()
        ));
    }

    #[test]
    fn a_record_is_small_and_written_flat() {
        assert_eq!(std::mem::size_of::<Record>(), 104);
        let r = Record {
            id: 3,
            kind: "GetObject".into(),
            method: "GET".into(),
            bucket: Some("b".into()),
            key: Some("k".into()),
            status: Some(404),
            lists: Lists {
                request_headers: vec![Header::new("user-agent", "x")],
                ..Default::default()
            }
            .into(),
            rare: Rare {
                endpoint: "prod".into(),
                url: "https://s3/b/k".into(),
                error_body: Some("<Error/>".into()),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let text = serde_json::to_string(&r).unwrap();
        assert!(text.starts_with(r#"{"id":3,"time":"#), "{text}");
        assert!(text.contains(r#""endpoint":"prod","kind":"GetObject","method":"GET","url":"https://s3/b/k","bucket":"b""#), "{text}");
        assert_eq!(serde_json::from_str::<Record>(&text).unwrap(), r);
        // nothing rare: nothing behind the pointer
        let plain = Record {
            rare: Rare::default().into(),
            ..r.clone()
        };
        assert!(plain.rare.is_none() && plain.rare().error_body.is_none());
        let back: Record = serde_json::from_str(&serde_json::to_string(&plain).unwrap()).unwrap();
        assert!(back.rare.is_none());
    }

    #[test]
    fn a_summary_says_which_scenario_answered_in_the_stores_place() {
        let mut r = Record {
            id: 7,
            kind: "PutObject".into(),
            ..Default::default()
        };
        let plain = serde_json::to_value(r.summary()).unwrap();
        assert!(plain.get("injected").is_none(), "{plain}");
        r.rare_mut().injected = Some("slowdown".into());
        let marked = serde_json::to_value(r.summary()).unwrap();
        assert_eq!(marked["injected"], "slowdown");
        // a row without the mark reads as the store's own answer
        let old: RecordSummary = serde_json::from_value(plain).unwrap();
        assert_eq!(old.injected, None);
    }

    #[test]
    fn redacted_is_idempotent_on_truncated_error_body_and_masks_transport_error_urls() {
        let mut r = Record {
            id: 9,
            kind: "GetObject".into(),
            ..Default::default()
        };
        // Long error body with a short token that expands when redacted
        let mut body = "x".repeat(MAX_ERROR_BODY - 4);
        body.push_str("Authorization: a");
        r.rare_mut().error_body = Some(body);
        r.rare_mut().transport_error =
            Some("error sending request for url (https://alice:hunter2@s3.internal/b/k)".into());
        let once = r.redacted();
        let twice = once.clone().redacted();
        assert_eq!(once, twice, "redacted() must be strictly idempotent");
        let te = once.rare().transport_error.as_deref().unwrap();
        assert!(!te.contains("hunter2"), "password leaked in {te}");
        assert!(
            te.contains(&format!("alice:{}", crate::redact::MASK)),
            "expected masked password in {te}"
        );
    }
}
