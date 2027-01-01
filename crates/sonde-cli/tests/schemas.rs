//! Every `-f json` output is what its JSON Schema in docs/schemas says
//! (docs/contract.md): the real binary, the demo's run and a small S3 in
//! this process. A field a schema requires that goes, or changes its type,
//! fails here. The schemas leave objects open (a reader takes a field it does
//! not know); this test reads them strictly, both ways: a field an output
//! holds that its schema does not name fails, and so does a property a schema
//! names that no output here holds (or [`UNEXERCISED`] lists, with why). So a
//! field added is described in the same commit, and one described is real.
//!
//! The schemas keep to a part of JSON Schema 2020-12 that this file checks
//! itself: `type`, `properties`, `required`, `items`, `prefixItems`, `enum`,
//! `const`, `anyOf`, `$ref` into `$defs` (its own, or another schema's:
//! `show.schema.json#/$defs/since`), `additionalProperties` and the
//! annotations. A keyword outside it is an error, so no schema says more
//! than is checked.

#[path = "../../proxy/tests/common/mod.rs"]
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use common::MiniS3;
use s3raw::{Body, ClientConfig, Credentials, S3Client, S3Request, StaticProvider};
use serde_json::Value;

/// A sonde.toml whose `[check]` holds `lines`, for `--config` (36.0: the
/// budget is sonde.toml's alone, no flag).
fn budget(lines: &str) -> String {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("budgets-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = dir.join(format!("{n}.toml"));
    std::fs::write(&p, format!("[check]\n{lines}\n")).unwrap();
    p.to_string_lossy().into_owned()
}

fn schemas_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/schemas")
}

const ANNOTATIONS: &[&str] = &[
    "$schema",
    "$id",
    "$comment",
    "title",
    "description",
    "examples",
    "$defs",
];

/// What checking outputs against a schema found: where one is not what the
/// schema says, and, for the strict reading, what the outputs hold that the
/// schema does not name and which of the properties it names they held.
#[derive(Default, Clone)]
struct Seen {
    /// Where an output is not what its schema says, each with its place.
    errors: Vec<String>,
    /// A property no schema names: its place with array positions left out
    /// (`$.findings[].fix.patch`) → the first place and output it was seen in.
    undocumented: BTreeMap<String, String>,
    /// The schema's properties an output held, as JSON pointers into the
    /// schema (`/properties/since/properties/unsaved`).
    exercised: BTreeSet<String>,
}

impl Seen {
    fn merge(&mut self, other: Seen) {
        self.errors.extend(other.errors);
        for (k, v) in other.undocumented {
            self.undocumented.entry(k).or_insert(v);
        }
        self.exercised.extend(other.exercised);
    }
}

/// A place with its array positions left out: one line a property, however
/// many items hold it.
fn every(at: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in at.chars() {
        match c {
            '[' => {
                inside = true;
                out.push('[');
            }
            ']' => {
                inside = false;
                out.push(']');
            }
            _ if inside => {}
            c => out.push(c),
        }
    }
    out
}

/// Checks `v` (at `at`) against `schema` (at the JSON pointer `ptr` of
/// `root`), as the schema is written and as a strict reader would take it:
/// an object's property the schema does not name is noted unless the schema
/// says the object is a map (`additionalProperties`). The published schemas
/// stay open; the strict reading is this test's, so no output gains a field
/// without its schema saying so.
fn check(schema: &Value, root: &Value, v: &Value, at: &str, ptr: &str, out: &mut Seen) {
    let Some(s) = schema.as_object() else {
        if schema == &Value::Bool(false) {
            out.errors.push(format!("{at}: nothing is allowed here"));
        }
        return;
    };
    for k in s.keys() {
        let known = ANNOTATIONS.contains(&k.as_str())
            || [
                "type",
                "properties",
                "required",
                "items",
                "prefixItems",
                "enum",
                "const",
                "anyOf",
                "$ref",
                "additionalProperties",
            ]
            .contains(&k.as_str());
        if !known {
            out.errors
                .push(format!("{at}: keyword {k} is not one this test checks"));
        }
    }
    // (one way to say what an object holds a node: the strict reading asks
    // each node alone)
    let ways = ["$ref", "anyOf", "properties"]
        .iter()
        .filter(|k| s.contains_key(**k))
        .count();
    if ways > 1 {
        out.errors.push(format!(
            "{at}: schema {ptr} mixes $ref, anyOf and properties, which this test does not read"
        ));
    }
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        let (file, name) = r.split_once("#/$defs/").expect("a $ref into $defs");
        // another schema's definition (`show.schema.json#/$defs/since`): read
        // there, and what it names is exercised as that schema's
        let (root, base) = if file.is_empty() {
            (root, ptr.split_once('#').map_or("", |(f, _)| f).to_string())
        } else {
            (other_schema(file), file.to_string())
        };
        let base = if base.is_empty() {
            base
        } else {
            format!("{base}#")
        };
        match root["$defs"].get(name) {
            Some(d) => check(d, root, v, at, &format!("{base}/$defs/{name}"), out),
            None => out.errors.push(format!("{at}: no {r}")),
        }
    }
    if let Some(t) = s.get("type") {
        let types: Vec<&str> = match t {
            Value::String(t) => vec![t],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        let is = |t: &str| match t {
            "null" => v.is_null(),
            "boolean" => v.is_boolean(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            "string" => v.is_string(),
            "array" => v.is_array(),
            "object" => v.is_object(),
            _ => false,
        };
        if !types.iter().any(|t| is(t)) {
            let shown: String = v.to_string().chars().take(80).collect();
            out.errors.push(format!("{at}: {shown} is not {types:?}"));
            return;
        }
    }
    if let Some(e) = s.get("enum").and_then(Value::as_array)
        && !e.contains(v)
    {
        out.errors.push(format!("{at}: {v} is not one of {e:?}"));
    }
    if let Some(c) = s.get("const")
        && c != v
    {
        out.errors.push(format!("{at}: {v} is not {c}"));
    }
    if let Some(any) = s.get("anyOf").and_then(Value::as_array) {
        // the branches that fit; of those, the ones that name the most of
        // what is there say what was exercised and what no branch names
        let fits: Vec<Seen> = any
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                let mut e = Seen::default();
                check(a, root, v, at, &format!("{ptr}/anyOf/{i}"), &mut e);
                e.errors.is_empty().then_some(e)
            })
            .collect();
        match fits.iter().map(|f| f.undocumented.len()).min() {
            None => out.errors.push(format!("{at}: none of anyOf fits")),
            Some(least) => fits
                .into_iter()
                .filter(|f| f.undocumented.len() == least)
                .for_each(|f| out.merge(f)),
        }
    }
    if let Some(o) = v.as_object() {
        let props = s.get("properties").and_then(Value::as_object);
        for r in s
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let r = r.as_str().unwrap();
            if !o.contains_key(r) {
                out.errors.push(format!("{at}: no {r}"));
            }
        }
        // (a node that only points elsewhere leaves the naming to where it points)
        let elsewhere = s.contains_key("$ref") || s.contains_key("anyOf");
        for (k, x) in o {
            let place = format!("{at}.{k}");
            match props.and_then(|p| p.get(k)) {
                Some(p) => {
                    let named = format!("{ptr}/properties/{k}");
                    out.exercised.insert(named.clone());
                    check(p, root, x, &place, &named, out);
                }
                None => match s.get("additionalProperties") {
                    Some(extra) => check(
                        extra,
                        root,
                        x,
                        &place,
                        &format!("{ptr}/additionalProperties"),
                        out,
                    ),
                    None if elsewhere => {}
                    None => {
                        out.undocumented.entry(every(&place)).or_insert(place);
                    }
                },
            }
        }
    }
    if let Some(a) = v.as_array() {
        let first = s
            .get("prefixItems")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for (i, x) in a.iter().enumerate() {
            let place = format!("{at}[{i}]");
            match first.get(i) {
                Some(p) => check(p, root, x, &place, &format!("{ptr}/prefixItems/{i}"), out),
                None => {
                    if let Some(items) = s.get("items") {
                        check(items, root, x, &place, &format!("{ptr}/items"), out);
                    }
                }
            }
        }
    }
}

/// Every property a schema names, as JSON pointers into it.
fn named(schema: &Value, ptr: &str, out: &mut BTreeSet<String>) {
    match schema {
        Value::Object(o) => {
            for (k, v) in o {
                let at = format!("{ptr}/{k}");
                if k == "properties"
                    && let Some(props) = v.as_object()
                {
                    for (name, p) in props {
                        let at = format!("{at}/{name}");
                        out.insert(at.clone());
                        named(p, &at, out);
                    }
                } else if !ANNOTATIONS.contains(&k.as_str()) || k == "$defs" {
                    if k == "$defs" {
                        for (name, d) in v.as_object().into_iter().flatten() {
                            named(d, &format!("{at}/{name}"), out);
                        }
                    } else {
                        named(v, &at, out);
                    }
                }
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                named(v, &format!("{ptr}/{i}"), out);
            }
        }
        _ => {}
    }
}

/// A schema another names in a `$ref` (`show.schema.json`), read once.
fn other_schema(file: &str) -> &'static Value {
    static READ: parking_lot::Mutex<BTreeMap<String, &'static Value>> =
        parking_lot::Mutex::new(BTreeMap::new());
    let name = file
        .strip_suffix(".schema.json")
        .unwrap_or_else(|| panic!("a $ref to {file}: not a schema's file"));
    READ.lock()
        .entry(name.to_string())
        .or_insert_with(|| Box::leak(Box::new(schema(name))))
}

fn schema(name: &str) -> Value {
    let path = schemas_dir().join(format!("{name}.schema.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let s: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    assert_eq!(
        s["$schema"], "https://json-schema.org/draft/2020-12/schema",
        "{name}"
    );
    assert_eq!(
        s["$id"],
        format!(
            "https://raw.githubusercontent.com/hxddh/sonde/main/docs/schemas/{name}.schema.json"
        ),
        "{name}"
    );
    s
}

/// What the strict reading found in every output checked so far, a schema:
/// [`holds`] adds to it, [`strictly`] judges it once all are in.
static STRICT: parking_lot::Mutex<BTreeMap<String, Seen>> =
    parking_lot::Mutex::new(BTreeMap::new());

/// The command whose output is being checked, for the strict reading's messages.
static COMMAND: parking_lot::Mutex<String> = parking_lot::Mutex::new(String::new());

fn holds(name: &str, doc: &Value) {
    // (SONDE_SCHEMA_DUMP=dir keeps each output, to write a schema from)
    if let Ok(d) = std::env::var("SONDE_SCHEMA_DUMP") {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::write(
            Path::new(&d).join(format!("{name}.{n}.json")),
            serde_json::to_vec_pretty(doc).unwrap(),
        );
    }
    let s = schema(name);
    let mut seen = Seen::default();
    check(&s, &s, doc, "$", "", &mut seen);
    assert!(
        seen.errors.is_empty(),
        "{name}:\n{}",
        seen.errors.join("\n")
    );
    let command = COMMAND.lock().clone();
    for first in seen.undocumented.values_mut() {
        *first = format!("{first} of `{command}`");
    }
    // what another schema's definitions name is exercised there
    let (theirs, ours): (BTreeSet<String>, BTreeSet<String>) = std::mem::take(&mut seen.exercised)
        .into_iter()
        .partition(|p| p.contains('#'));
    seen.exercised = ours;
    let mut strict = STRICT.lock();
    for p in theirs {
        let (file, ptr) = p.split_once('#').unwrap();
        let other = file.strip_suffix(".schema.json").unwrap_or(file);
        strict
            .entry(other.to_string())
            .or_default()
            .exercised
            .insert(ptr.to_string());
    }
    strict.entry(name.to_string()).or_default().merge(seen);
}

/// The schema's properties no output of this test holds, each with why: a
/// property is exercised here, or listed here. One listed that an output
/// does hold, or that no schema names, fails too: the list says what is so.
/// A why that starts `timed:` is of a property a run's live timing gives
/// now and then (a loaded runner's requests fall otherwise): held or not.
const UNEXERCISED: &[(&str, &str, &str)] = &[
    (
        "show",
        "/$defs/retries/properties/more",
        "of a run of more calls sent again than are drawn (40): no recording here has so many",
    ),
    (
        "show",
        "/$defs/whole/properties/moreProcesses",
        "of a program of more processes than are listed: no recording here has so many",
    ),
    (
        "show",
        "/$defs/caller/properties/place",
        "a caller that is no place in code (an imported log's requester) is said only of a finding of an imported log, and no log imported here has one; callers.rs's tests read such a place",
    ),
    (
        "check-init",
        "/properties/secrets",
        "`sonde run`'s command is its words, never a variable set before them (the app's can be): program.rs's ci_command tests hold it",
    ),
    (
        "check-init",
        "/properties/hidden",
        "no run here is recorded with a secret in its command: program.rs's ci_command tests hold it",
    ),
    (
        "show",
        "/$defs/diagnosis/properties/also",
        "timed: a recorded run's diagnosis is of two findings only when its requests' timing joins them (35.0's macOS runner, now and then)",
    ),
    (
        "show",
        "/$defs/diagnosis/properties/serial",
        "timed: requests one after another join another finding's diagnosis only as a run's timing falls (35.0's macOS runner, now and then)",
    ),
    (
        "show",
        "/$defs/change/properties/left/properties/lost",
        "no program here loses its objects from one run to the next: fixloop.rs's tests hold it",
    ),
    (
        "show",
        "/$defs/runHeader/properties/heldFindings",
        "timed: a run is held to what its program's run before found of its timing alone; fixloop.rs's hysteresis test holds it",
    ),
    (
        "show-by",
        "/$defs/runHeader/properties/heldFindings",
        "timed: a run is held to what its program's run before found of its timing alone; fixloop.rs's hysteresis test holds it",
    ),
    (
        "show-by",
        "/$defs/runHeader/properties/poolBefore",
        "timed: a run queued for its client's pool is judged by the run before's; `show`'s holds it, and fixloop.rs's store-limit test",
    ),
    (
        "show-by",
        "/$defs/runHeader/properties/poolBefore/properties/atOnce",
        "timed: as `poolBefore`",
    ),
    (
        "show-by",
        "/$defs/runHeader/properties/poolBefore/properties/ms",
        "timed: as `poolBefore`",
    ),
    (
        "show-by",
        "/$defs/runHeader/properties/poolBefore/properties/offered",
        "timed: as `poolBefore`",
    ),
    (
        "show-by",
        "/$defs/runHeader/properties/poolBefore/properties/requests",
        "timed: as `poolBefore`",
    ),
    (
        "check",
        "/properties/check/properties/near",
        "timed: a loop near its threshold is the run's timing; fixloop.rs's hysteresis test holds it",
    ),
    (
        "check",
        "/properties/check/properties/near/items/properties/identity",
        "timed: as `near`",
    ),
    (
        "check",
        "/properties/check/properties/near/items/properties/text",
        "timed: as `near`",
    ),
    (
        "check",
        "/properties/check/properties/near/items/properties/count",
        "timed: as `near`",
    ),
    (
        "check",
        "/properties/check/properties/near/items/properties/known",
        "timed: as `near`",
    ),
    (
        "check",
        "/$defs/row/properties/unclear",
        "timed: a waiting row just past its room is one run's timing; program.rs's check tests hold it",
    ),
    (
        "show",
        "/$defs/calibration/properties/noiseMs",
        "no program here has runs enough to know its noise: depth.rs's calibrate tests hold it",
    ),
    (
        "replay",
        "/$defs/relied/properties/seenText",
        "only a batch delete is said in words, and the run replayed here sends none",
    ),
    (
        "replay-stores",
        "/$defs/relied/properties/seenText",
        "only a batch delete is said in words, and the run replayed here sends none",
    ),
    (
        "replay",
        "/$defs/fitReason/properties/probe",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "replay",
        "/$defs/fitReason/properties/verdict",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "replay",
        "/$defs/fitReason/properties/says",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "replay",
        "/$defs/fitReason/properties/saysText",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "replay-stores",
        "/$defs/fitReason/properties/probe",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "replay-stores",
        "/$defs/fitReason/properties/verdict",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "replay-stores",
        "/$defs/fitReason/properties/says",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "replay-stores",
        "/$defs/fitReason/properties/saysText",
        "the store sonde plays here answers all a run relies on as AWS does: no reason against it (relies.rs's tests hold the reasons)",
    ),
    (
        "endpoints-test",
        "/properties/identity/properties/Arn",
        "who the credentials are is STS's to say, and only an AWS endpoint has one: none here",
    ),
    (
        "endpoints-test",
        "/properties/identity/properties/UserId",
        "who the credentials are is STS's to say, and only an AWS endpoint has one: none here",
    ),
    (
        "endpoints-test",
        "/properties/identity/properties/Account",
        "who the credentials are is STS's to say, and only an AWS endpoint has one: none here",
    ),
    (
        "endpoints-probes",
        "/$defs/record/properties/firstByteMs",
        "sonde's own client does not time the first byte: a probe's record has none",
    ),
    (
        "endpoints-probes",
        "/$defs/record/properties/injected",
        "a probe's request is sent to the store, never failed in its place",
    ),
    (
        "endpoints-probes",
        "/$defs/record/properties/requestBodyTruncated",
        "no probe sends a body longer than a record keeps",
    ),
    (
        "endpoints-probes",
        "/$defs/record/properties/requester",
        "who sent a request is an imported log's to say",
    ),
];

/// What is wrong in the strict reading of `seen`, the outputs checked
/// against schema `name`: each line names the schema, the place and the
/// property, and what to do about it.
fn strict_findings(
    name: &str,
    schema: &Value,
    seen: &Seen,
    exempt: &[(&str, &str, &str)],
) -> Vec<String> {
    let mut wrong = Vec::new();
    for (place, first) in &seen.undocumented {
        let (object, property) = place.rsplit_once('.').unwrap_or(("$", place));
        wrong.push(format!(
            "{name}: undocumented property `{property}` of {object} (first seen at {first}): describe it in docs/schemas/{name}.schema.json"
        ));
    }
    let mut all = BTreeSet::new();
    named(schema, "", &mut all);
    let listed = |ptr: &str| exempt.iter().any(|(n, p, _)| *n == name && *p == ptr);
    for ptr in all.difference(&seen.exercised) {
        if !listed(ptr) {
            let property = ptr.rsplit('/').next().unwrap_or(ptr);
            wrong.push(format!(
                "{name}: unexercised property `{property}` (docs/schemas/{name}.schema.json#{ptr}): no output in crates/sonde-cli/tests/schemas.rs holds it; make one that does, or list it in UNEXERCISED with why"
            ));
        }
    }
    for (n, ptr, why) in exempt.iter().filter(|(n, _, _)| *n == name) {
        if !all.contains(*ptr) {
            wrong.push(format!(
                "{n}: UNEXERCISED lists {ptr} ({why}), which docs/schemas/{n}.schema.json does not name"
            ));
        } else if seen.exercised.contains(*ptr) && !why.starts_with("timed:") {
            wrong.push(format!(
                "{n}: UNEXERCISED lists {ptr} ({why}), which an output now holds: take it off the list"
            ));
        }
    }
    wrong
}

/// Every output checked so far, read strictly: nothing in them the schemas
/// do not name, and nothing the schemas name that none of them held.
fn strictly(checked: &[&str]) {
    let seen = STRICT.lock().clone();
    let mut wrong = Vec::new();
    for name in checked {
        let found = seen.get(*name).cloned().unwrap_or_default();
        wrong.extend(strict_findings(name, &schema(name), &found, UNEXERCISED));
    }
    for (n, ptr, _) in UNEXERCISED {
        if !checked.contains(n) {
            wrong.push(format!(
                "UNEXERCISED lists {ptr} of {n}, which is no schema"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} place(s) where the outputs and docs/schemas disagree:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

struct Bench {
    store: MiniS3,
    dir: tempfile::TempDir,
}

impl Bench {
    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    /// `sonde <args>`'s stdout, as JSON; it must succeed (or exit `code`).
    async fn json(&self, args: &[&str], code: i32) -> Value {
        self.json_of(args, &[code]).await
    }

    /// [`Bench::json`], exiting with one of `codes`.
    async fn json_of(&self, args: &[&str], codes: &[i32]) -> Value {
        *COMMAND.lock() = format!("sonde {}", args.join(" "));
        let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
            .current_dir(self.dir.path())
            .env("SONDE_CONFIG_DIR", self.path("config"))
            .env("SONDE_DATA_DIR", self.path("data"))
            .env("AWS_EC2_METADATA_DISABLED", "true")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .await
            .unwrap();
        assert!(
            o.status.code().is_some_and(|c| codes.contains(&c)),
            "{args:?}: {:?}, not one of {codes:?}: {}",
            o.status.code(),
            String::from_utf8_lossy(&o.stderr)
        );
        // (what a terminal acts on is escaped as JSON escapes it, never sent)
        let text = String::from_utf8_lossy(&o.stdout);
        assert!(
            !text.contains(['\u{7f}', '\u{202e}', '\u{9b}']),
            "{args:?}: {text}"
        );
        let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
            panic!(
                "{args:?}: {e}\n{}",
                String::from_utf8_lossy(&o.stdout)
                    .chars()
                    .take(400)
                    .collect::<String>()
            )
        });
        v
    }
}

/// What a terminal acts on, in a key: DEL and the mark that turns text's
/// direction.
const PLANTED: &str = "logs/\u{202e}gpj\u{7f}.";

/// A store with a bucket, an object (and one with [`PLANTED`] in its key)
/// and an upload never completed.
async fn store() -> MiniS3 {
    let store = MiniS3::start(true).await;
    let cfg = ClientConfig::new("t", &store.url, "us-east-1").unwrap();
    let c = S3Client::new(
        cfg,
        Arc::new(StaticProvider(Some(Credentials::new("k", "s", None)))),
        reqlog::RequestLog::default(),
    )
    .unwrap();
    for r in [
        S3Request::new("CreateBucket", http::Method::PUT).bucket("data"),
        S3Request::new("PutObject", http::Method::PUT)
            .bucket("data")
            .key("logs/a.json")
            .body(Body::from("{}")),
        S3Request::new("PutObject", http::Method::PUT)
            .bucket("data")
            .key(&format!("{PLANTED}json"))
            .body(Body::from("{}")),
        S3Request::new("CreateMultipartUpload", http::Method::POST)
            .bucket("data")
            .key("big")
            .query("uploads", ""),
    ] {
        c.send_raw(r).await.unwrap();
    }
    store
}

/// A store that lists one object (small, in Intelligent-Tiering) and no
/// uploads, and refuses everything else, its versions too (403, with the ids and the body S3 sends): its URL.
async fn refusing() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut seen = Vec::new();
                let mut buf = [0u8; 4096];
                while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => seen.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&seen);
                let line = head.lines().next().unwrap_or_default();
                let (status, body) = if line.starts_with("GET") && line.contains("uploads") {
                    (
                        "200 OK",
                        "<ListMultipartUploadsResult><Bucket>b</Bucket><IsTruncated>false</IsTruncated></ListMultipartUploadsResult>",
                    )
                } else if line.starts_with("GET") && line.contains("list-type=2") {
                    (
                        "200 OK",
                        "<ListBucketResult><Name>b</Name><KeyCount>1</KeyCount><IsTruncated>false</IsTruncated><Contents><Key>logs/a.json</Key><LastModified>2026-03-01T00:00:00.000Z</LastModified><ETag>\"e\"</ETag><Size>2048</Size><StorageClass>INTELLIGENT_TIERING</StorageClass></Contents></ListBucketResult>",
                    )
                } else {
                    (
                        "403 Forbidden",
                        "<Error><Code>AccessDenied</Code><Message>Access Denied</Message><RequestId>REQ1</RequestId><HostId>HOST1</HostId></Error>",
                    )
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\nx-amz-request-id: REQ1\r\nx-amz-id-2: HOST1\r\ncontent-type: application/xml\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = c.write_all(answer.as_bytes()).await;
            });
        }
    });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn every_json_output_is_as_its_schema_says() {
    let b = Bench {
        store: store().await,
        dir: tempfile::tempdir().unwrap(),
    };
    // two stores: a replay on several at once writes the same prefix on each
    let other = store().await;
    std::fs::create_dir_all(b.path("config")).unwrap();
    let endpoint = |id: &str, url: &str| {
        format!(
            "[[endpoint]]\nid = \"{id}\"\nname = \"{id}\"\nurl = \"{url}\"\nregion = \"us-east-1\"\npath-style = true\ncredentials = {{ kind = \"static\", access-key-id = \"k\", secret-access-key = \"s\" }}\n\n"
        )
    };
    // the demo's store (versions, delete markers, uploads with parts, a
    // lifecycle it takes), and one that refuses all but a listing of uploads
    let demo_store = sonde_core::demo::start().await.unwrap();
    let refusing = refusing().await;
    std::fs::write(
        b.path("config/config.toml"),
        format!(
            "{}{}{}{}{}",
            endpoint("a", &b.store.url),
            endpoint("b", &other.url),
            // (the demo store knows one key)
            endpoint("d", &demo_store.url())
                .replace("\"k\"", "\"AKIADEMODEMODEMO0000\"")
                .replace("\"s\"", "\"demo\""),
            endpoint("x", &refusing),
            endpoint("c", "https://store.example").replace(
                "path-style = true",
                "path-style = true\nca-file = \"/etc/ssl/store.pem\""
            ),
        ),
    )
    .unwrap();
    // (the tour runs in a folder of its own: where its code would be)
    std::fs::create_dir_all(b.path("tour")).unwrap();
    let demo = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
        .current_dir(b.path("tour"))
        .env("SONDE_CONFIG_DIR", b.path("config"))
        .env("SONDE_DATA_DIR", b.path("data"))
        .args(["run", "--demo"])
        .output()
        .await
        .unwrap();
    assert_eq!(demo.status.code(), Some(0));
    let run = std::fs::read_dir(b.path("data/runs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "sonde"))
        .unwrap();
    let s = run.to_str().unwrap();
    // the tour's fixed run, its program's second: no noise band is known,
    // so its calibration cannot tell, and says nothing (35.0)
    {
        let tours: Vec<_> = std::fs::read_dir(b.path("data/runs"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "sonde"))
            .collect();
        let mut fixed = Value::Null;
        for t in &tours {
            let shown = b
                .json(&["show", t.to_str().unwrap(), "-f", "json"], 0)
                .await;
            if shown["since"]["change"].is_object() {
                fixed = shown;
            }
        }
        let cal = &fixed["since"]["change"]["calibration"];
        // one run before: judged against what one run can tell, provisional
        assert_eq!(cal["provisional"], true, "{}", fixed["since"]);
        assert!(
            cal["text"].as_str().is_some_and(
                |t| t.ends_with("(one run before: judged against 10% and 50 ms, provisional)")
            ),
            "{}",
            fixed["since"]
        );
        // where each run's time went, the earlier's first (37.0): both timed
        let parts = &fixed["since"]["change"]["limit"];
        assert!(
            parts[0]["programMs"].is_number() && parts[1]["firstByteMs"].is_number(),
            "{}",
            fixed["since"]
        );
        holds("show", &fixed);
    }
    // the run tried under a fault, and its program tried before: a verdict
    // with its history
    {
        use sonde_analysis::trial;
        let clean = sonde_analysis::run::RunFile::open(&run).unwrap();
        let slowdown = sonde_proxy::fault::scenario("slowdown").unwrap();
        let mut now = trial::judge(&slowdown, &clean.records, 0, &clean.records, 0);
        // one that degraded: the request it turns on, and what to change
        now.standing = trial::Standing::Degraded;
        now.finding = Some(trial::TrialFinding {
            why: vec![vec![trial::Said {
                key: "trial.why.reads".into(),
                args: [("n", "1"), ("s", ""), ("it", "it")]
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            }]],
            at: Some(trial::Where {
                kind: "PutObject".into(),
                key: "b/state".into(),
                caller: Some("etl.py:12 in save".into()),
            }),
            sdk: Some("boto3 1.34".into()),
            advice: Some(trial::Said {
                key: "trial.advice.retry".into(),
                args: Default::default(),
            }),
            callers: Vec::new(),
        });
        // every figure a verdict may hold, so each is in the schema
        now.not_retryable = 1;
        now.read_again = 1;
        now.dropped_reads = 1;
        now.dropped_writes = 1;
        now.lost_writes = 1;
        now.checked = 1;
        now.reuploaded = 1;
        now.held = 2;
        now.waited = 1;
        now.stale = 3;
        now.late = 1;
        now.relisted = 1;
        now.others = 2;
        now.unasked = 1;
        now.looked_again = 1;
        now.missed = 1;
        now.rewrote = 1;
        now.cut = 2;
        now.resumed = 1;
        now.reread = 1;
        now.races = 2;
        now.read_back = 1;
        now.yielded = 1;
        now.fenced = true;
        now.backoff_ms = Some([10.0, 20.0, 40.0]);
        now.jitter = Some(false);
        now.jitter_too_short = true;
        now.retry_mode = Some("standard".into());
        now.retries_stopped = Some(trial::RetriesStopped::Quota);
        now.retry_after_ms = Some(500);
        now.retry_after_early = 1;
        now.delayed = 1;
        now.left_uploads = 1;
        now.wrote_twice = 1;
        now.run = Some("tour.slowdown.sonde".into());
        // and one pressed harder than once (`slowdown:3`)
        let mut pressed = now.clone();
        pressed.times = Some(3);
        // and one of the data
        let crash = sonde_proxy::fault::data_scenario("crash").unwrap();
        let at = now.finding.as_ref().and_then(|f| f.at.clone());
        let mut data = sonde_analysis::data::verdict(
            &crash,
            sonde_analysis::data::Data {
                tried: 8,
                stopped: Some(5),
                told: 1,
                writes: 12,
                objects: 7,
                varying: 1,
                untold: 1,
                wrong: vec![sonde_analysis::data::Wrong {
                    after: at.clone(),
                    write: Some(3),
                    missing: 1,
                    different: 1,
                    extra: 1,
                    key: Some("b/{trial}/state".into()),
                    by: at,
                    exit: Some(1),
                    endless: true,
                    exact: false,
                    read: true,
                    told: true,
                    claimed: Some("receipts/p-1041.json".into()),
                    refused: Some("DeleteObjects".into()),
                    commits: 1,
                }],
            },
            (12, 12),
        );
        // (a verdict `check` lets pass)
        data.standing = trial::Standing::Degraded;
        data.run = Some("tour.crash-1-again.sonde".into());
        trial::save(&run, &[now.clone(), pressed, data]).unwrap();
        // the line of code its finding names, where the program ran
        let cwd = clean.header.cwd.clone().expect("the tour's folder");
        std::fs::write(
            Path::new(&cwd).join("etl.py"),
            format!(
                "{}    s3.put_object(Bucket=b, Key=\"state\")\n",
                "\n".repeat(11)
            ),
        )
        .unwrap();
        let mut then = now.clone();
        then.standing = trial::Standing::Broke;
        let dir = run.parent().unwrap();
        let day = chrono::Utc::now() - chrono::Duration::days(1);
        trial::record(dir, "tour", "earlier.sonde", day, &[then]).unwrap();
        let name = run.file_name().unwrap().to_string_lossy();
        trial::record(dir, "tour", &name, chrono::Utc::now(), &[now]).unwrap();
    }

    // a run of the tour's program where nothing reached sonde: `since.empty`, not compared
    {
        let empty = b.path("empty.sonde");
        let e = empty.to_str().unwrap();
        let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
            .current_dir(b.dir.path())
            .env("SONDE_CONFIG_DIR", b.path("config"))
            .env("SONDE_DATA_DIR", b.path("data"))
            .args(["run", "--demo", "--name", "tour", "-o", e, "--", "true"])
            .stdin(Stdio::null())
            .output()
            .await
            .unwrap();
        assert_eq!(
            o.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        let shown = b.json(&["show", e, "-f", "json"], 0).await;
        assert_eq!(
            shown["since"]["empty"],
            Value::Bool(true),
            "{}",
            shown["since"]
        );
        // (36.0: said of the run itself, whatever its program)
        assert_eq!(shown["run"]["empty"], Value::Bool(true), "{}", shown["run"]);
        assert_eq!(shown["run"]["exitCode"], 0, "{}", shown["run"]);
        holds("show", &shown);
        holds(
            "show-by",
            &b.json(&["show", e, "--by", "kind", "-f", "json"], 0).await,
        );
    }
    // a run that says how it was recorded: a store given by its URL, path-style, a CA, TLS, a policy
    {
        let custom = b.path("custom.sonde");
        let mut header = sonde_analysis::run::RunHeader::new(
            "adhoc",
            "https://store.test:9000",
            "us-east-1",
            Some("true".into()),
        );
        header.path_style = true;
        header.ca_file = Some("/etc/ssl/store.pem".into());
        header.tls = true;
        header.policy = Some("no-delete".into());
        sonde_analysis::run::RunWriter::create(&custom, &header)
            .unwrap()
            .flush()
            .unwrap();
        let c = custom.to_str().unwrap();
        let shown = b.json(&["show", c, "--all", "-f", "json"], 0).await;
        for (field, value) in [
            ("pathStyle", Value::Bool(true)),
            ("caFile", Value::String("/etc/ssl/store.pem".into())),
            ("tls", Value::Bool(true)),
            ("policy", Value::String("no-delete".into())),
        ] {
            assert_eq!(shown["run"][field], value, "{}", shown["run"]);
        }
        holds("show", &shown);
        holds(
            "show-by",
            &b.json(&["show", c, "--by", "kind", "-f", "json"], 0).await,
        );
    }
    // reading a run
    holds("show", &b.json(&["show", s, "-f", "json"], 0).await);
    // what ready-made tools keep in a bucket: each a `format` of its own (55.0)
    for (job, format) in [
        ("restic", "restic"),
        ("kopia", "kopia"),
        ("litestream", "Litestream"),
        ("clickhouse", "ClickHouse"),
        ("dvc", "DVC"),
        ("mlflow", "MLflow"),
    ] {
        let run = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../analysis/tests/fixtures/engines/{job}.sonde"));
        let run = run.to_str().unwrap();
        let shown = b.json(&["show", run, "--all", "-f", "json"], 0).await;
        assert!(
            shown
                .to_string()
                .contains(&format!(r#""format":"{format}""#)),
            "{job}"
        );
        holds("show", &shown);
    }
    // a program's time before its first request, an attempt that failed and
    // was retried, a store not reached (34.7.0)
    {
        use reqlog::Sink;
        let timed = b.path("timed.sonde");
        let mut header = sonde_analysis::run::RunHeader::new(
            "adhoc",
            "http://127.0.0.1:9",
            "us-east-1",
            Some("python3 etl.py".into()),
        );
        let t0 = chrono::Utc::now();
        header.program_start = Some(t0 - chrono::Duration::milliseconds(400));
        header.program_ms = Some(900.0);
        let w = sonde_analysis::run::RunWriter::create(&timed, &header).unwrap();
        let get = |id: u64, at: i64, status: Option<u16>| reqlog::Record {
            id,
            time: t0 + chrono::Duration::milliseconds(at),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(if id < 3 { "k" } else { "lost" }.into()),
            status,
            latency_ms: 20.0,
            ..Default::default()
        };
        w.write(&get(1, 0, Some(503)));
        w.write(&get(2, 100, Some(200)));
        let mut lost = get(3, 200, None);
        lost.rare_mut().transport_error = Some(
            "error sending request: tcp connect error: Connection refused (os error 111)".into(),
        );
        w.write(&lost);
        w.flush().unwrap();
        drop(w);
        let t = timed.to_str().unwrap();
        let shown = b.json(&["show", t, "--all", "-f", "json"], 0).await;
        assert_eq!(
            shown["summary"]["beforeFirstMs"], 400.0,
            "{}",
            shown["summary"]
        );
        assert_eq!(
            shown["signals"]["errors"]["transportCauses"][0]["cause"], "connection refused",
            "{}",
            shown["signals"]
        );
        assert_eq!(
            shown["signals"]["errors"]["failedMs"], 20.0,
            "{}",
            shown["signals"]
        );
        holds("show", &shown);
        holds(
            "show-by",
            &b.json(&["show", t, "--by", "kind", "-f", "json"], 0).await,
        );
    }
    // no one limit: round trips and throttling near even; a tail of new
    // connections (34.9.0)
    {
        use reqlog::Sink;
        let even = b.path("even.sonde");
        let header = sonde_analysis::run::RunHeader::new(
            "adhoc",
            "http://127.0.0.1:9",
            "us-east-1",
            Some("python3 etl.py".into()),
        );
        let t0 = chrono::Utc::now();
        let w = sonde_analysis::run::RunWriter::create(&even, &header).unwrap();
        for i in 0..50u64 {
            let mut r = reqlog::Record {
                id: i + 1,
                time: t0 + chrono::Duration::milliseconds(i as i64 * 21),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("b".into()),
                key: Some(format!("k{i}").into()),
                status: Some(if i < 23 { 503 } else { 200 }),
                latency_ms: 20.0,
                ..Default::default()
            };
            r.first_byte_ms = Some(18.0).into();
            r.lists_mut()
                .response_headers
                .push(reqlog::Header::new(reqlog::CONN_HEADER, reqlog::CONN_NEW));
            w.write(&r);
        }
        w.flush().unwrap();
        drop(w);
        let shown = b
            .json(&["show", even.to_str().unwrap(), "--all", "-f", "json"], 0)
            .await;
        assert_eq!(shown["limit"]["second"], "throttled", "{}", shown["limit"]);
        assert_eq!(shown["tail"]["newConnections"], 5, "{}", shown["tail"]);
        holds("show", &shown);
    }
    // queued for the client's pool (38.0): more at once got more done, so a
    // larger pool, the run's SDK first; or it held, and none
    for (name, rises) in [("rises.sonde", true), ("flat.sonde", false)] {
        use reqlog::Sink;
        let path = b.path(name);
        let mut header = sonde_analysis::run::RunHeader::new(
            "adhoc",
            "http://127.0.0.1:9",
            "us-east-1",
            Some("python3 etl.py".into()),
        );
        // the run before's, said not to help (39.0): held so
        if !rises {
            header.pool_before = Some(sonde_analysis::pool::Tried {
                at_once: 16,
                ms: 4000.0,
                offered: false,
                requests: 1200,
            });
        }
        let t0 = chrono::Utc::now();
        let w = sonde_analysis::run::RunWriter::create(&path, &header).unwrap();
        let (mut at, mut id) = (0.0, 0u64);
        // a few waves of 4 and 8 at once, then most of the run at 16: each
        // as fast (rises), or slower as more are in flight (flat)
        for (k, waves) in [(4u64, 20), (8, 20), (16, 60)] {
            let ms = if rises { 50.0 } else { 12.5 * k as f64 };
            for _ in 0..waves {
                for _ in 0..k {
                    id += 1;
                    let mut r = reqlog::Record {
                        id,
                        time: t0 + chrono::Duration::microseconds((at * 1000.0) as i64),
                        method: "GET".into(),
                        kind: "GetObject".into(),
                        bucket: Some("b".into()),
                        key: Some(format!("k{id}").into()),
                        status: Some(200),
                        latency_ms: ms,
                        ..Default::default()
                    };
                    r.first_byte_ms = Some(ms * 0.9).into();
                    r.lists_mut().request_headers.push(reqlog::Header::new(
                        "user-agent",
                        "Boto3/1.44.2 md/Botocore#1.44.2 Botocore/1.44.2",
                    ));
                    w.write(&r);
                }
                at += ms;
            }
        }
        w.flush().unwrap();
        drop(w);
        let shown = b
            .json(&["show", path.to_str().unwrap(), "--all", "-f", "json"], 0)
            .await;
        let limit = &shown["limit"];
        // more at once that got no more done is the store's limit (40.0),
        // its reading kept
        let kind = if rises { "concurrency" } else { "firstByte" };
        assert_eq!(limit["kind"], kind, "{limit}");
        assert_eq!(
            shown["run"]["poolBefore"].is_object(),
            !rises,
            "{}",
            shown["run"]
        );
        if rises {
            assert_eq!(limit["atOnce"]["reading"], "rises", "{limit}");
            assert_eq!(limit["fixes"][0]["sdk"], "python", "{limit}");
            assert!(
                limit["fixes"][0]["code"]
                    .as_str()
                    .unwrap()
                    .contains("max_pool_connections=32")
            );
        } else {
            assert_eq!(limit["atOnce"]["reading"], "flat", "{limit}");
            assert!(
                limit["atOnce"]["rate"].as_f64().is_some_and(|l| l > 0.0),
                "{limit}"
            );
            assert!(limit.get("fixes").is_none(), "{limit}");
        }
        holds("show", &shown);
    }
    // every request failed (eval41 A4): the limit is `failed` with why, for
    // `-f json` as for the text (40.0: `program`, "your program's own work")
    for (name, why) in [
        ("away.sonde", "unreachable"),
        ("nobucket.sonde", "noBucket"),
    ] {
        use reqlog::Sink;
        let path = b.path(name);
        let mut header = sonde_analysis::run::RunHeader::new(
            "adhoc",
            "http://127.0.0.1:9",
            "us-east-1",
            Some("python3 etl.py".into()),
        );
        header.program_ms = Some(600.0);
        header.program_start = Some(chrono::Utc::now());
        let t0 = header.program_start.unwrap() + chrono::Duration::milliseconds(5);
        let w = sonde_analysis::run::RunWriter::create(&path, &header).unwrap();
        for id in 1..=3u64 {
            let mut r = reqlog::Record {
                id,
                time: t0 + chrono::Duration::milliseconds(id as i64 * 150),
                method: "GET".into(),
                kind: "GetObject".into(),
                bucket: Some("nobucket".into()),
                key: Some("k".into()),
                latency_ms: 2.0,
                ..Default::default()
            };
            if why == "unreachable" {
                r.rare_mut().transport_error = Some("connection refused".into());
            } else {
                r.status = Some(404);
                r.rare_mut().error_body =
                    Some("<Error><Code>NoSuchBucket</Code><Message>x</Message></Error>".into());
            }
            w.write(&r);
        }
        w.flush().unwrap();
        drop(w);
        // a client of it that went to another store, as its hook says (52.0)
        let mut said = std::fs::read_to_string(&path).unwrap();
        said.push_str(
            "{\"places\":{\"pid\":7,\"time\":1,\"elsewhere\":[{\"agent\":\"Boto3/1.43\",\"host\":\"other:9000\",\"at\":\"etl.py:4 load\"}]}}\n",
        );
        std::fs::write(&path, said).unwrap();
        let shown = b
            .json(&["show", path.to_str().unwrap(), "--all", "-f", "json"], 0)
            .await;
        let gone = &shown["elsewhere"][0];
        assert_eq!(gone["client"], "boto3", "{gone}");
        assert_eq!(gone["host"], "other:9000", "{gone}");
        assert_eq!(gone["place"], "etl.py:4 load", "{gone}");
        let limit = &shown["limit"];
        assert_eq!(limit["kind"], "failed", "{limit}");
        assert_eq!(limit["why"], why, "{limit}");
        assert!(
            !limit["text"]
                .as_str()
                .unwrap()
                .contains("program's own work"),
            "{limit}"
        );
        // it did nothing: not compared (eval41 A1)
        assert_eq!(shown["since"]["allFailed"], true, "{}", shown["since"]);
        assert_eq!(shown["since"]["verdict"], "unclear", "{}", shown["since"]);
        holds("show", &shown);
        // nor does it pass a check, or become a budget's source (41 review)
        let p = path.to_str().unwrap();
        let checked = b
            .json(&["check", p, "--baseline", "none", "-f", "json"], 5)
            .await;
        assert_eq!(checked["passed"], false, "{checked}");
        holds("check", &checked);
        b.json_of(&["check", p, "--init", "-f", "json"], &[64])
            .await;
    }
    // an SDK backing off after 503 SlowDown (eval41 A3): the throttle's
    // time, not the program's own work
    {
        use reqlog::Sink;
        let path = b.path("backoff.sonde");
        let mut header = sonde_analysis::run::RunHeader::new(
            "adhoc",
            "http://127.0.0.1:9",
            "us-east-1",
            Some("python3 etl.py".into()),
        );
        header.program_ms = Some(2700.0);
        header.program_start = Some(chrono::Utc::now());
        let t0 = header.program_start.unwrap() + chrono::Duration::milliseconds(5);
        let w = sonde_analysis::run::RunWriter::create(&path, &header).unwrap();
        for call in 0..5u64 {
            for attempt in 0..2u64 {
                let mut r = reqlog::Record {
                    id: call * 2 + attempt + 1,
                    time: t0 + chrono::Duration::milliseconds((call * 520 + attempt * 505) as i64),
                    method: "GET".into(),
                    kind: "GetObject".into(),
                    bucket: Some("b".into()),
                    key: Some(format!("k{call}").into()),
                    status: Some(if attempt == 0 { 503 } else { 200 }),
                    latency_ms: 5.0,
                    ..Default::default()
                };
                r.first_byte_ms = Some(4.0).into();
                w.write(&r);
            }
        }
        w.flush().unwrap();
        drop(w);
        let shown = b
            .json(&["show", path.to_str().unwrap(), "--all", "-f", "json"], 0)
            .await;
        assert_eq!(shown["limit"]["kind"], "throttled", "{}", shown["limit"]);
        assert!(
            shown["time"]["backoffMs"]
                .as_f64()
                .is_some_and(|ms| ms > 2000.0),
            "{}",
            shown["time"]
        );
        holds("show", &shown);
    }
    holds(
        "show",
        &b.json(&["show", s, "--requests", "-f", "json"], 0).await,
    );
    // one with nothing found: no what-if, as the schema says
    {
        let quiet = b.path("quiet.log");
        std::fs::write(
            &quiet,
            "79a5 lake [06/Feb/2031:00:00:38 +0000] 192.0.2.3 - 3E57 REST.GET.OBJECT t/a \"GET /lake/t/a HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
        )
        .unwrap();
        let q = b.path("quiet.sonde");
        let text = std::fs::read_to_string(&quiet).unwrap();
        let (_, run) = sonde_analysis::import::import(&text, "quiet").unwrap();
        sonde_analysis::import::save(&run, &q).unwrap();
        let q = q.to_str().unwrap();
        let shown = b.json(&["show", q, "--all", "-f", "json"], 0).await;
        assert!(shown["whatIf"].is_null(), "{}", shown["whatIf"]);
        // a log's time is no program's: no time account
        assert!(shown["time"].is_null(), "{}", shown["time"]);
        // no command records an import again: said, with what does (38.0)
        assert!(shown["verify"].is_null(), "{shown}");
        assert!(
            shown["verifyMissing"]
                .as_str()
                .is_some_and(|w| w.contains("sonde run")),
            "{shown}"
        );
        holds("show", &shown);
        holds(
            "show",
            &b.json(&["show", q, "--all", "-f", "json"], 0).await,
        );
    }
    // one kind of request of many: not few, so `few` is left out
    {
        let line = "79a5 lake [06/Feb/2031:00:00:38 +0000] 192.0.2.3 - 3E57 REST.GET.OBJECT t/a \"GET /lake/t/a HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n";
        let (_, run) = sonde_analysis::import::import(&line.repeat(30), "many").unwrap();
        let m = b.path("many.sonde");
        sonde_analysis::import::save(&run, &m).unwrap();
        let m = m.to_str().unwrap();
        let summary = b.json(&["show", m, "-f", "json"], 0).await;
        // one table of the kinds of request: `waiting.byKind`
        assert!(summary["summary"].get("kinds").is_none(), "{summary}");
        holds("show", &summary);
        // each kind's throttled and given-up requests, and a split row's
        // bytes, as the store answered them: 503 SlowDown, a 500 not retried
        let failing = concat!(
            "79a5 lake [06/Feb/2031:00:00:38 +0000] 192.0.2.3 - 3E58 REST.GET.OBJECT t/b \"GET /lake/t/b HTTP/1.1\" 503 SlowDown 0 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
            "79a5 lake [06/Feb/2031:00:00:39 +0000] 192.0.2.3 - 3E59 REST.GET.OBJECT t/c \"GET /lake/t/c HTTP/1.1\" 500 InternalError 0 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
        );
        let (_, run) =
            sonde_analysis::import::import(&format!("{}{failing}", line.repeat(30)), "failing")
                .unwrap();
        let f = b.path("failing.sonde");
        sonde_analysis::import::save(&run, &f).unwrap();
        let f = f.to_str().unwrap();
        let shown = b.json(&["show", f, "--all", "-f", "json"], 0).await;
        holds("show", &shown);
        let get = shown["waiting"]["byKind"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["kind"] == "GetObject" && g["missed"] == false)
            .unwrap_or_else(|| panic!("{}", shown["waiting"]));
        assert_eq!(get["throttled"], 1, "{get}");
        assert_eq!(get["gaveUp"], 2, "{get}");
        let by = b.json(&["show", f, "--by", "kind", "-f", "json"], 0).await;
        holds("show-by", &by);
        let row = &by["split"]["rows"][0];
        assert_eq!(row["bytesDown"], 30 * 4096, "{row}");
        assert_eq!(row["bytesUp"], 0, "{row}");
        // its figures rounded as every `show -f json` (34.5.0 wrote 21.718843000000003)
        fn fractions(v: &serde_json::Value, key: &str, out: &mut Vec<String>) {
            match v {
                serde_json::Value::Object(m) => m.iter().for_each(|(k, x)| fractions(x, k, out)),
                serde_json::Value::Array(a) => a.iter().for_each(|x| fractions(x, key, out)),
                serde_json::Value::Number(n) if n.is_f64() => {
                    let t = n.to_string();
                    let digits = t
                        .split(['e', 'E'])
                        .next()
                        .unwrap_or(&t)
                        .replace(['.', '-'], "");
                    if digits.trim_start_matches('0').len() > 7 {
                        out.push(format!("{key} = {t}"));
                    }
                }
                _ => {}
            }
        }
        let mut long = Vec::new();
        fractions(&by["split"], "split", &mut long);
        assert!(long.is_empty(), "{long:?}");
        // an imported log's month, at the rate of its span
        assert!(summary["month"].is_null() || summary["month"]["from"] == "log");
    }
    // more keys than the table of a split holds: the rest is `other`
    {
        let lines: String = (0..14)
            .map(|i| format!("79a5 lake [06/Feb/2031:00:{:02}:38 +0000] 192.0.2.3 arn:aws:iam::1:user/etl 3E57 REST.GET.OBJECT t/k{i} \"GET /lake/t/k{i} HTTP/1.1\" 200 - 4096 4096 12 10 \"-\" \"boto3/1.34\" - x SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n", 10 + i))
            .collect();
        let (_, run) = sonde_analysis::import::import(&lines, "keys").unwrap();
        let k = b.path("keys.sonde");
        sonde_analysis::import::save(&run, &k).unwrap();
        let k = k.to_str().unwrap();
        let split = b.json(&["show", k, "--by", "key", "-f", "json"], 0).await;
        let last = split["split"]["rows"].as_array().unwrap().last().unwrap();
        assert_eq!(last["other"], true, "{last}");
        holds("show-by", &split);
        // a log's month, at the rate of its span; and who sent its requests
        assert_eq!(split["run"]["wholeSeconds"], true, "{}", split["run"]);
        let all = b
            .json(&["show", k, "--all", "--requests", "-f", "json"], 0)
            .await;
        assert!(
            all["requests"][0]["requester"].is_string(),
            "{}",
            all["requests"][0]
        );
        assert_eq!(all["month"]["from"], "log", "{}", all["month"]);
        holds("show", &all);
    }
    // a trial's own run: its scenario, the clean run it is of, the requests
    // sonde failed in the store's place, and a body sent that was cut
    {
        let mut tried = sonde_analysis::run::RunFile::open(&run).unwrap();
        tried.header.scenario = Some("slowdown".into());
        tried.header.trial_of = Some(run.file_name().unwrap().to_string_lossy().into_owned());
        tried.header.git = Some(sonde_analysis::run::GitStamp {
            commit: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678".into(),
            branch: Some("main".into()),
            dirty: true,
        });
        for r in tried.records.iter_mut().take(2) {
            let mut v = serde_json::to_value(&*r).unwrap();
            v["injected"] = "slowdown".into();
            v["status"] = 503.into();
            v["requestBody"] = "<Delete><Object><Key>a</Key></Object></Delete>".into();
            v["requestBodyTruncated"] = true.into();
            *r = serde_json::from_value(v).unwrap();
        }
        let file = b.path("tried.sonde");
        sonde_analysis::import::save(&tried, &file).unwrap();
        let t = file.to_str().unwrap();
        let shown = b.json(&["show", t, "--requests", "-f", "json"], 0).await;
        assert_eq!(shown["run"]["scenario"], "slowdown", "{}", shown["run"]);
        assert_eq!(shown["requests"][0]["injected"], "slowdown");
        holds("show", &shown);
        holds(
            "show",
            &b.json(&["show", t, "--all", "-f", "json"], 0).await,
        );
        holds(
            "show-by",
            &b.json(&["show", t, "--by", "kind", "-f", "json"], 0).await,
        );
        holds(
            "check",
            &b.json(
                &[
                    "check",
                    t,
                    "--config",
                    &budget("max-requests = 100000"),
                    "-f",
                    "json",
                ],
                0,
            )
            .await,
        );
    }
    // a run recorded elsewhere, its command's secret hidden: no `verify`
    // with `…` in its place, and why (`verifyMissing`)
    {
        let mut theirs = sonde_analysis::run::RunFile::open(&run).unwrap();
        theirs.header.command = Some("python etl.py --token …".into());
        let file = b.path("theirs.sonde");
        sonde_analysis::import::save(&theirs, &file).unwrap();
        let t = file.to_str().unwrap();
        let shown = b.json(&["show", t, "-f", "json"], 0).await;
        assert!(shown["verify"].is_null(), "{}", shown["verify"]);
        assert!(
            shown["verifyMissing"]
                .as_str()
                .is_some_and(|w| w.contains("values hidden")),
            "{shown}"
        );
        holds("show", &shown);
        let checked = b
            .json(
                &[
                    "check",
                    t,
                    "--config",
                    &budget("max-requests = 100000"),
                    "-f",
                    "json",
                ],
                0,
            )
            .await;
        assert!(checked.get("verify").is_none(), "{checked}");
        assert!(checked["verifyMissing"].is_string(), "{checked}");
        holds("check", &checked);
    }
    holds(
        "show",
        &b.json(&["show", s, "--errors", "-f", "json"], 0).await,
    );
    holds(
        "show",
        &b.json(&["show", s, "--all", "-f", "json"], 0).await,
    );
    let summary = b.json(&["show", s, "-f", "json"], 0).await;
    assert_eq!(summary["trials"][0]["history"].as_array().unwrap().len(), 2);
    // the plan (--all: by place): every finding in one diagnosis; where the time went
    let whole = b.json(&["show", s, "--all", "-f", "json"], 0).await;
    let findings = whole["findings"].as_array().unwrap().len();
    let mut placed: Vec<u64> = whole["diagnoses"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|d| {
            d["findings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i.as_u64().unwrap())
        })
        .collect();
    placed.sort_unstable();
    assert_eq!(
        placed,
        (0..findings as u64).collect::<Vec<_>>(),
        "{}",
        whole["diagnoses"]
    );
    // each diagnosis's level as `check` holds warnings: a warning among its findings
    for d in whole["diagnoses"].as_array().unwrap() {
        let warned = d["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| whole["findings"][i.as_u64().unwrap() as usize]["level"] == "warn");
        assert_eq!(d["level"], if warned { "warn" } else { "info" }, "{d}");
        // every finding of it a member, with its own lines and fix (35.0)
        let members: Vec<&Value> = d["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| &m["identity"])
            .collect();
        let identities: Vec<&Value> = d["identities"].as_array().unwrap().iter().collect();
        assert_eq!(members, identities, "{d}");
        // the headline's lines and fix are its first member's, said once (36.0)
        assert!(d.get("fix").is_none() && d.get("at").is_none(), "{d}");
        // 37.0: each member's `at` is there (null when not known), and what
        // a diagnosis saves is there when it is 0
        for m in d["members"].as_array().unwrap() {
            assert!(
                m.get("at").is_some_and(|a| a.is_array() || a.is_null()),
                "{m}"
            );
        }
        for k in ["savesMs", "savesCost", "savesRequests"] {
            assert!(d[k].is_number(), "{k}: {d}");
        }
    }
    assert!(whole["time"]["wallMs"].is_number(), "{}", whole["time"]);
    // a verdict is its table's row: why, where and what to change are a
    // finding of the run's, with its caller and its fix
    let t = &summary["trials"][0];
    for gone in ["where", "advice", "reasons", "reasonsText", "finding"] {
        assert!(t.get(gone).is_none(), "{gone}: {t}");
    }
    let found = summary["diagnoses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["identities"][0] == "trial|slowdown")
        .unwrap_or_else(|| panic!("{}", summary["diagnoses"]));
    assert_eq!(found["kind"], "trial", "{found}");
    let head = &found["members"][0];
    assert_eq!(head["at"][0]["file"], "etl.py", "{found}");
    assert_eq!(head["at"][0]["line"], 12, "{found}");
    assert!(head["at"][0].get("place").is_none(), "{found}");
    assert_eq!(
        head["at"][0]["code"], "s3.put_object(Bucket=b, Key=\"state\")",
        "{found}"
    );
    assert!(
        head["text"]
            .as_str()
            .is_some_and(|x| x.starts_with("degraded under slowdown: gave up on 1 failed read")),
        "{found}"
    );
    assert!(found.get("savingText").is_none(), "{found}");
    // and in its fix loop: degraded before, degraded now
    let open = summary["since"]["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|f| f["identity"] == "trial|slowdown");
    assert_eq!(
        open.map(|f| &f["state"]),
        Some(&Value::from("open")),
        "{}",
        summary["since"]
    );
    // a Python program that writes a Delta table (its lines, its processor,
    // its commits that grow, the run on a store farther away: all of `why`)
    let table = b
        .json(
            &[
                "show",
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../analysis/tests/fixtures/delta-python.sonde")
                    .to_str()
                    .unwrap(),
                "-f",
                "json",
                "--all",
            ],
            0,
        )
        .await;
    holds("show", &table);
    assert_eq!(table["why"]["publishing"]["tables"][0]["format"], "Delta");
    // a program of several functions and processes (its whole time, the ways
    // to its requests, each process; 45.0)
    {
        let ways = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../analysis/tests/fixtures/python-paths.sonde");
        let ways = ways.to_str().unwrap();
        for all in [&["--all"][..], &[]] {
            let args = [&["show", ways, "-f", "json"], all].concat();
            holds("show", &b.json(&args, 0).await);
        }
        for by in [
            "path",
            "state",
            "critical",
            "retry",
            "data",
            "order",
            "publish",
            "history",
            "origin",
            "failure",
            "overwrite",
            "premise",
            "arrival",
            "listing",
            "lineage",
        ] {
            let args = ["show", ways, "--by", by, "-f", "json"];
            holds("show-by", &b.json(&args, 0).await);
        }
        // files made one after they were deleted, a marker too early, and
        // objects written again and again as they are read (46.2)
        let mut published = sonde_analysis::run::RunFile::open(Path::new(ways)).unwrap();
        let of = published.records.last().unwrap().clone();
        let mut at = of.time + chrono::Duration::seconds(1);
        let mut send = |kind: &str, key: String, ms: f64| {
            let method = match kind {
                "GetObject" | "ListObjectsV2" => "GET",
                "DeleteObject" => "DELETE",
                _ => "PUT",
            };
            let mut r = of.clone();
            r.id = published.records.last().unwrap().id + 1;
            (r.kind, r.method, r.key) = (kind.into(), method.into(), Some(key.as_str().into()));
            (r.time, r.latency_ms, r.status) = (at, ms, Some(200));
            (r.request_bytes, r.response_bytes) = (Some(9_000).into(), Some(9_000).into());
            published.records.push(r);
            at += chrono::Duration::milliseconds(20);
        };
        for n in 0..4 {
            send("GetObject", format!("old/{n}.json"), 9.0);
        }
        for n in 0..4 {
            send("DeleteObject", format!("old/{n}.json"), 9.0);
        }
        send("PutObject", "old/all.json".into(), 9.0);
        for folder in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"] {
            send("PutObject", format!("out/{folder}/x.json"), 9.0);
            send("PutObject", format!("out/{folder}/_SUCCESS"), 9.0);
            send("PutObject", format!("out/{folder}/y.json"), 9.0);
        }
        // more tables than are told, their commits held to nothing (54.0)
        for n in 0..8 {
            send(
                "PutObject",
                format!(
                    "t{n}/part-0000{n}-3b9f0b3e-6d57-4a7e-9d2c-5b7a1c2d3e4f-c000.snappy.parquet"
                ),
                9.0,
            );
            for v in 0..2 {
                send("PutObject", format!("t{n}/_delta_log/{v:020}.json"), 9.0);
            }
        }
        for key in ["s/1.json", "s/2.json", "s/3.json", "s/4.json"] {
            for _ in 0..60 {
                send("GetObject", key.into(), 9.0);
            }
            send("GetObject", key.into(), 60.0);
            send("PutObject", key.into(), 9.0);
            send("PutObject", key.into(), 9.0);
            send("DeleteObject", key.into(), 9.0);
        }
        // more folders of a listing read than are told (47.0)
        send("ListObjectsV2", String::new(), 9.0);
        for folder in 'a'..='n' {
            send("GetObject", format!("told/{folder}/x.json"), 9.0);
        }
        // written over at once, by many lines, each in a folder of its own,
        // and as many kinds of failure left as they were (48.0)
        let mut lines = 0;
        for folder in 'a'..='n' {
            for _ in 0..2 {
                send("PutObject", format!("over/{folder}/x.json"), 900.0);
                lines += 1;
            }
        }
        for status in 500..512 {
            send("GetObject", format!("failed/{status}.json"), 9.0);
        }
        let n = published.records.len();
        for r in &mut published.records[n - 12..] {
            let key = r.key.as_deref().unwrap();
            r.status = key[7..10].parse().ok();
        }
        for (i, r) in published.records[n - 12 - lines..n - 12]
            .iter_mut()
            .enumerate()
        {
            let headers = &mut r.lists_mut().response_headers;
            headers.retain(|h| !h.name.eq_ignore_ascii_case("etag"));
            headers.push(reqlog::Header::new("ETag", format!("\"{i}\"")));
        }
        published.header.program_exit = Some(0);
        let file = b.path("published.sonde");
        sonde_analysis::import::save(&published, &file).unwrap();
        let file = file.to_str().unwrap();
        let shown = b.json(&["show", file, "-f", "json"], 0).await;
        holds("show", &shown);
        let gaps = shown["why"]["publishing"]["gaps"].as_array().unwrap();
        assert!(gaps.iter().any(|g| g["as"] == "gone"), "{gaps:?}");
        assert!(gaps.iter().any(|g| g["as"] == "early"), "{gaps:?}");
        let tables = &shown["why"]["publishing"];
        assert_eq!(tables["moreTables"], 2, "{tables}");
        assert_eq!(tables["tables"][0]["guard"], "none");
        assert_eq!(tables["tables"][0]["versions"][0]["files"], 1);
        assert_eq!(shown["why"]["premises"]["premises"][0]["kind"], "oneWriter");
        let object = &shown["why"]["history"]["objects"][0];
        assert_eq!(object["outlived"], 1, "{object}");
        assert_eq!(shown["why"]["over"]["unread"], 14);
        assert_eq!(shown["why"]["aftermath"]["groups"][0]["became"], "wentOn");
        for by in ["publish", "history", "overwrite"] {
            let args = ["show", file, "--by", by, "-f", "json"];
            holds("show-by", &b.json(&args, 0).await);
        }
        // what comes while a folder is read, and an edit nothing holds (49.0)
        published.records.clear();
        let mut id = 0;
        let mut send = |to: &mut Vec<reqlog::Record>,
                        kind: &str,
                        key: &str,
                        second: i64,
                        said: Option<String>| {
            let mut r = of.clone();
            id += 1;
            (r.id, r.kind, r.status, r.latency_ms) = (id, kind.into(), Some(200), 9.0);
            r.method = if kind == "PutObject" { "PUT" } else { "GET" }.into();
            r.time = of.time + chrono::Duration::milliseconds(second * 1000 + id as i64);
            r.key = said.is_none().then(|| key.into());
            r.lists_mut().request_headers.clear();
            r.lists_mut().response_headers.clear();
            if let Some(said) = said {
                let keys = said.lines().count().to_string();
                let l = r.lists_mut();
                l.query.push(("prefix".into(), key.into()));
                l.response_headers
                    .push(reqlog::Header::new("x-sonde-keys", keys));
                l.response_headers
                    .push(reqlog::Header::new(reqlog::LISTED_HEADER, said));
            }
            to.push(r);
        };
        let start = of.time.timestamp();
        send(
            &mut published.records,
            "ListObjectsV2",
            "in/",
            0,
            Some(String::new()),
        );
        for round in 1..4 {
            let keys: Vec<i64> = (0..4).map(|n| round * 4 + n).collect();
            let said = keys
                .iter()
                .map(|n| format!("{} 10 in/{n}.json\n", start + round * 10 - 4));
            send(
                &mut published.records,
                "ListObjectsV2",
                "in/",
                round * 10,
                Some(said.collect()),
            );
            for n in keys.iter().filter(|n| **n != 9) {
                send(
                    &mut published.records,
                    "GetObject",
                    &format!("in/{n}.json"),
                    round * 10,
                    None,
                );
            }
        }
        // (a look and a write held to it)
        send(&mut published.records, "GetObject", "held.json", 38, None);
        send(&mut published.records, "PutObject", "held.json", 39, None);
        (published.records.last_mut().unwrap().lists_mut())
            .request_headers
            .push(reqlog::Header::new("If-Match", "\"1\""));
        send(&mut published.records, "GetObject", "state.json", 40, None);
        send(&mut published.records, "PutObject", "state.json", 41, None);
        let came = published.clone();
        // the same in more folders, more files and more edits than are said,
        // and one edit another's write came in (each edit a line of its own)
        for n in 0..400 {
            let at = 50 + n;
            if n % 40 == 0 {
                let said =
                    (n..n + 40).map(|k| format!("{} 10 in/{}.json\n", start + 49 + n, k + 100));
                send(
                    &mut published.records,
                    "ListObjectsV2",
                    "in/",
                    at,
                    Some(said.collect()),
                );
            }
            send(
                &mut published.records,
                "GetObject",
                &format!("in/{}.json", n + 100),
                at,
                None,
            );
        }
        for n in 0..12 {
            send(
                &mut published.records,
                "ListObjectsV2",
                &format!("part{}/", "x".repeat(n)),
                500,
                Some(String::new()),
            );
        }
        for n in 0..70 {
            send(
                &mut published.records,
                "HeadObject",
                &format!("edits/{n}.json"),
                600 + 2 * n,
                None,
            );
            published.records.last_mut().unwrap().status = Some(404);
            send(
                &mut published.records,
                "PutObject",
                &format!("edits/{n}.json"),
                601 + 2 * n,
                None,
            );
            for r in published.records.iter_mut().rev().take(2) {
                let place = format!("job.py:{} edit{}", 10 + n % 14, n % 14);
                r.lists_mut()
                    .request_headers
                    .push(reqlog::Header::new("x-sonde-caller", place));
            }
        }
        send(&mut published.records, "GetObject", "slow.json", 800, None);
        send(&mut published.records, "PutObject", "slow.json", 801, None);
        published.records.last_mut().unwrap().latency_ms = 3000.0;
        send(&mut published.records, "PutObject", "slow.json", 802, None);
        let many = b.path("came-many.sonde");
        sonde_analysis::import::save(&published, &many).unwrap();
        let shown = b
            .json(&["show", many.to_str().unwrap(), "-f", "json"], 0)
            .await;
        holds("show", &shown);
        assert_eq!(shown["why"]["premises"]["more"], 4);
        let published = came;
        let file = b.path("came.sonde");
        sonde_analysis::import::save(&published, &file).unwrap();
        let file = file.to_str().unwrap();
        for all in [&["--all"][..], &[]] {
            let args = [&["show", file, "-f", "json"], all].concat();
            let shown = b.json(&args, 0).await;
            holds("show", &shown);
            let why = &shown["why"];
            assert_eq!(
                (&why["came"]["came"], &why["came"]["missed"]),
                (&12.into(), &1.into())
            );
            assert_eq!(why["premises"]["premises"][0]["kind"], "alone");
            assert_eq!(
                why["premises"]["windows"][0]["key"],
                format!("{}/state.json", of.bucket.as_deref().unwrap())
            );
            assert_eq!(why["taken"]["objects"], 12);
        }
        for by in ["premise", "arrival", "listing", "lineage"] {
            let args = ["show", file, "--by", by, "-f", "json"];
            holds("show-by", &b.json(&args, 0).await);
        }
        // an agent's claims of it: one that holds, and one that does not (50.0)
        {
            let (read, write) = (published.records.len() - 2, published.records.len() - 1);
            let (read, write) = (published.records[read].id, published.records[write].id);
            let files: Vec<u64> = (published.records.iter())
                .filter(|r| r.key.as_deref().is_some_and(|k| k.starts_with("in/")))
                .map(|r| r.id)
                .collect();
            let answer = serde_json::json!({"claims": [
                {"title": "it would lose another's write", "why": "no If-Match", "change": "send one",
                 "requests": [read, write], "trial": "two-copies",
                 "facts": [{"is": "same-object", "first": read, "then": write},
                           {"is": "other-content", "first": read, "then": write},
                           {"is": "unconditional", "write": write}]},
                // (no ETag, and of one size: not known)
                {"title": "it reads one content twice", "requests": [],
                 "facts": [{"is": "same-content", "first": files[0], "then": files[1]}]},
                {"title": "it reads it late", "requests": [write],
                 "facts": [{"is": "after", "first": write, "then": read}]},
            ]});
            std::fs::write(b.path("answer.json"), answer.to_string()).unwrap();
            let with = match cfg!(windows) {
                true => "cmd /c type answer.json",
                false => "cat answer.json",
            };
            let said = b
                .json(&["review", file, "--with", with, "-f", "json"], 0)
                .await;
            holds("review", &said);
            let of = &said["review"];
            assert_eq!((&of["evidence"], &of["unproven"]), (&1.into(), &2.into()));
            assert_eq!(of["claims"][0]["trial"], "two-copies");
            let shown = b.json(&["show", file, "-f", "json"], 0).await;
            holds("show", &shown);
            assert_eq!(&shown["review"], of);
            // the program run again: what became of the claims that stood, told with facts of the later run; and a first
            // answer that does not hold, asked about once more (51.0)
            let later = b.path("later.sonde");
            std::fs::copy(file, &later).unwrap();
            let answer = serde_json::json!({"claims": [
                {"title": "it writes twice", "requests": [write], "facts": [{"is": "failed", "request": write}]}],
                "before": [{"claim": 1, "now": "still", "why": "still no If-Match",
                            "facts": [{"is": "unconditional", "write": write}]}]});
            std::fs::write(b.path("answer.json"), answer.to_string()).unwrap();
            let later = later.to_str().unwrap();
            let args = [
                "review", later, "--since", file, "--with", with, "-f", "json",
            ];
            let said = b.json(&args, 0).await;
            holds("review", &said);
            let of = &said["review"];
            assert_eq!(of["again"], true, "{of}");
            assert_eq!(of["since"]["still"], 1, "{of}");
            // (the same file: nothing moved)
            let m = &of["since"]["measured"];
            assert!(m["now"]["requests"].as_u64() > Some(0), "{m}");
            assert_eq!(m["before"], m["now"], "{m}");
            assert_eq!(of["since"]["claims"][0]["by"], "agent", "{of}");
            // said to be gone, by a fact that is not so: not known, and why
            let answer = serde_json::json!({"claims": [], "before": [{"claim": 1, "now": "gone",
                "facts": [{"is": "failed", "request": write}]}]});
            std::fs::write(b.path("answer.json"), answer.to_string()).unwrap();
            let said = b.json(&args, 0).await;
            holds("review", &said);
            let c = &said["review"]["since"]["claims"][0];
            assert_eq!(c["now"], "unknown", "{c}");
            assert!(c["because"].is_string(), "{c}");
        }
        // a listing, the manifests it shows, and the files they name (47.0)
        let catalog = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../app/tests/fixtures/runs/20261028-063000-catalog.sonde");
        let file = b.path("catalog.sonde");
        std::fs::copy(catalog, &file).unwrap();
        let file = file.to_str().unwrap();
        holds("show", &b.json(&["show", file, "-f", "json"], 0).await);
        let args = ["show", file, "--by", "origin", "-f", "json"];
        let by = b.json(&args, 0).await;
        holds("show-by", &by);
        let steps = by["origins"]["steps"].as_array().unwrap();
        let how: Vec<_> = steps.iter().map(|s| s["how"].as_str().unwrap()).collect();
        assert_eq!(how, ["given", "listed", "named"]);
        assert_eq!(
            (&steps[2]["atOnce"], &steps[2]["could"]),
            (&1.into(), &16.into())
        );
        // one of its requests throttled twice, and sent again (46.0)
        let mut throttled = sonde_analysis::run::RunFile::open(Path::new(ways)).unwrap();
        let of = throttled.records.last().unwrap().clone();
        for (n, status) in [(1, 503), (2, 503), (3, 200)] {
            let mut r = of.clone();
            r.id += n;
            r.time += chrono::Duration::milliseconds(n as i64 * 200);
            r.status = Some(status);
            throttled.records.push(r);
        }
        let file = b.path("throttled.sonde");
        sonde_analysis::import::save(&throttled, &file).unwrap();
        let file = file.to_str().unwrap();
        for all in [&["--all"][..], &[]] {
            let args = [&["show", file, "-f", "json"], all].concat();
            let shown = b.json(&args, 0).await;
            holds("show", &shown);
            let r = &shown["why"]["retries"];
            assert_eq!((&r["calls"], &r["again"]), (&1.into(), &2.into()), "{r}");
        }
        let trend = b.json(&["runs", "trend", file, "-f", "json"], 0).await;
        assert!(trend["runs"][0]["retryMs"].is_number(), "{trend}");
        holds("runs-trend", &trend);
        for by in ["retry", "failure"] {
            let args = ["show", file, "--by", by, "-f", "json"];
            let by = b.json(&args, 0).await;
            holds("show-by", &by);
            if let Some(g) = by["aftermath"]["groups"].get(0) {
                assert_eq!((&g["became"], &g["attempts"]), (&"again".into(), &2.into()));
            }
        }
    }
    // a finding an engine's setting acts on: the setting, and where the
    // program's folder sets it (a SlateDB reader polling its manifest every
    // 100 ms, from the recording in analysis' fixtures)
    {
        let fixture = sonde_analysis::run::RunFile::open(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../analysis/tests/fixtures/slatedb.sonde"),
        )
        .unwrap();
        let list = fixture
            .records
            .iter()
            .find(|r| r.kind == "ListObjectsV2")
            .unwrap();
        let mut reader = sonde_analysis::run::RunFile {
            header: fixture.header.clone(),
            records: Vec::new(),
            logs: Vec::new(),
            vitals: Default::default(),
            afresh: false,
        };
        for i in 0..30u64 {
            let mut r = list.clone();
            r.id = i + 1;
            r.time += chrono::Duration::milliseconds(i as i64 * 100);
            reader.records.push(r);
        }
        let program = b.path("reader");
        std::fs::create_dir_all(&program).unwrap();
        std::fs::write(
            program.join("main.rs"),
            "// the reader\nlet o = DbReaderOptions { manifest_poll_interval: Duration::from_millis(100), ..Default::default() };\n",
        )
        .unwrap();
        reader.header.cwd = Some(program.to_string_lossy().into_owned());
        let file = b.path("reader.sonde");
        sonde_analysis::import::save(&reader, &file).unwrap();
        let shown = b
            .json(&["show", file.to_str().unwrap(), "-f", "json"], 0)
            .await;
        let listed = shown["diagnoses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["kind"] == "obs.listed")
            .unwrap_or_else(|| panic!("{}", shown["diagnoses"]));
        let s = &listed["members"][0]["fix"]["setting"];
        assert_eq!(s["key"], "manifest_poll_interval", "{listed}");
        assert_eq!(s["value"], "10s", "{listed}");
        assert_eq!(s["engine"], "SlateDB DbReader", "{listed}");
        assert_eq!(s["where"], "main.rs:2", "{listed}");
        holds("show", &shown);
    }
    // two days of one log: who changed, and where (56.0)
    {
        let line = |role: &str, i: usize, ms: usize| {
            format!(
                "79a5 lake [06/Feb/2031:{:02}:{:02}:38 +0000] 192.0.2.3 arn:aws:sts::1:assumed-role/{role}/i-{i} {i}E \
                 REST.GET.OBJECT {role}/a{i} \"GET /{role}/a{i} HTTP/1.1\" 200 - 4096 4096 {ms} 10 \"-\" \"boto3/1.34\" - x \
                 SigV4 ECDHE AuthHeader lake.s3.amazonaws.com TLSv1.3 - -\n",
                i / 60,
                i % 60
            )
        };
        let day = |slow: usize, gone: bool| {
            (0..120)
                .flat_map(|i| [("api", 20 * slow), ("etl", 20)].map(|(r, ms)| (r, i, ms)))
                .filter(|(r, _, _)| !gone || *r == "api")
                .map(|(r, i, ms)| line(r, i, ms))
                .collect::<String>()
        };
        let mut days = Vec::new();
        for (name, text) in [("one", day(1, false)), ("two", day(5, true))] {
            let (log, run) = (
                b.path(&format!("{name}.log")),
                b.path(&format!("{name}.sonde")),
            );
            std::fs::write(&log, text).unwrap();
            let run = run.to_str().unwrap().to_string();
            let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
                .args(["import", log.to_str().unwrap(), "-o", &run])
                .env("SONDE_CONFIG_DIR", b.path("config"))
                .env("SONDE_DATA_DIR", b.path("data"))
                .output()
                .await
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            days.push(run);
        }
        let since = b
            .json(&["show", &days[1], "--since", &days[0], "-f", "json"], 0)
            .await;
        let senders = since["since"]["change"]["senders"].as_array().unwrap();
        let said = senders
            .iter()
            .map(|s| (s["what"].as_str().unwrap(), s["place"].as_str().unwrap()));
        assert_eq!(
            said.collect::<Vec<_>>(),
            [("stopped", "lake/etl/"), ("slower", "lake/api/")],
            "{since}"
        );
        assert_eq!(since["limit"]["kind"], "unknown", "{since}");
        holds("show", &since);
    }
    // a key with what a terminal acts on (DEL, a mark that turns text's
    // direction): every output is still JSON, the key in it as it is (27.0
    // wrote `\x7f` and `\u{202e}`, which no JSON reader takes)
    {
        let mut planted = sonde_analysis::run::RunFile::open(&run).unwrap();
        for r in planted.records.iter_mut().filter(|r| r.key.is_some()) {
            r.key = Some(format!("{PLANTED}{}", r.id).into());
        }
        let file = b.path("data/runs/planted.sonde");
        sonde_analysis::import::save(&planted, &file).unwrap();
        let p = file.to_str().unwrap();
        let split = b.json(&["show", p, "--by", "key", "-f", "json"], 0).await;
        assert!(split.to_string().contains(PLANTED), "{split}");
        holds("show-by", &split);
        holds(
            "show",
            &b.json(&["show", p, "--all", "-f", "json"], 0).await,
        );
        holds(
            "check",
            &b.json(&["check", p, "--baseline", s, "-f", "json"], 0)
                .await,
        );
        let since = b.json(&["show", p, "--since", s, "-f", "json"], 0).await;
        assert!(since["since"]["change"].is_object(), "{}", since["since"]);
        holds("show", &since);
        holds("runs", &b.json(&["runs", "-f", "json"], 0).await);
    }
    for by in ["kind", "prefix", "size", "caller", "key"] {
        holds(
            "show-by",
            &b.json(&["show", s, "--by", by, "-f", "json"], 0).await,
        );
    }
    // the run's cost split: its requests, its bytes out (said, not counted, when
    // where they were read from is not known) and what it left stored
    let cost = &whole["cost"];
    assert!(cost["requests"].is_number(), "{cost}");
    assert!(
        ["charged", "free", "unknown"].contains(&cost["transfer"]["egress"].as_str().unwrap()),
        "{cost}"
    );
    assert!(cost["storage"]["perMonth"].is_number(), "{cost}");
    // a budget on the bytes out: its own row, in bytes
    let held = b
        .json(
            &[
                "check",
                s,
                "--config",
                &budget("max-transfer = \"1B\""),
                "-f",
                "json",
            ],
            1,
        )
        .await;
    assert_eq!(held["check"]["rows"][0]["what"], "transfer", "{held}");
    assert!(held["run"]["bytesOut"].as_u64().unwrap() > 1, "{held}");
    holds("check", &held);
    holds(
        "check",
        &b.json(
            &[
                "check",
                s,
                "--config",
                &budget("max-requests = 1"),
                "-f",
                "json",
            ],
            1,
        )
        .await,
    );
    holds(
        "check",
        &b.json(&["check", s, "--baseline", s, "-f", "json"], 0)
            .await,
    );
    // a finding kept on purpose, with why, in `show` and `check`
    {
        let kept = b.path("etl.sonde");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../analysis/tests/fixtures/etl-1-base.sonde"),
            &kept,
        )
        .unwrap();
        std::fs::write(
            b.path("sonde.toml"),
            "[program]\nname = \"etl\"\nruns = \"etl\"\n[check]\nmax-requests = 100000\n[check.findings]\n\"obs.serial\" = \"kept\"\n",
        )
        .unwrap();
        let k = kept.to_str().unwrap();
        let shown = b.json(&["show", k, "--all", "-f", "json"], 0).await;
        assert!(
            shown["diagnoses"].as_array().unwrap().iter().any(
                |d| d["expected"]["obs.serial|etl-bucket/run/out/small-{n}.bin|write|etl.py <module>"] == "kept"
            ),
            "{}",
            shown["diagnoses"]
        );
        // its requests one after another counted, not only said
        let at_once = shown["diagnoses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| {
                d["identities"].as_array().unwrap().iter().any(|i| {
                    i == "obs.serial|etl-bucket/run/out/small-{n}.bin|write|etl.py <module>"
                })
            })
            .map(|d| d["atOnce"].clone())
            .unwrap();
        assert_eq!(at_once["concurrency"], 8, "{at_once}");
        assert!(at_once["requests"].as_u64().unwrap() >= 10, "{at_once}");
        assert!(at_once["savesMs"].as_f64().unwrap() > 0.0, "{at_once}");
        holds("show", &shown);
        // each finding with why it is kept
        let whole = b.json(&["show", k, "--all", "-f", "json"], 0).await;
        assert!(
            whole["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["expected"] == "kept"),
            "{}",
            whole["findings"]
        );
        holds("show", &whole);
        let checked = b.json(&["check", k, "-f", "json"], 0).await;
        assert_eq!(checked["check"]["expected"][0]["expected"], "kept");
        holds("check", &checked);
        std::fs::remove_file(b.path("sonde.toml")).unwrap();
    }
    // `check --init -f json` writes JSON (27.0 wrote text), the run's
    // findings known by count and its own command; `check` then fails on a
    // finding it does not know
    {
        // (the tour ran elsewhere: its project is the one named). The tour's
        // own run is no program's (refused, 34.9.0): its job as one is
        let job = b.path("job.sonde");
        let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
            .current_dir(b.path("data/tour"))
            .env("SONDE_CONFIG_DIR", b.path("config"))
            .env("SONDE_DATA_DIR", b.path("data"))
            .args(["run", "--demo", "-o", job.to_str().unwrap(), "--"])
            .arg(env!("CARGO_BIN_EXE_sonde"))
            .args(["demo-job", "export.py"])
            .stdin(Stdio::null())
            .output()
            .await
            .unwrap();
        assert_eq!(o.status.code(), Some(0));
        let toml_path = b.path("sonde.toml");
        let config = toml_path.to_str().unwrap();
        let job = job.to_str().unwrap();
        let init = b
            .json(
                &["check", job, "--config", config, "--init", "-f", "json"],
                0,
            )
            .await;
        holds("check-init", &init);
        assert_eq!(init["runArgs"], "-e demo", "{init}");
        assert!(
            !init["command"].as_str().unwrap().contains("<your command>"),
            "{init}"
        );
        std::fs::remove_file(&toml_path).unwrap();
        // a run with findings (the etl fixture, on moto): known by count
        let etl = b.path("etl.sonde");
        let s = etl.to_str().unwrap();
        let init = b
            .json(&["check", s, "--config", config, "--init", "-f", "json"], 0)
            .await;
        holds("check-init", &init);
        // (38.0: max-errors said as it is written)
        assert!(init["maxErrors"].is_u64(), "{init}");
        // the store as the run was told it: no placeholder to fill in
        assert_eq!(init["runArgs"], "-e moto", "{init}");
        let known = init["findings"].as_object().unwrap();
        assert!(!known.is_empty(), "{init}");
        let toml = std::fs::read_to_string(b.path("sonde.toml")).unwrap();
        assert!(toml.contains("[check.findings]"), "{toml}");
        assert!(!toml.contains("tolerance"), "{toml}");
        let passed = b
            .json(&["check", s, "--config", config, "-f", "json"], 0)
            .await;
        holds("check", &passed);
        // one known with a smaller count, and one left out: grown and new
        let mut ids = known.keys();
        let (grown, gone) = (ids.next().unwrap().clone(), ids.next().cloned());
        let mut cut = toml.replace(
            &format!(
                "{} = {}",
                serde_json::to_string(&grown).unwrap(),
                known[&grown]
            ),
            &format!("{} = 0", serde_json::to_string(&grown).unwrap()),
        );
        if let Some(g) = &gone {
            cut = cut.replace(
                &format!("{} = {}\n", serde_json::to_string(g).unwrap(), known[g]),
                "",
            );
        }
        // one known with more than the run has: what the file may tighten
        let slack = toml.replace(
            &format!(
                "{} = {}",
                serde_json::to_string(&grown).unwrap(),
                known[&grown]
            ),
            &format!("{} = 99999", serde_json::to_string(&grown).unwrap()),
        );
        std::fs::write(b.path("sonde.toml"), slack).unwrap();
        let loose = b
            .json(&["check", s, "--config", config, "-f", "json"], 0)
            .await;
        assert_eq!(loose["check"]["loose"][0]["known"], 99999, "{loose}");
        holds("check", &loose);
        std::fs::write(b.path("sonde.toml"), cut).unwrap();
        let failed = b
            .json(&["check", s, "--config", config, "-f", "json"], 1)
            .await;
        holds("check", &failed);
        let gated = failed["check"]["findings"].as_array().unwrap();
        assert!(
            gated
                .iter()
                .any(|f| f["identity"] == grown.as_str() && f["known"] == 0),
            "{failed}"
        );
        if let Some(g) = gone {
            assert!(
                gated
                    .iter()
                    .any(|f| f["identity"] == g.as_str() && f.get("known").is_none()),
                "{failed}"
            );
        }
        std::fs::remove_file(b.path("sonde.toml")).unwrap();
        // no limit, no baseline: nothing to check, a code of its own that
        // names `--init` (38.0)
        let e = b
            .json(&["check", s, "--baseline", "none", "-f", "json"], 64)
            .await;
        assert_eq!(e["error"]["code"], "nothing-to-check", "{e}");
        assert!(
            e["error"]["hint"].as_str().unwrap().contains("--init"),
            "{e}"
        );
        holds("error", &e);
    }
    holds(
        "show",
        &b.json(&["show", s, "--since", s, "-f", "json"], 0).await,
    );
    // a run sonde was stopped in as it recorded it: said incomplete in its
    // record, `show` and `runs`, and compared with none (39.0)
    {
        let cut = b.path("data/runs/cut.sonde");
        let mut header = sonde_analysis::run::RunHeader::new(
            "adhoc",
            "http://127.0.0.1:9",
            "us-east-1",
            Some("python3 cut.py".into()),
        );
        header.incomplete = true;
        sonde_analysis::run::RunWriter::create(&cut, &header)
            .unwrap()
            .flush()
            .unwrap();
        // written two days ago: where locks are not kept (Windows) one
        // written today is taken for a run still being recorded
        std::fs::File::options()
            .write(true)
            .open(&cut)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400))
            .unwrap();
        let c = cut.to_str().unwrap();
        let shown = b.json(&["show", c, "-f", "json"], 0).await;
        assert_eq!(shown["run"]["incomplete"], true, "{}", shown["run"]);
        assert_eq!(shown["since"]["incomplete"], true, "{}", shown["since"]);
        holds("show", &shown);
        holds(
            "show-by",
            &b.json(&["show", c, "--by", "kind", "-f", "json"], 0).await,
        );
        // `check` says it as `show` does (39.0)
        let checked = b
            .json(&["check", c, "--baseline", s, "-f", "json"], 1)
            .await;
        assert_eq!(checked["run"]["incomplete"], true, "{}", checked["run"]);
        assert_eq!(checked["since"]["incomplete"], true, "{}", checked["since"]);
        holds("check", &checked);
    }
    holds("runs", &b.json(&["runs", "-f", "json"], 0).await);

    // a program's runs one after another (`job`, each a few reads): steady,
    // then twice the work, then under another command on another store
    let job = |n: i64, keys: u64, slower_ms: i64, command: &str, endpoint: &str| {
        let mut f = sonde_analysis::run::RunFile::open(&run).unwrap();
        let get = f
            .records
            .iter()
            .find(|r| r.kind == "GetObject")
            .unwrap()
            .clone();
        let created =
            chrono::Utc::now() - chrono::Duration::hours(30) + chrono::Duration::minutes(n);
        f.header.name = Some("job".into());
        f.header.command = Some(command.into());
        f.header.created = created;
        f.header.endpoint = endpoint.into();
        // where it ran, its project says how often a month
        let project = b.path("job");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join("sonde.toml"),
            "[program]\nruns-per-month = 200\n",
        )
        .unwrap();
        f.header.cwd = Some(project.to_string_lossy().into_owned());
        f.header.git = Some(sonde_analysis::run::GitStamp {
            commit: format!("{n:040x}"),
            branch: Some("main".into()),
            dirty: false,
        });
        f.logs.clear();
        f.records = (0..keys)
            .map(|i| {
                let mut r = get.clone();
                r.id = i + 1;
                r.key = Some(format!("in/part-{i}.json").into());
                let last = if i + 1 == keys { slower_ms } else { 0 };
                r.time = created + chrono::Duration::milliseconds(i as i64 * 100 + last);
                r
            })
            .collect();
        let file = b.path(&format!("data/runs/job-{n}.sonde"));
        sonde_analysis::import::save(&f, &file).unwrap();
        file.to_string_lossy().into_owned()
    };
    {
        let endpoint = sonde_analysis::run::RunFile::open(&run)
            .unwrap()
            .header
            .endpoint;
        let steady: Vec<String> = [0, 100, 0, 50]
            .iter()
            .enumerate()
            .map(|(i, slower)| job(i as i64 + 1, 12, *slower, "job", &endpoint))
            .collect();
        let mut last = Value::Null;
        for j in &steady {
            last = b.json(&["show", j, "--all", "-f", "json"], 0).await;
            holds("show", &last);
        }
        assert_eq!(last["month"]["from"], "runs", "{}", last["month"]);
        // the fourth moved by less than the three before it vary
        let change = &last["since"]["change"];
        assert!(change["noiseMs"].is_number(), "{}", last["since"]);
        // read from the three runs before it (38.0)
        assert_eq!(change["noiseRuns"], 3, "{change}");
        assert_eq!(change["withinNoise"], true, "{change}");
        assert!(change.get("againMs").is_none(), "{change}");
        // run again to confirm its time (`run --verdict`, 43.0)
        sonde_analysis::index::set(
            std::path::Path::new(&steady[3]),
            sonde_analysis::index::Change::Again(900.0),
        );
        let again = b.json(&["show", &steady[3], "-f", "json"], 0).await;
        holds("show", &again);
        assert_eq!(again["since"]["change"]["againMs"], 900.0);
        // more than half as many objects again: the workload's doing, and
        // more requests since that run (`runs trend`, 44.0); of the last run,
        // some of them read what was read, and one was refused
        let more = job(5, 30, 0, "job", &endpoint);
        {
            let path = std::path::Path::new(&more);
            let mut f = sonde_analysis::run::RunFile::open(path).unwrap();
            for i in 20..28 {
                f.records[i].key = f.records[i - 20].key.clone();
            }
            let last = f.records.last_mut().unwrap();
            last.status = Some(403);
            last.rare_mut().error_body = Some("sonde refused it: read-only".into());
            last.lists_mut()
                .response_headers
                .push(reqlog::Header::new("x-sonde-policy", "read-only"));
            sonde_analysis::import::save(&f, path).unwrap();
            let trend = b.json(&["runs", "trend", &more, "-f", "json"], 0).await;
            holds("runs-trend", &trend);
            assert_eq!(trend["runs"].as_array().unwrap().len(), 5, "{trend}");
            let worse = &trend["trends"][0];
            assert_eq!(worse["figure"], "count", "{trend}");
            assert_eq!(
                (&worse["worse"]["run"], &worse["worse"]["from"]),
                (&4.into(), &12.0.into()),
                "{trend}"
            );
            let text = worse["text"].as_str().unwrap();
            assert!(text.contains("12 → 30"), "{trend}");
        }
        let shown = b.json(&["show", &more, "-f", "json"], 0).await;
        assert!(
            shown["since"]["change"]["workloadChanged"].is_string(),
            "{}",
            shown["since"]
        );
        holds("show", &shown);
        // another command, another store
        let other = job(6, 30, 0, "job --limit 20", "elsewhere");
        let shown = b.json(&["show", &other, "-f", "json"], 0).await;
        let change = &shown["since"]["change"];
        assert!(change["commandChanged"].is_string(), "{}", shown["since"]);
        holds("show", &shown);
        let since = b
            .json(&["show", &other, "--since", &steady[0], "-f", "json"], 0)
            .await;
        let change = &since["since"]["change"];
        assert_eq!(change["endpoints"][1], "elsewhere", "{change}");
        holds("show", &since);
        // the run before is named by its absolute path, as `run --since` takes it (37.0)
        let previous = shown["since"]["previous"].as_str().unwrap_or_default();
        assert!(
            std::path::Path::new(previous).is_absolute(),
            "{}",
            shown["since"]
        );
        // a newer SDK that sends a checksum unasked, to a store not AWS's:
        // said, with the setting that sends one only where it is needed
        let newer = job(7, 30, 0, "job --limit 20", "elsewhere");
        let mut f = sonde_analysis::run::RunFile::open(std::path::Path::new(&newer)).unwrap();
        f.header.url = "http://127.0.0.1:9000".into();
        for r in &mut f.records {
            let l = r.lists_mut();
            l.request_headers
                .retain(|h| !h.name.eq_ignore_ascii_case("user-agent"));
            l.request_headers.push(reqlog::Header::new(
                "user-agent",
                "Boto3/1.36.0 md/Botocore#1.36.0 Python/3.12 m/U,Z,b",
            ));
        }
        sonde_analysis::import::save(&f, std::path::Path::new(&newer)).unwrap();
        let shown = b.json(&["show", &newer, "-f", "json"], 0).await;
        let sdk = &shown["since"]["change"]["sdkChanged"];
        assert_eq!(
            sdk["sends"][0], "x-amz-checksum-crc32",
            "{}",
            shown["since"]
        );
        assert!(
            sdk["fix"]
                .as_str()
                .is_some_and(|f| f.contains("AWS_REQUEST_CHECKSUM_CALCULATION=when_required")),
            "{sdk}"
        );
        holds("show", &shown);
        // and against a baseline, as a check says it
        let checked = b
            .json(
                &["check", &newer, "--baseline", &steady[0], "-f", "json"],
                1,
            )
            .await;
        assert!(
            checked["since"]["change"]["sdkChanged"]["fix"].is_string(),
            "{}",
            checked["since"]
        );
        holds("check", &checked);
        // a folder whose index cannot be written: the run is shown, and why
        // its program's findings were not kept
        let locked = b.path("locked");
        std::fs::create_dir_all(locked.join(".index.jsonl")).unwrap();
        std::fs::copy(&steady[3], locked.join("job.sonde")).unwrap();
        let shown = b
            .json(
                &[
                    "show",
                    locked.join("job.sonde").to_str().unwrap(),
                    "-f",
                    "json",
                ],
                0,
            )
            .await;
        assert!(shown["since"]["unsaved"].is_string(), "{}", shown["since"]);
        holds("show", &shown);
        // past its baseline since the fifth run: the commits on either side.
        // Of its own store's runs: the sixth and seventh ran on another, and
        // are no step of this one's (41.0: the sixth was "over since")
        let again = job(8, 30, 0, "job", &endpoint);
        let past = b
            .json(
                &["check", &again, "--baseline", &steady[0], "-f", "json"],
                1,
            )
            .await;
        assert!(
            past["pastSince"]["firstPast"]
                .as_str()
                .is_some_and(|f| f.ends_with("job-5.sonde")),
            "{}",
            past["pastSince"]
        );
        let elsewhere = b
            .json(
                &["check", &other, "--baseline", &steady[0], "-f", "json"],
                1,
            )
            .await;
        assert_eq!(
            elsewhere["pastSince"]["runsAgo"], 0,
            "{}",
            elsewhere["pastSince"]
        );
        assert_eq!(past["pastSince"]["runsAgo"], 1, "{}", past["pastSince"]);
        assert!(
            past["pastSince"]["lastWithinCommit"]["commit"].is_string(),
            "{}",
            past["pastSince"]
        );
        // its baseline compared as `show` compares two runs: one verdict
        // (the budget fails it, not the comparison; 37.0: its command
        // changed, `--limit 20`, so unclear, as `run --verdict` says it)
        assert_eq!(
            elsewhere["since"]["verdict"], "unclear",
            "{}",
            elsewhere["since"]
        );
        assert!(elsewhere["since"]["change"]["commandChanged"].is_string());
        assert_eq!(elsewhere["passed"], false);
        holds("check", &elsewhere);
        holds("check", &past);
    }
    // a run whose program failed: not compared, and the check says its exit
    {
        let failed = b.path("failed.sonde");
        let f = failed.to_str().unwrap();
        let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
            .current_dir(b.dir.path())
            .env("SONDE_CONFIG_DIR", b.path("config"))
            .env("SONDE_DATA_DIR", b.path("data"))
            .args(["run", "--demo", "--name", "tour", "-o", f, "--"])
            .args(["sh", "-c", "exit 3"])
            .stdin(Stdio::null())
            .output()
            .await
            .unwrap();
        assert_eq!(o.status.code(), Some(3));
        let shown = b.json(&["show", f, "-f", "json"], 0).await;
        assert_eq!(shown["since"]["failed"], 3, "{}", shown["since"]);
        assert_eq!(shown["run"]["exitCode"], 3, "{}", shown["run"]);
        holds("show", &shown);
        let since = b.json(&["show", f, "--since", s, "-f", "json"], 0).await;
        assert_eq!(since["since"]["change"]["failed"], 3, "{}", since["since"]);
        holds("show", &since);
        let checked = b
            .json(
                &[
                    "check",
                    f,
                    "--config",
                    &budget("max-requests = 100000"),
                    "-f",
                    "json",
                ],
                1,
            )
            .await;
        assert_eq!(checked["programExit"], 3, "{checked}");
        holds("check", &checked);
        // a baseline asked for where none is set: said, and the budget checked
        let none = b
            .json(
                &[
                    "check",
                    s,
                    "--baseline",
                    "auto",
                    "--config",
                    &budget("max-requests = 100000"),
                    "-f",
                    "json",
                ],
                0,
            )
            .await;
        assert!(none["noBaseline"].is_string(), "{none}");
        holds("check", &none);
    }
    // the etl job run by run (fixtures recorded on moto): findings fixed,
    // less and more between two runs, each as it read before
    {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../analysis/tests/fixtures");
        std::fs::create_dir_all(b.path("etl")).unwrap();
        let etl: Vec<String> = [
            "etl-1-base",
            "etl-2-again",
            "etl-3-no-head",
            "etl-4-no-small",
            "etl-5-undone",
        ]
        .iter()
        .map(|n| {
            let file = b.path(&format!("etl/{n}.sonde"));
            std::fs::copy(fixtures.join(format!("{n}.sonde")), &file).unwrap();
            file.to_string_lossy().into_owned()
        })
        .collect();
        let mut was = false;
        // (and the last against the first, back: its loops' counts moved,
        // each said as it read before)
        let back = [etl[4].clone(), etl[0].clone()];
        for pair in etl.windows(2).chain(std::iter::once(&back[..])) {
            let since = b
                .json(&["show", &pair[1], "--since", &pair[0], "-f", "json"], 0)
                .await;
            was |= since["since"]["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["was"]["text"].is_string());
            holds("show", &since);
            holds(
                "check",
                // (within its baseline or past it, as the fixture is)
                &b.json_of(
                    &["check", &pair[1], "--baseline", &pair[0], "-f", "json"],
                    &[0, 1],
                )
                .await,
            );
            holds(
                "show",
                &b.json(&["show", &pair[1], "--all", "-f", "json"], 0).await,
            );
        }
        assert!(was, "a finding that reads otherwise than before");
        // `--init` of a run over the baseline its program has (the base
        // run, with the HEADs the later one left out): `overBaseline`
        let set = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
            .current_dir(b.path(""))
            .env("SONDE_CONFIG_DIR", b.path("config"))
            .env("SONDE_DATA_DIR", b.path("data"))
            .args(["check", &etl[2], "--set-baseline"])
            .output()
            .await
            .unwrap();
        assert_eq!(set.status.code(), Some(0));
        let toml = b.path("etl/sonde.toml");
        let over = b
            .json(
                &[
                    "check",
                    &etl[0],
                    "--init",
                    "--config",
                    toml.to_str().unwrap(),
                    "-f",
                    "json",
                ],
                0,
            )
            .await;
        assert!(over["overBaseline"].is_array(), "{over}");
        holds("check-init", &over);
        std::fs::remove_file(&toml).unwrap();
        // what each engine's and SDK's recording shows of the plan
        for n in [
            "delta",
            "iceberg",
            "lance",
            "slatedb",
            "sdk-java",
            "sdk-python",
        ] {
            let file = b.path(&format!("etl/{n}.sonde"));
            std::fs::copy(fixtures.join(format!("{n}.sonde")), &file).unwrap();
            let f = file.to_str().unwrap();
            holds("show", &b.json(&["show", f, "-f", "json"], 0).await);
            holds(
                "show",
                &b.json(&["show", f, "--all", "-f", "json"], 0).await,
            );
            holds(
                "show-by",
                &b.json(&["show", f, "--by", "caller", "-f", "json"], 0)
                    .await,
            );
        }
        // a run that failed against a baseline: its exit, in the change
        let failed = b.path("failed.sonde");
        let past = b
            .json_of(
                &[
                    "check",
                    failed.to_str().unwrap(),
                    "--baseline",
                    s,
                    "-f",
                    "json",
                ],
                &[0, 1],
            )
            .await;
        assert_eq!(past["since"]["change"]["failed"], 3, "{}", past["since"]);
        assert_eq!(past["since"]["verdict"], "unclear", "{}", past["since"]);
        holds("check", &past);
    }
    // the same megabyte of three objects read a dozen times each, one
    // request after another: the bytes reading each once saves, and the
    // requests one after another said with the finding that owns them
    {
        let mut f = sonde_analysis::run::RunFile::open(&run).unwrap();
        let get = f
            .records
            .iter()
            .find(|r| r.kind == "GetObject")
            .unwrap()
            .clone();
        f.header.name = Some("again".into());
        f.header.command = Some("again".into());
        f.header.cwd = None;
        f.logs.clear();
        f.records = (0..36u64)
            .map(|i| {
                let mut v = serde_json::to_value(&get).unwrap();
                v["id"] = (i + 1).into();
                v["key"] = format!("in/part-{}.parquet", i % 3).into();
                v["responseBytes"] = (1024 * 1024).into();
                v["status"] = 206.into();
                v["requestHeaders"]
                    .as_array_mut()
                    .unwrap()
                    .push(serde_json::json!({ "name": "range", "value": "bytes=0-1048575" }));
                let mut r: reqlog::Record = serde_json::from_value(v).unwrap();
                r.time = f.header.created + chrono::Duration::milliseconds(i as i64 * 100);
                r
            })
            .collect();
        let file = b.path("again.sonde");
        sonde_analysis::import::save(&f, &file).unwrap();
        let a = file.to_str().unwrap();
        holds("show", &b.json(&["show", a, "-f", "json"], 0).await);
        holds(
            "show",
            &b.json(&["show", a, "--all", "-f", "json"], 0).await,
        );
    }
    // a read written back: a fault `check --init` never takes as known
    {
        let mut f = sonde_analysis::run::RunFile::open(&run).unwrap();
        let get = f
            .records
            .iter()
            .find(|r| r.kind == "GetObject")
            .unwrap()
            .clone();
        let mut put = f
            .records
            .iter()
            .find(|r| r.kind == "PutObject")
            .unwrap()
            .clone();
        put.key = get.key.clone();
        put.bucket = get.bucket.clone();
        f.header.name = Some("rmw".into());
        f.header.command = Some("rmw".into());
        f.logs.clear();
        f.records = (0..6u64)
            .map(|i| {
                let mut r = if i % 2 == 0 { get.clone() } else { put.clone() };
                r.id = i + 1;
                r.time = f.header.created + chrono::Duration::milliseconds(i as i64 * 50);
                // a second writer of it (another SDK): a lost update, not a note
                if i == 5 {
                    let hs = &mut r.lists_mut().request_headers;
                    hs.retain(|h| !h.name.eq_ignore_ascii_case("user-agent"));
                    hs.push(reqlog::Header::new("user-agent", "aws-sdk-java/2.21"));
                }
                r
            })
            .collect();
        let file = b.path("rmw.sonde");
        sonde_analysis::import::save(&f, &file).unwrap();
        let toml = b.path("rmw.toml");
        let init = b
            .json(
                &[
                    "check",
                    file.to_str().unwrap(),
                    "--config",
                    toml.to_str().unwrap(),
                    "--init",
                    "-f",
                    "json",
                ],
                0,
            )
            .await;
        assert!(init["notKnown"][0].is_string(), "{init}");
        holds("check-init", &init);
    }

    // replaying it on the small store (what the run read is written there
    // first: nothing differs)
    let replayed = b.path("replay.sonde");
    let r = replayed.to_str().unwrap();
    holds(
        "replay",
        &b.json(
            &[
                "replay",
                s,
                "-e",
                "a",
                "--bucket",
                "demo=data",
                "--yes",
                "-o",
                r,
                "-f",
                "json",
            ],
            0,
        )
        .await,
    );
    holds(
        "replay-stores",
        &b.json(
            &[
                "replay",
                s,
                "-e",
                "a",
                "-e",
                "b",
                "--bucket",
                "demo=data",
                "--yes",
                "-f",
                "json",
            ],
            0,
        )
        .await,
    );

    // a dry run: its plan, on stdout too (41.0: nothing)
    let plan = b
        .json(
            &[
                "replay",
                s,
                "-e",
                "a",
                "-e",
                "b",
                "--bucket",
                "demo=data",
                "-f",
                "json",
            ],
            4,
        )
        .await;
    assert_eq!(plan["endpoints"], serde_json::json!(["a", "b"]), "{plan}");
    holds("replay-plan", &plan);
    holds(
        "replay-plan",
        &b.json(
            &[
                "replay",
                s,
                "-e",
                "a",
                "--bucket",
                "demo=data",
                "-f",
                "json",
            ],
            4,
        )
        .await,
    );
    // a store that refuses the replay: named with its error beside the one
    // that answered, and the replay a failure (41.0: left out of the JSON)
    let one_failed = b
        .json(
            &[
                "replay",
                s,
                "-e",
                "a",
                "-e",
                "x",
                "--bucket",
                "demo=data",
                "--yes",
                "-f",
                "json",
            ],
            70,
        )
        .await;
    let stores = one_failed["stores"].as_array().unwrap();
    assert_eq!(stores.len(), 2, "{one_failed}");
    assert!(stores[0]["error"].is_null(), "{one_failed}");
    assert_eq!(stores[1]["endpoint"], "x", "{one_failed}");
    assert_eq!(stores[1]["error"]["code"], "failed", "{one_failed}");
    assert!(stores[1]["comparison"].is_null(), "{one_failed}");
    holds("replay-stores", &one_failed);

    // a read the program's store failed and this one answers: an answer
    // that differs; and a create only if the key is not there
    // (`If-None-Match: *`): what the program relies on, probed on the store
    {
        let mut cond = sonde_analysis::run::RunFile::open(&run).unwrap();
        for r in cond.records.iter_mut().filter(|r| r.kind == "PutObject") {
            let mut v = serde_json::to_value(&*r).unwrap();
            // (sent in signed chunks, with a header a replay leaves out)
            let headers = v["requestHeaders"].as_array_mut().unwrap();
            headers.retain(|h| {
                let name = h["name"].as_str().unwrap();
                !name.eq_ignore_ascii_case("x-amz-content-sha256")
            });
            for (name, value) in [
                ("if-none-match", "*"),
                ("x-amz-content-sha256", "STREAMING-AWS4-HMAC-SHA256-PAYLOAD"),
                ("x-sonde-chunk", "8192"),
                ("x-sonde-sent", "UNSIGNED-PAYLOAD"),
                ("x-amz-acl", "private"),
            ] {
                headers.push(serde_json::json!({ "name": name, "value": value }));
            }
            v["status"] = 412.into();
            v["errorBody"] = "<Error><Code>PreconditionFailed</Code><Message>At least one of the pre-conditions you specified did not hold</Message></Error>".into();
            *r = serde_json::from_value(v).unwrap();
        }
        let read = cond
            .records
            .iter_mut()
            .find(|r| r.kind == "GetObject")
            .unwrap();
        let mut v = serde_json::to_value(&*read).unwrap();
        v["status"] = 500.into();
        v["errorBody"] =
            "<Error><Code>InternalError</Code><Message>We encountered an internal error</Message></Error>"
                .into();
        *read = serde_json::from_value(v).unwrap();
        let file = b.path("cond.sonde");
        sonde_analysis::import::save(&cond, &file).unwrap();
        let c = file.to_str().unwrap();
        let one = b
            .json(
                &[
                    "replay",
                    c,
                    "-e",
                    "a",
                    "--bucket",
                    "demo=data",
                    "--yes",
                    "-f",
                    "json",
                ],
                2,
            )
            .await;
        assert_eq!(
            one["comparison"]["differences"][0]["kind"], "GetObject",
            "{}",
            one["comparison"]
        );
        assert_eq!(
            one["relies"][0]["probe"], "cond.put-if-none-match",
            "{}",
            one["relies"]
        );
        // sent there as the program sends it, signed chunk by chunk, where
        // the recording's store had it unsigned (45.0: whole, and not said)
        let framed = &one["tried"]["framing"][0];
        assert_eq!(framed["replayed"], "signedChunks", "{framed}");
        assert_eq!(framed["recorded"], "unsigned", "{framed}");
        assert_eq!(framed["asProgram"], true, "{framed}");
        assert_eq!(one["fit"]["fit"], "caveats", "{}", one["fit"]);
        holds("replay", &one);
        let two = b
            .json(
                &[
                    "replay",
                    c,
                    "-e",
                    "a",
                    "-e",
                    "b",
                    "--bucket",
                    "demo=data",
                    "--yes",
                    "-f",
                    "json",
                ],
                2,
            )
            .await;
        holds("replay-stores", &two);
    }

    // the store itself
    holds(
        "endpoints-list",
        &b.json(&["endpoints", "list", "-f", "json"], 0).await,
    );
    holds(
        "endpoints-test",
        &b.json(&["endpoints", "test", "a", "-f", "json"], 0).await,
    );
    holds(
        "bucket-size",
        &b.json(
            &["bucket", "size", "-e", "a", "-b", "data", "-f", "json"],
            0,
        )
        .await,
    );
    holds(
        "bucket-uploads",
        &b.json(
            &["bucket", "uploads", "-e", "a", "-b", "data", "-f", "json"],
            4,
        )
        .await,
    );
    // a bucket with versions, delete markers and uploads; then with an
    // abort rule of sonde's own (its dry run, then --yes)
    holds(
        "bucket-size",
        &b.json(
            &["bucket", "size", "-e", "d", "-b", "demo", "-f", "json"],
            0,
        )
        .await,
    );
    for (args, code) in [
        (
            &["bucket", "lifecycle", "-e", "d", "-b", "demo", "-p", "tmp/"][..],
            4,
        ),
        (
            &[
                "bucket",
                "lifecycle",
                "-e",
                "d",
                "-b",
                "demo",
                "-p",
                "tmp/",
                "--yes",
            ],
            0,
        ),
    ] {
        let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
            .env("SONDE_CONFIG_DIR", b.path("config"))
            .env("SONDE_DATA_DIR", b.path("data"))
            .args(args)
            .output()
            .await
            .unwrap();
        assert_eq!(o.status.code(), Some(code), "{args:?}");
    }
    let uploads = b
        .json(
            &["bucket", "uploads", "-e", "d", "-b", "demo", "-f", "json"],
            4,
        )
        .await;
    assert_eq!(uploads["lifecycle"]["rules"][0]["days"], 7, "{uploads}");
    holds("bucket-uploads", &uploads);
    // a store that refuses: the error, whole
    let refused = b.json(&["endpoints", "test", "x", "-f", "json"], 70).await;
    assert_eq!(refused["error"]["code"], "AccessDenied", "{refused}");
    // what failed, for its next step; who the keys are is not asked then
    // (39.0): AccessDenied is keys taken and this request refused, not keys
    // refused (a user allowed one bucket)
    assert_eq!(refused["failure"], "other", "{refused}");
    assert!(refused["identityNote"].is_null(), "{refused}");
    holds("endpoints-test", &refused);
    let unread = b
        .json(
            &["bucket", "uploads", "-e", "x", "-b", "b", "-f", "json"],
            4,
        )
        .await;
    assert_eq!(unread["lifecycle"]["status"], "unknown", "{unread}");
    holds("bucket-uploads", &unread);
    // and its versions not listed: the objects counted, the rest not known
    let listed = b
        .json(&["bucket", "size", "-e", "x", "-b", "b", "-f", "json"], 0)
        .await;
    assert!(listed["versionsUnknown"].is_string(), "{listed}");
    // its one object small in Intelligent-Tiering: never tiered, said
    assert_eq!(listed["tieringSmall"], 1, "{listed}");
    holds("bucket-size", &listed);
    let probed = b
        .json(
            &["endpoints", "test", "a", "--probes", "data", "-f", "json"],
            // (the small store breaks a guarantee or two)
            1,
        )
        .await;
    holds("endpoints-probes", &probed);
    // a run with a line in its middle that is no record: listed as one that
    // does not read (made last: nothing above takes it for the newest run)
    {
        let whole = sonde_analysis::run::RunFile::open(&run).unwrap();
        let header = serde_json::to_string(&whole.header).unwrap();
        let records: Vec<String> = whole
            .records
            .iter()
            .map(|r| serde_json::to_string(r).unwrap())
            .collect();
        std::fs::write(
            b.path("data/runs/broken.sonde"),
            format!("{header}\n{{\"id\": \"x\"}}\n{}\n", records.join("\n")),
        )
        .unwrap();
        let listed = b.json(&["runs", "-f", "json"], 0).await;
        assert!(
            listed
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["unreadable"].is_string()),
            "{listed}"
        );
        holds("runs", &listed);
    }
    // a command asked for JSON that fails: its error as JSON on stdout, with
    // the exit code it has without (36.0)
    std::fs::write(b.path("notes.sonde"), "not a run\n").unwrap();
    for (args, code, slug) in [
        (
            &["show", "-f", "json", "--no-such-flag"][..],
            64,
            "bad-flag",
        ),
        (
            &["show", "nowhere.sonde", "-f", "json"][..],
            64,
            "no-such-run",
        ),
        (
            &["show", "notes.sonde", "--format=json"][..],
            65,
            "not-a-run",
        ),
        (&["check", "nowhere.sonde", "-fjson"][..], 64, "no-such-run"),
        (
            &["endpoints", "test", "nope", "-f", "json"][..],
            64,
            "no-such-endpoint",
        ),
    ] {
        let e = b.json(args, code).await;
        assert_eq!(e["error"]["code"], slug, "{args:?}: {e}");
        holds("error", &e);
    }
    strictly(CHECKED);
}

/// The checker says what is wrong, and refuses a keyword it does not check.
#[test]
fn the_checker_finds_what_does_not_hold() {
    let s = serde_json::json!({
        "type": "object",
        "properties": { "a": { "type": "integer" }, "b": { "$ref": "#/$defs/pair" } },
        "required": ["a"],
        "$defs": { "pair": { "type": "array", "prefixItems": [{ "enum": ["x"] }], "items": false } }
    });
    let errs = |v: Value| {
        let mut e = Seen::default();
        check(&s, &s, &v, "$", "", &mut e);
        e.errors
    };
    assert!(errs(serde_json::json!({ "a": 1, "b": ["x"], "c": 0 })).is_empty());
    assert_eq!(errs(serde_json::json!({})), ["$: no a"]);
    assert_eq!(errs(serde_json::json!({ "a": 1.5 })).len(), 1);
    assert_eq!(errs(serde_json::json!({ "a": 1, "b": ["y"] })).len(), 1);
    assert_eq!(errs(serde_json::json!({ "a": 1, "b": ["x", 2] })).len(), 1);
    let loose = serde_json::json!({ "minimum": 1 });
    let mut e = Seen::default();
    check(&loose, &loose, &serde_json::json!(2), "$", "", &mut e);
    assert!(e.errors[0].contains("minimum"), "{:?}", e.errors);
}

/// The schemas, each checked against real outputs above.
const CHECKED: &[&str] = &[
    "show",
    "show-by",
    "review",
    "check",
    "check-init",
    "runs",
    "runs-trend",
    "replay",
    "replay-stores",
    "replay-plan",
    "endpoints-list",
    "endpoints-test",
    "endpoints-probes",
    "bucket-size",
    "bucket-uploads",
    "error",
];

/// The strict reading: a property an output holds and its schema does not
/// name, one a schema names that no output held, a map said to be one, and
/// a list of the unexercised that says what is so.
#[test]
fn the_strict_reading_names_what_is_undocumented_and_what_is_unexercised() {
    let s = serde_json::json!({
        "type": "object",
        "properties": {
            "run": { "$ref": "#/$defs/run" },
            "rows": { "type": "array", "items": { "type": "object", "properties": {
                "n": { "type": "integer" }, "never": { "type": "string" } } } },
            "args": { "type": "object", "additionalProperties": { "type": "string" } },
            "either": { "anyOf": [
                { "type": "null" },
                { "type": "object", "properties": { "a": { "type": "integer" } } }
            ] }
        },
        "$defs": { "run": { "type": "object", "properties": { "name": { "type": "string" } } } }
    });
    let doc = serde_json::json!({
        "run": { "name": "etl", "cwd": "/x" },
        "rows": [{ "n": 1 }, { "n": 2, "extra": true }],
        "args": { "anything": "goes" },
        "either": { "a": 1, "b": 2 },
        "new": 1
    });
    let mut seen = Seen::default();
    check(&s, &s, &doc, "$", "", &mut seen);
    // as the schema is written it holds: the published schemas stay open
    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
    let found = strict_findings("t", &s, &seen, &[]);
    assert_eq!(
        found,
        [
            "t: undocumented property `b` of $.either (first seen at $.either.b): describe it in docs/schemas/t.schema.json",
            "t: undocumented property `new` of $ (first seen at $.new): describe it in docs/schemas/t.schema.json",
            "t: undocumented property `extra` of $.rows[] (first seen at $.rows[1].extra): describe it in docs/schemas/t.schema.json",
            "t: undocumented property `cwd` of $.run (first seen at $.run.cwd): describe it in docs/schemas/t.schema.json",
            "t: unexercised property `never` (docs/schemas/t.schema.json#/properties/rows/items/properties/never): no output in crates/sonde-cli/tests/schemas.rs holds it; make one that does, or list it in UNEXERCISED with why",
        ]
    );
    // listed with why, it is let be; a list that says what is not so is not
    let listed = [(
        "t",
        "/properties/rows/items/properties/never",
        "no such row here",
    )];
    assert_eq!(strict_findings("t", &s, &seen, &listed).len(), 4);
    let stale = [
        (
            "t",
            "/properties/rows/items/properties/n",
            "held all the same",
        ),
        ("t", "/properties/gone", "no such property"),
        (
            "t",
            "/properties/rows/items/properties/never",
            "no such row here",
        ),
    ];
    let found = strict_findings("t", &s, &seen, &stale);
    assert!(found[4].contains("which an output now holds"), "{found:?}");
    assert!(found[5].contains("does not name"), "{found:?}");
    // a node that says an object two ways is not read
    let mixed = serde_json::json!({ "$ref": "#/$defs/x", "properties": {}, "$defs": { "x": {} } });
    let mut seen = Seen::default();
    check(&mixed, &mixed, &serde_json::json!({}), "$", "", &mut seen);
    assert!(seen.errors[0].contains("mixes"), "{:?}", seen.errors);
}

/// The times in the JSON are the store's (53.0): what a request waited for its
/// program is beside them, and in what was in flight. A failure's time is all
/// its own, in its kind's row as in the run's.
#[test]
fn a_kinds_times_are_the_stores_and_a_failures_are_whole() {
    let dir = tempfile::tempdir().unwrap();
    let line = |id: u32, at: &str, kind: &str, query: Value, status: u16| {
        serde_json::json!({
            "id": id, "time": format!("2026-12-01T10:00:{at}Z"), "endpoint": "demo", "kind": kind,
            "method": "PUT", "url": format!("http://127.0.0.1:1/b/k{id}"), "bucket": "b",
            "key": format!("k{id}"), "query": query, "status": status, "latencyMs": 1000.0,
            "retries": 0, "requestId": format!("R{id}"), "requestHeaders": [],
            "responseHeaders": [], "requestBytes": 1000, "responseBytes": 0,
            "firstByteMs": 1000.0, "sendingMs": 900.0,
        })
    };
    let head = serde_json::json!({
        "format": "sonde-run", "version": 3, "created": "2026-12-01T10:00:00Z",
        "endpoint": "demo", "url": "http://127.0.0.1:1/", "region": "us-east-1",
        "command": "python up.py",
    });
    let part = serde_json::json!([["partNumber", "1"], ["uploadId", "u"]]);
    let rows = [
        head,
        line(1, "01", "UploadPart", part, 200),
        line(2, "03", "PutObject", serde_json::json!([]), 503),
    ];
    let run = dir.path().join("up.sonde");
    let text: String = rows.iter().map(|r| format!("{r}\n")).collect();
    std::fs::write(&run, text).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["show", "--all", "-f", "json"])
        .arg(&run)
        .env("SONDE_DATA_DIR", dir.path().join("data"))
        .env("SONDE_CONFIG_DIR", dir.path().join("config"))
        .output()
        .unwrap();
    let doc: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    holds("show", &doc);
    let w = &doc["waiting"];
    let is = |v: &Value, ms: f64| (v.as_f64().unwrap() - ms).abs() < 0.5;
    let kind = |k: &str| {
        let rows = w["byKind"].as_array().unwrap();
        rows.iter().find(|g| g["kind"] == k).unwrap()
    };
    // a second each in flight; of the part's, a tenth at the store
    assert!(is(&w["inFlightMs"], 2000.0), "{w:#}");
    assert!(is(&w["waitingMs"], 1100.0), "{w:#}");
    for (k, store, program) in [("UploadPart", 100.0, 900.0), ("PutObject", 1000.0, 0.0)] {
        let g = kind(k);
        for at in ["waitingMs", "waitedMs", "p50Ms"] {
            assert!(is(&g[at], store), "{k} {at}: {g:#}");
        }
        assert!(is(&g["programMs"], program), "{k}: {g:#}");
    }
}

/// Every schema is one the test above reads, and each says what it is of.
#[test]
fn every_schema_is_checked_and_documented() {
    let checked = CHECKED;
    let mut found: Vec<String> = std::fs::read_dir(schemas_dir())
        .unwrap()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".schema.json")
                .map(String::from)
        })
        .collect();
    found.sort();
    let mut want: Vec<String> = checked.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(found, want);
    for name in checked {
        let s = schema(name);
        assert!(
            s["title"].is_string() && s["description"].is_string(),
            "{name}"
        );
    }
}

/// The contract promises figures and ids, not wording: every phrase array
/// (`…Text`) says so, and no output names an S3 call `operation` (it is a
/// `kind`; an operation is a program's).
#[test]
fn display_text_is_marked_and_an_s3_call_is_a_kind() {
    fn walk(v: &Value, name: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(o) => {
                if let Some(Value::Object(props)) = o.get("properties") {
                    for (k, p) in props {
                        let said = p["description"]
                            .as_str()
                            .is_some_and(|d| d.starts_with("Display text, not stable"));
                        if k.ends_with("Text") && !said {
                            out.push(format!("{name}: {k} is not marked display text"));
                        }
                        if k == "operation" {
                            out.push(format!("{name}: an S3 call named `operation`"));
                        }
                    }
                }
                for x in o.values() {
                    walk(x, name, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, name, out)),
            _ => {}
        }
    }
    let mut wrong = Vec::new();
    for e in std::fs::read_dir(schemas_dir()).unwrap().flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let Some(name) = file.strip_suffix(".schema.json") else {
            continue;
        };
        walk(&schema(name), name, &mut wrong);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
