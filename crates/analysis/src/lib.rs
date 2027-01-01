//! What a recorded run amounts to. A run's file ([`run`]) is read once, as a
//! stream, into operations ([`episode`]), findings and what fixing them
//! saves ([`fixes`], [`fixloop`]), signals ([`signals`]), its profile and
//! cost ([`profile`]) and the page the app shows of it ([`view`]); a program
//! is followed over its runs ([`program`]), tried under faults ([`trial`]),
//! replayed on other stores ([`replay`]) and shared ([`share`],
//! [`report`]). Traffic sonde did not record is read as a run ([`import`]).
//! What the runs folder keeps beside them is its [`index`] and [`summary`].
//!
//! The recording itself, the endpoint, its policy, faults and TLS, are
//! `sonde-proxy`'s.

pub mod aftermath;
mod at_once;
pub mod came;
pub mod code;
pub mod critical;
pub mod data;
pub mod data_trial;
pub mod depth;
mod detect;
pub mod engines;
pub mod episode;
pub mod evidence;
pub mod fixedit;
pub mod fixes;
pub mod fixloop;
pub mod history;
pub mod import;
pub mod index;
pub mod left;
pub mod lineage;
pub mod logs;
pub mod month;
pub mod moved;
pub mod order;
pub mod origins;
pub mod over;
pub mod phrase;
pub mod pointed;
pub mod pool;
pub mod premises;
pub mod profile;
pub mod program;
pub mod project;
pub mod publish;
pub mod replay;
pub mod report;
pub mod request;
pub mod retried;
pub mod review;
pub mod run;
pub mod senders;
pub mod share;
pub mod signals;
pub mod split;
pub mod stored;
mod stores;
pub mod summary;
pub mod tables;
pub mod taken;
pub mod tools;
pub mod trend;
pub mod trial;
pub mod trial_plan;
pub mod tried;
pub mod typed;
pub mod used;
pub mod view;
pub mod vitals;
pub mod whole;
pub mod why;
