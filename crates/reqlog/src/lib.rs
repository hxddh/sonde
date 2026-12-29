//! Request records shared by every sonde module.
//!
//! Every HTTP exchange `s3raw` performs becomes a [`Record`]: already
//! redacted ([`redact`]) before it is stored, so no secret ever reaches the
//! buffer, an export or the UI. The [`RequestLog`] is a bounded ring buffer
//! (5000 records) with a sink (a run file), filters ([`Filter`]),
//! exports ([`export`]) and "copy as" renderings ([`copy`]).

mod answer;
pub mod copy;
mod delete;
pub mod export;
mod list;
mod listed;
mod name;
pub mod private;
mod record;
pub mod redact;
mod ring;
pub mod secrets;
mod size;

pub use answer::{
    AnswerScan, Answered, CONN_HEADER, CONN_NEW, DELETE_ERRORS_HEADER, ERROR_HEADER,
    NOT_DELETED_HEADER, NOT_DELETED_KEPT, NotDeleted, may_answer_error,
};
pub use delete::{Deleted, deleted_objects, deleted_objects_strict};
pub use list::Lists;
pub use listed::{LISTED_HEADER, NameScan, Named, Told, UNLISTED_HEADER, named, renamed};
pub use name::Name;
pub use record::{
    CHUNK_HEADER, Header, KEYS_HEADER, KeyCounter, MAX_ERROR_BODY, MAX_LATENCY_MS,
    MAX_REQUEST_BODY, MORE_HEADER, NAMED_HEADER, Rare, Record, RecordSummary, SENT_HEADER, Split,
    Text, Waited, is_control_operation, is_listing,
};
pub use ring::{DEFAULT_CAPACITY, Filter, RequestLog, Sink, StatusFilter, UNHEARD_HEADER, Unheard};
pub use size::{Millis, Size};
