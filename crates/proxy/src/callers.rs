//! Who in the program sent a request: the place in its code (the
//! `x-sonde-caller` header a program, or sonde's Python hook, adds:
//! `file:line function`), the SDK and its version (the `user-agent`), and
//! the trace it belongs to (`traceparent`). A finding names the callers of
//! its requests, so it says what to change and where.

use std::collections::HashMap;

use reqlog::Record;
use serde::Serialize;

/// The header a program adds to say where a request comes from. sonde reads
/// it and never forwards it to the store.
pub const CALLER_HEADER: &str = "x-sonde-caller";

/// How sonde came to know a [`CALLER_HEADER`] it added itself: [`LOOKED`],
/// by where the program was as the request was sent; then the Python
/// package the program's line called, when it was inside one (`looked
/// deltalake`).
pub const CALLER_BY_HEADER: &str = "x-sonde-caller-by";
pub const LOOKED: &str = "looked";

/// Every frame of the program's own that led to a request, innermost first
/// ([`FRAMES`]): sent only where it says more than [`CALLER_HEADER`] does.
pub const PATH_HEADER: &str = "x-sonde-path";
/// The process of the program's that sent it.
pub const PID_HEADER: &str = "x-sonde-pid";

/// The frames that led to `r`, innermost first: its whole path, else what
/// its caller says of it.
pub fn path(r: &Record) -> Vec<String> {
    match header(r, PATH_HEADER) {
        Some(v) => unescape(v)
            .split(FRAMES)
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect(),
        None => frames(r),
    }
}

/// Where the thread of a Python program that sent `r` began: its first own
/// frame's function (`<module>`: the main thread). Not told of a way cut
/// short, nor by the other languages' hooks, whose first frame may be any.
pub fn thread_of(r: &Record) -> Option<String> {
    // (a way of one frame is its caller alone, and no more is sent)
    let way = header(r, PATH_HEADER)
        .or_else(|| header(r, CALLER_HEADER).filter(|_| pid(r).is_some()))
        .filter(|w| w.len() < 4000)?;
    let last = way.rsplit(FRAMES).next()?;
    let (place, function) = last.trim().split_once(' ')?;
    let file = place.rsplit_once(':')?.0;
    file.ends_with(".py").then(|| unescape(function))
}

/// Whether two threads that began in different functions sent `a` and `b`.
pub fn apart(a: &Record, b: &Record) -> bool {
    matches!((thread_of(a), thread_of(b)), (Some(x), Some(y)) if x != y)
}

/// Whether one kind of thread of one process sent both.
pub fn together(a: &Record, b: &Record) -> bool {
    matches!((pid(a), pid(b)), (Some(x), Some(y)) if x == y)
        && matches!((thread_of(a), thread_of(b)), (Some(x), Some(y)) if x == y)
}

/// The process that sent `r`, when it said.
pub fn pid(r: &Record) -> Option<u32> {
    header(r, PID_HEADER)?.parse().ok()
}

/// Whether `r`'s place in the code is where the program was seen to be as
/// it was sent, not what its client said.
pub fn looked(r: &Record) -> bool {
    header(r, CALLER_BY_HEADER).is_some_and(|v| v.starts_with(LOOKED))
}

/// The Python package the program's own line called when `r` was sent
/// (`pandas`, `deltalake`), where sonde looked.
pub fn package(r: &Record) -> Option<&str> {
    header(r, CALLER_BY_HEADER)?
        .strip_prefix(LOOKED)?
        .strip_prefix(' ')
}

fn header<'a>(r: &'a Record, name: &str) -> Option<&'a str> {
    r.request_headers()
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.trim())
        .filter(|v| !v.is_empty())
}

/// Between the frames of one [`CALLER_HEADER`]: the innermost of the
/// program's own first, then its caller when that is in another file (a
/// wrapper's: `lib/store.py:4 get < job.py:4 load_conf`). When its caller is
/// in its own file, that one, then the first frame further out in another
/// file, only said (`etl.py:12 fetch < etl.py:20 load < run.py:5 main`:
/// the place is `etl.py:12 fetch`; 37.0.0 sent `etl.py:12 fetch < run.py:5
/// main`, read as a wrapper's caller). 36.0's hooks send the first two; a
/// header of one frame is that frame.
pub const FRAMES: &str = " < ";

/// The frames of `r`'s [`CALLER_HEADER`], innermost first ([`FRAMES`]),
/// each as [`caller`] reads it.
fn frames(r: &Record) -> Vec<String> {
    let Some(v) = header(r, CALLER_HEADER) else {
        return Vec::new();
    };
    unescape(v)
        .split(FRAMES)
        .map(|f| {
            f.chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect::<String>()
                .trim()
                .to_string()
        })
        .filter(|f| !f.is_empty())
        .take(3)
        .collect()
}

/// The place in the program's code that sent `r`, when it says (its
/// innermost own frame); for an imported log's request, who sent it (the
/// access log's requester, the CloudTrail identity: an IAM principal).
pub fn caller(r: &Record) -> Option<String> {
    frames(r)
        .into_iter()
        .next()
        .or_else(|| r.requester().map(|r| role_of(r).to_string()))
}

/// Who a log's requester is: of a role assumed, the role, not the session
/// (`…:assumed-role/web/i-0abc` is `…:assumed-role/web`): a fleet's machines
/// and pods are one sender, each a session of its own (55.0 said seven).
pub fn role_of(requester: &str) -> &str {
    match requester.find(":assumed-role/") {
        Some(at) => {
            let role = at + ":assumed-role/".len();
            let end = requester[role..].find('/');
            end.map_or(requester, |e| &requester[..role + e])
        }
        None => requester,
    }
}

/// A log's requester as a sentence names it: the role's or the user's own
/// name (`web` of `arn:aws:sts::1234…:assumed-role/web`); a line of a
/// program, a service, as it is.
pub fn named(who: &str) -> &str {
    let own = who.strip_prefix("arn:").and_then(|arn| arn.split_once('/'));
    own.map_or(who, |(_, name)| name)
}

/// The place that called the one that sent `r`, when that one is a
/// function of the program's own in another file (a wrapper of the SDK's
/// call, `lib/store.py:4 get`, called from `job.py:4 load_conf`): where a
/// request made again and again is made again, and where to change it.
pub fn outer(r: &Record) -> Option<String> {
    let mut frames = frames(r).into_iter();
    let inner = frames.next()?;
    let next = frames.next()?;
    // (its caller in its own file: no wrapper, the place is its own)
    let file = |p: &str| code_place(p).map(|(f, _)| f);
    match file(&inner) {
        Some(f) if file(&next).as_ref() == Some(&f) => None,
        _ => Some(next),
    }
}

/// Where to change what sent `r` when what is wrong is that it was sent
/// again and again (a key read again, requests one after another, small
/// writes, deletes one at a time, HEAD before GET): the caller of a wrapper
/// in another file ([`outer`]), else the place that sent it ([`caller`]).
pub fn edit_place(r: &Record) -> Option<String> {
    outer(r).or_else(|| caller(r))
}

/// A header is ASCII: the hook writes other characters of a path or a
/// function name as `\uXXXX` (or `\xXX`, `\UXXXXXXXX`); they read as written.
pub fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let width = match tail.as_bytes().first() {
            Some(b'x') => 2,
            Some(b'u') => 4,
            Some(b'U') => 8,
            _ => 0,
        };
        let code = (width > 0)
            .then(|| tail.get(1..1 + width))
            .flatten()
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32);
        match code {
            Some(c) => {
                out.push(c);
                rest = &tail[1 + width..];
            }
            None => {
                out.push('\\');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The SDK that sent `r` and its version, from its user agent: `boto3 1.34`,
/// `aws-sdk-java 2.21`, `object_store 0.14`, `aws-cli 2.15`.
pub fn sdk(r: &Record) -> Option<String> {
    let ua = header(r, "user-agent")?;
    // the most telling product of the agent: an SDK's own name first
    const KNOWN: &[&str] = &[
        "aiobotocore",
        "Boto3",
        "botocore",
        "aws-cli",
        "aws-sdk-java",
        "aws-sdk-go-v2",
        "aws-sdk-go",
        "aws-sdk-js",
        "aws-sdk-rust",
        // the AWS SDK for Python v4 (Developer Preview, `aws_sdk_s3`): not boto3
        "aws-sdk-python",
        "aws-sdk-cpp",
        "aws-sdk-dotnet",
        "aws-sdk-php",
        "aws-sdk-ruby",
        "object_store",
        "minio-go",
        "MinIO",
        "s3fs",
        "hadoop-aws",
        "Hadoop",
        "DuckDB",
        "rclone",
        "curl",
    ];
    let products: Vec<(&str, &str)> = ua
        .split_whitespace()
        .filter_map(|p| p.split_once('/'))
        .collect();
    let (name, version) = KNOWN
        .iter()
        .find_map(|k| {
            products
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(k))
                .copied()
        })
        .or_else(|| products.first().copied())?;
    let version: String = version
        .split(['.', '-', '+'])
        .take(2)
        .collect::<Vec<_>>()
        .join(".");
    Some(format!("{} {version}", name.to_ascii_lowercase()))
}

/// The whole version a product of `r`'s user agent says, as numbers
/// (`Botocore/1.43.3` is `[1, 43, 3]`; a part missing is 0): what an SDK's
/// behaviour turns on, where [`sdk`] says only `botocore 1.43`. boto3's
/// agent says botocore's as `md/Botocore#1.43.3` too.
pub fn version_of(r: &Record, product: &str) -> Option<[u32; 3]> {
    let ua = header(r, "user-agent")?;
    let version = ua.split_whitespace().find_map(|w| {
        let (name, v) = match w.strip_prefix("md/") {
            Some(md) => md.split_once('#')?,
            None => w.split_once('/')?,
        };
        name.eq_ignore_ascii_case(product).then_some(v)
    })?;
    let mut out = [0u32; 3];
    let mut parts = version.split(['.', '-', '+']);
    for slot in &mut out {
        match parts.next() {
            Some(p) => *slot = p.parse().ok()?,
            None => break,
        }
    }
    Some(out)
}

/// The retry mode an AWS SDK says in its user agent: `cfg/retry-mode#standard`
/// (botocore, the AWS CLI v2, Java v2, JS v3, Rust; `cfg/retry-mode/legacy` in
/// older Java), lower case: `standard`, `adaptive`, `legacy`. None when the
/// agent does not say (Go v2, another client). botocore's default is
/// `standard` from 1.44.0 (`legacy` before): 3 attempts, and a retry quota of
/// 500 tokens the client's calls share.
pub fn retry_mode(ua: &str) -> Option<String> {
    ua.split_whitespace().find_map(|w| {
        let rest = w.strip_prefix("cfg/retry-mode")?;
        let mode = rest.strip_prefix(['#', '/'])?.trim();
        (!mode.is_empty() && mode.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
            .then(|| mode.to_ascii_lowercase())
    })
}

/// [`retry_mode`] of the request's user agent.
pub fn retry_mode_of(r: &Record) -> Option<String> {
    retry_mode(header(r, "user-agent")?)
}

/// The applications [`client`] names, by their user agent's product.
const APPS: &[(&str, &str)] = &[
    ("pylance", "Lance"),
    ("lance", "Lance"),
    ("pyiceberg", "Iceberg (pyiceberg)"),
    ("spark", "Spark"),
    ("duckdb", "DuckDB"),
    ("polars", "Polars"),
    ("rclone", "rclone"),
    ("s5cmd", "s5cmd"),
    ("aws-cli", "aws-cli"),
];
/// The SDKs and clients [`client`] names.
const SDKS: &[(&str, &str)] = &[
    ("aiobotocore", "aiobotocore"),
    ("boto3", "boto3"),
    ("botocore", "boto3"),
    ("aws-sdk-java", "aws-sdk-java"),
    ("aws-sdk-go-v2", "aws-sdk-go"),
    ("aws-sdk-go", "aws-sdk-go"),
    ("aws-sdk-js", "aws-sdk-js"),
    ("aws-sdk-rust", "aws-sdk-rust"),
    ("aws-sdk-python", "aws-sdk-python"),
    ("aws-sdk-cpp", "aws-sdk-cpp"),
    ("aws-sdk-dotnet", "aws-sdk-dotnet"),
    ("aws-sdk-php", "aws-sdk-php"),
    ("aws-sdk-ruby", "aws-sdk-ruby"),
    ("object_store", "object_store"),
    ("minio-go", "minio-go"),
    ("minio", "minio"),
    ("s3fs", "s3fs"),
    ("hadoop-aws", "hadoop-aws"),
    ("curl", "curl"),
];

/// Whether a user agent's product (`boto3` of `boto3/1.34`) is one sonde
/// knows: an application or an SDK [`client`] names, an AWS SDK, or
/// Hadoop's. A redacted run keeps these alone of its user agents.
pub fn known_product(name: &str) -> bool {
    APPS.iter()
        .chain(SDKS)
        .any(|(token, _)| name.eq_ignore_ascii_case(token))
        || name.to_ascii_lowercase().starts_with("aws-sdk-")
        || name.eq_ignore_ascii_case("Hadoop")
}

/// The client that sent a request, by its user agent, as a run is named by
/// it: the application on top of an SDK where the agent names one (Lance,
/// PyIceberg, Spark, DuckDB, Polars, rclone, s5cmd, the AWS CLI), else the
/// SDK (`boto3`, `object_store`, `aws-sdk-java`), else the agent's first
/// product; never a version.
pub fn client(ua: &str) -> Option<String> {
    let products: Vec<&str> = ua
        .split_whitespace()
        .filter_map(|p| p.split_once('/').map(|(n, _)| n))
        .filter(|n| !n.is_empty())
        .collect();
    let named = |list: &[(&str, &'static str)]| {
        list.iter().find_map(|(token, name)| {
            products
                .iter()
                .any(|p| p.eq_ignore_ascii_case(token))
                .then_some(*name)
        })
    };
    named(APPS)
        .or_else(|| named(SDKS))
        .map(str::to_string)
        .or_else(|| products.first().map(|p| p.to_ascii_lowercase()))
}

/// Of a client that is a program of its own or runs in one runtime alone,
/// the endings of that runtime's files (none: Go's, which no script is run
/// in); `None` of any other, which a library in any program may be.
pub fn runtime_of(r: &Record) -> Option<&'static [&'static str]> {
    match client(header(r, "user-agent")?)?.as_str() {
        "aws-sdk-go" | "minio-go" | "rclone" | "s5cmd" => Some(&[]),
        "aws-sdk-js" => Some(&[".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".tsx", ".jsx"]),
        "aws-sdk-java" | "Spark" | "hadoop-aws" | "hadoop" => {
            Some(&[".java", ".kt", ".scala", ".groovy", ".clj"])
        }
        _ => None,
    }
}

/// The SDK that sent most of `records`, by their user agents (a few
/// thousand of them looked at, spread over the run).
pub fn sdk_of(records: &[Record]) -> Option<String> {
    let mut sdks: HashMap<String, usize> = HashMap::new();
    for r in records.iter().step_by((records.len() / 4096).max(1)) {
        if let Some(s) = sdk(r) {
            *sdks.entry(s).or_default() += 1;
        }
    }
    sdks.into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(s, _)| s)
}

/// The trace `r` belongs to (W3C `traceparent`'s trace id), when the program
/// propagates one.
pub fn trace(r: &Record) -> Option<String> {
    let tp = header(r, "traceparent")?;
    let id = tp.split('-').nth(1)?;
    (id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())).then(|| id.to_string())
}

/// The hook that names callers in a Python program (boto3 / botocore), as
/// the `sitecustomize` module Python loads at start.
pub const PYTHON_HOOK: &str = include_str!("callers_hook.py");

/// The hook for a Node.js program (the AWS SDK for JavaScript v3), loaded
/// with `NODE_OPTIONS=--require`.
pub const NODE_HOOK: &str = include_str!("callers_hook.cjs");

/// The Java agent (`-javaagent`) that adds [`JAVA_CALLER`] to a program's
/// class path when the AWS SDK for Java 2 is on it. Built from `hooks/java`.
pub const JAVA_AGENT: &[u8] = include_bytes!("hooks/sonde-agent.jar");

/// The AWS SDK for Java 2 interceptor that names callers.
pub const JAVA_CALLER: &[u8] = include_bytes!("hooks/sonde-caller.jar");

/// The environment that loads [`PYTHON_HOOK`] into a Python program: the
/// hook written into `dir`, which goes first on `PYTHONPATH`.
pub fn python_env(dir: &std::path::Path) -> std::io::Result<(String, String)> {
    std::fs::create_dir_all(dir)?;
    put(&dir.join("sitecustomize.py"), PYTHON_HOOK.as_bytes())?;
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut path = dir.to_string_lossy().into_owned();
    if let Ok(rest) = std::env::var("PYTHONPATH")
        && !rest.is_empty()
    {
        path = format!("{path}{sep}{rest}");
    }
    Ok(("PYTHONPATH".into(), path))
}

/// Writes a hook unless it is there as it is: whole, by a file of its own
/// renamed into place, so that a program of another run starting at the
/// same moment never loads half of it.
fn put(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|have| have == bytes) {
        return Ok(());
    }
    reqlog::private::replace(path, bytes)
}

/// A path as one quoted word of `NODE_OPTIONS`. Node reads a backslash
/// inside quotes as an escape, so a Windows path's are doubled
/// (`C:\Users\x` would lose them, and `\t` its letter).
fn node_quoted(path: &str) -> Option<String> {
    (!path.contains('"')).then(|| format!("\"{}\"", path.replace('\\', "\\\\")))
}

/// The environment that names callers in a Python, Node.js or Java program:
/// each language's hook written into `dir`, and the variable that loads it,
/// after what the variable held. A program of another language, or one
/// without its SDK, runs as it would.
pub fn caller_env(dir: &std::path::Path) -> std::io::Result<Vec<(String, String)>> {
    let mut env = vec![python_env(dir)?];
    put(&dir.join("sonde-caller.cjs"), NODE_HOOK.as_bytes())?;
    put(&dir.join("sonde-agent.jar"), JAVA_AGENT)?;
    put(&dir.join("sonde-caller.jar"), JAVA_CALLER)?;
    // both read their options split at spaces, a quoted one whole
    let quoted = |p: std::path::PathBuf| {
        let p = p.to_string_lossy().into_owned();
        (!p.contains('"')).then(|| format!("\"{p}\""))
    };
    let after = |var: &str, add: String| match std::env::var(var) {
        Ok(rest) if !rest.trim().is_empty() => format!("{} {add}", rest.trim()),
        _ => add,
    };
    if let Some(p) = node_quoted(&dir.join("sonde-caller.cjs").to_string_lossy()) {
        env.push((
            "NODE_OPTIONS".into(),
            after("NODE_OPTIONS", format!("--require {p}")),
        ));
    }
    if let Some(p) = quoted(dir.join("sonde-agent.jar")) {
        env.push((
            "JAVA_TOOL_OPTIONS".into(),
            after("JAVA_TOOL_OPTIONS", format!("-javaagent:{p}")),
        ));
    }
    Ok(env)
}

/// A place in the program, with how many of a finding's requests it sent:
/// `place` as the program said it (`etl.py:25 process`), and read as its
/// file, line and function when it is a place in code (an imported log's
/// caller is who sent the requests, an IAM principal: none of these).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Caller {
    pub place: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    pub requests: usize,
    /// `looked`: the line the program was at when the requests were sent
    /// (a client that names none itself); none where the client said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<&'static str>,
    /// The line of code itself, when its file is program source inside the
    /// folder the run ran in and there to read (`show`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl Caller {
    /// `place`, read as a file, a line and a function when it is one.
    pub fn at(place: String, requests: usize) -> Caller {
        let (file, line, function) = match code_place(&place) {
            Some((file, line)) => {
                let function = place
                    .rsplit_once(&format!(":{line}"))
                    .map(|(_, f)| f.trim().to_string())
                    .filter(|f| !f.is_empty());
                (Some(file), Some(line), function)
            }
            None => (None, None, None),
        };
        Caller {
            place,
            file,
            line,
            function,
            requests,
            by: None,
            code: None,
        }
    }
}

/// The callers of `records`, most first (three at most), and their SDK.
pub fn of(records: &[&Record]) -> (Vec<Caller>, Option<String>) {
    of_at(records, false)
}

/// The callers of `records` ([`of`]); `repeated`, of a finding of requests
/// made again and again, each by where to change it ([`edit_place`]: the
/// caller of a wrapper in another file), most first, and after them the
/// wrappers themselves: the line to edit first, the line that sends next.
pub fn of_at(records: &[&Record], repeated: bool) -> (Vec<Caller>, Option<String>) {
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut wrappers: HashMap<String, usize> = HashMap::new();
    let mut sdks: HashMap<String, usize> = HashMap::new();
    let mut seen: std::collections::HashSet<String> = Default::default();
    for r in records {
        if looked(r) {
            seen.extend(frames(r));
        }
        match (repeated, outer(r)) {
            (true, Some(o)) => {
                *places.entry(o).or_default() += 1;
                if let Some(c) = caller(r) {
                    *wrappers.entry(c).or_default() += 1;
                }
            }
            _ => {
                if let Some(c) = caller(r) {
                    *places.entry(c).or_default() += 1;
                }
            }
        }
        if let Some(s) = sdk(r) {
            *sdks.entry(s).or_default() += 1;
        }
    }
    let sorted = |m: HashMap<String, usize>| {
        let mut v: Vec<Caller> = m
            .into_iter()
            .map(|(place, requests)| Caller {
                by: seen.contains(&place).then_some(LOOKED),
                ..Caller::at(place, requests)
            })
            .collect();
        v.sort_by(|a, b| b.requests.cmp(&a.requests).then(a.place.cmp(&b.place)));
        v
    };
    let mut callers = sorted(places);
    // (a wrapper also called directly from elsewhere is named there once)
    let mut rest: Vec<Caller> = sorted(wrappers)
        .into_iter()
        .filter(|w| !callers.iter().any(|c| c.place == w.place))
        .collect();
    // the edit sites first, then the wrappers they go through: of three,
    // at least one of each
    let keep = if rest.is_empty() { 3 } else { 2 };
    callers.truncate(keep);
    rest.truncate(3 - callers.len());
    callers.extend(rest);
    let sdk = sdks
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(s, _)| s);
    (callers, sdk)
}

/// A finding's code place (`etl/load.py:212 read_manifest`) as a file and
/// line: the last `:digits` before a space or the end (a path may hold spaces
/// and a Windows drive's colon).
pub fn code_place(place: &str) -> Option<(String, u32)> {
    let bytes = place.as_bytes();
    let mut at = None;
    for (i, c) in place.char_indices() {
        if c != ':' {
            continue;
        }
        let digits = place[i + 1..]
            .chars()
            .take_while(|d| d.is_ascii_digit())
            .count();
        let end = i + 1 + digits;
        if digits > 0 && (end == place.len() || bytes[end] == b' ') {
            at = Some((i, end));
        }
    }
    let (colon, end) = at?;
    let file = place[..colon].trim();
    if file.is_empty() {
        return None;
    }
    Some((file.to_string(), place[colon + 1..end].parse().ok()?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_retry_mode_is_the_agents_cfg_word() {
        for (ua, mode) in [
            (
                "Boto3/1.44.2 md/Botocore#1.44.2 ua/2.1 os/linux#6.8.0 m/b,N,Z cfg/retry-mode#standard Botocore/1.44.2",
                Some("standard"),
            ),
            (
                "aws-cli/2.40.1 md/awscrt#0.27 ua/2.1 os/linux cfg/retry-mode#adaptive md/command#s3.cp",
                Some("adaptive"),
            ),
            (
                "aws-sdk-java/2.21.0 Linux/6.1.0 Java/17.0.9 io/sync http/Apache cfg/retry-mode/legacy",
                Some("legacy"),
            ),
            (
                "aws-sdk-java/2.58.1 ua/2.1 os/Linux#6.8 lang/java#21 m/D,N cfg/retry-mode#STANDARD",
                Some("standard"),
            ),
            (
                "aws-sdk-go-v2/1.48.0 ua/2.1 os/linux lang/go#1.25 m/E",
                None,
            ),
            ("Boto3/1.44.2 cfg/retry-mode#", None),
            ("object_store/0.14.3", None),
        ] {
            assert_eq!(super::retry_mode(ua).as_deref(), mode, "{ua}");
        }
    }

    #[test]
    fn an_sdks_whole_version_is_read_from_its_agent() {
        let of = |ua: &str, p: &str| {
            let mut r = reqlog::Record::default();
            r.lists_mut().request_headers = vec![reqlog::Header::new("user-agent", ua)];
            super::version_of(&r, p)
        };
        let boto = "Boto3/1.43.2 md/Botocore#1.43.2 ua/2.1 os/linux cfg/retry-mode#standard";
        assert_eq!(of(boto, "botocore"), Some([1, 43, 2]));
        assert_eq!(of(boto, "boto3"), Some([1, 43, 2]));
        assert_eq!(
            of("aws-sdk-js/3.1166.0 ua/2.1", "aws-sdk-js"),
            Some([3, 1166, 0])
        );
        assert_eq!(
            of("aws-sdk-go-v2/1.48 ua/2.1", "aws-sdk-go-v2"),
            Some([1, 48, 0])
        );
        assert_eq!(of("aws-sdk-go-v2/1.48.0", "aws-sdk-go"), None);
        assert_eq!(of("curl/8.5.0", "aws-sdk-js"), None);
        // the AWS SDK for Python v4 is an SDK of its own, not boto3
        let mut r = reqlog::Record::default();
        r.lists_mut().request_headers = vec![reqlog::Header::new(
            "user-agent",
            "aws-sdk-python/0.14.0 ua/2.1 os/linux lang/python#3.13 m/E",
        )];
        assert_eq!(super::sdk(&r).as_deref(), Some("aws-sdk-python 0.14"));
        assert_eq!(
            super::client("aws-sdk-python/0.14.0 ua/2.1").as_deref(),
            Some("aws-sdk-python")
        );
    }

    /// 35.1's eval: a read made through a wrapper (`lib/store.py:4 get`)
    /// from three places named the wrapper first, the one line no fix is
    /// made on. A header of two frames (` < `) says the caller of a wrapper
    /// in another file: where a request made again and again is to be
    /// changed comes first, then the wrapper.
    #[test]
    fn a_wrapper_s_callers_come_first_and_the_wrapper_after() {
        let at = |id: u64, v: &str| {
            let mut r = reqlog::Record {
                id,
                ..Default::default()
            };
            r.lists_mut().request_headers = vec![reqlog::Header::new(super::CALLER_HEADER, v)];
            r
        };
        let rs = [
            at(1, "lib/store.py:4 get < job.py:4 load_conf"),
            at(2, "lib/store.py:4 get < job.py:4 load_conf"),
            at(3, "lib/store.py:4 get < job.py:9 load_rows"),
            at(4, "job.py:12 main"),
        ];
        assert_eq!(super::caller(&rs[0]).as_deref(), Some("lib/store.py:4 get"));
        assert_eq!(super::outer(&rs[0]).as_deref(), Some("job.py:4 load_conf"));
        assert_eq!(super::edit_place(&rs[3]).as_deref(), Some("job.py:12 main"));
        let refs: Vec<&reqlog::Record> = rs.iter().collect();
        let places = |repeated| {
            super::of_at(&refs, repeated)
                .0
                .into_iter()
                .map(|c| (c.place, c.requests))
                .collect::<Vec<_>>()
        };
        // made again and again: the lines to edit, then the wrapper
        assert_eq!(
            places(true),
            [
                ("job.py:4 load_conf".to_string(), 2),
                ("job.py:12 main".to_string(), 1),
                ("lib/store.py:4 get".to_string(), 3)
            ]
        );
        // a finding of each request (a slow one): the line that sent it
        assert_eq!(
            places(false),
            [
                ("lib/store.py:4 get".to_string(), 3),
                ("job.py:12 main".to_string(), 1)
            ]
        );
    }

    /// 37.0.1: a function (`etl.py fetch`) that sends, called in a loop by
    /// another of its own file (`etl.py load`), itself called from another
    /// file (`run.py main`): 37.0's hooks sent `etl.py fetch < run.py main`,
    /// read as a wrapper's caller, so the loop's place, and `obs.serial`'s
    /// identity, became `run.py main`. The hooks now say the own frame that
    /// called it too (in its file): the place stays the innermost, the frame
    /// in another file is only appended. A wrapper called from another
    /// file is as it was: its caller.
    #[test]
    fn a_frame_further_out_past_its_own_file_is_appended_not_the_place() {
        let at = |v: &str| {
            let mut r = reqlog::Record::default();
            r.lists_mut().request_headers = vec![reqlog::Header::new(super::CALLER_HEADER, v)];
            r
        };
        let looped = at("etl.py:12 fetch < etl.py:20 load < run.py:5 main");
        assert_eq!(super::caller(&looped).as_deref(), Some("etl.py:12 fetch"));
        assert_eq!(super::outer(&looped), None);
        assert_eq!(
            super::edit_place(&looped).as_deref(),
            Some("etl.py:12 fetch")
        );
        let wrapper = at("lib/store.py:4 get < job.py:4 load_conf");
        assert_eq!(
            super::edit_place(&wrapper).as_deref(),
            Some("job.py:4 load_conf")
        );
    }

    #[test]
    fn every_language_gets_its_hook_and_keeps_its_own_options() {
        let dir = tempfile::tempdir().unwrap();
        let hooks = dir.path().join("with space");
        let env = caller_env(&hooks).unwrap();
        for f in [
            "sitecustomize.py",
            "sonde-caller.cjs",
            "sonde-agent.jar",
            "sonde-caller.jar",
        ] {
            assert!(hooks.join(f).is_file(), "{f}");
        }
        let get = |k: &str| {
            env.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.clone())
                .unwrap()
        };
        // a path with a space is one option, quoted (a backslash of Windows'
        // paths doubled, as Node reads one in quotes)
        assert!(get("NODE_OPTIONS").ends_with(&format!(
            "--require {}",
            node_quoted(&hooks.join("sonde-caller.cjs").to_string_lossy()).unwrap()
        )));
        assert!(get("JAVA_TOOL_OPTIONS").ends_with(&format!(
            "-javaagent:\"{}\"",
            hooks.join("sonde-agent.jar").display()
        )));
        assert!(get("PYTHONPATH").starts_with(&hooks.to_string_lossy().into_owned()));
        // the agent says how it starts; the interceptor how the SDK finds it
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        assert!(JAVA_AGENT.starts_with(b"PK"));
        assert!(
            text(JAVA_CALLER)
                .contains("software/amazon/awssdk/global/handlers/execution.interceptors")
        );
    }

    use super::*;
    use reqlog::Header;

    fn rec(headers: &[(&str, &str)]) -> Record {
        Record {
            lists: reqlog::Lists {
                request_headers: headers.iter().map(|(k, v)| Header::new(*k, *v)).collect(),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_place_outside_ascii_reads_as_written() {
        let r = rec(&[(
            "x-sonde-caller",
            r"数\u636e/load.py:3 \u8bfb\u53d6 caf\xe9 \q",
        )]);
        assert_eq!(caller(&r).as_deref(), Some(r"数据/load.py:3 读取 café \q"));
    }

    #[test]
    fn a_request_says_where_it_came_from() {
        let r = rec(&[
            (
                "User-Agent",
                "Boto3/1.34.12 md/Botocore#1.34.12 ua/2.0 os/linux Python/3.12.1 Botocore/1.34.12",
            ),
            ("x-sonde-caller", "etl/load.py:212 read_manifest"),
            (
                "traceparent",
                "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            ),
        ]);
        assert_eq!(sdk(&r).as_deref(), Some("boto3 1.34"));
        assert_eq!(caller(&r).as_deref(), Some("etl/load.py:212 read_manifest"));
        assert_eq!(
            trace(&r).as_deref(),
            Some("4bf92f3577b34da6a3ce929d0e0e4736")
        );
        assert_eq!(
            sdk(&rec(&[("user-agent", "object_store/0.14.2")])).as_deref(),
            Some("object_store 0.14")
        );
        let a = rec(&[("x-sonde-caller", "a.py:1")]);
        let b = rec(&[("x-sonde-caller", "b.py:2")]);
        let (callers, _) = of(&[&a, &b, &b]);
        assert_eq!(callers[0], Caller::at("b.py:2".into(), 2));
        assert_eq!(
            (
                callers[0].file.as_deref(),
                callers[0].line,
                callers[0].requests
            ),
            (Some("b.py"), Some(2), 2)
        );
        let c = Caller::at("etl/load.py:212 read_manifest".into(), 1);
        assert_eq!(c.function.as_deref(), Some("read_manifest"));
        // an IAM principal is no place in code
        let c = Caller::at("arn:aws:iam::123456789012:role/etl".into(), 1);
        assert_eq!((c.file, c.line, c.function), (None, None, None));
    }

    /// boto3 under the hook: a request names the line that sent it, and so
    /// does each part the transfer manager's threads upload. Skipped where
    /// Python has no boto3.
    #[test]
    fn a_python_request_names_its_line_and_so_do_the_transfer_managers_threads() {
        let has_boto3 = std::process::Command::new("python3")
            .args(["-c", "import boto3"])
            .output()
            .is_ok_and(|o| o.status.success());
        if !has_boto3 {
            eprintln!("skipped: python3 with boto3 is not here");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (var, value) = python_env(dir.path()).unwrap();
        // written again as it is: left alone
        let at = std::fs::metadata(dir.path().join("sitecustomize.py"))
            .unwrap()
            .modified()
            .unwrap();
        python_env(dir.path()).unwrap();
        assert_eq!(
            std::fs::metadata(dir.path().join("sitecustomize.py"))
                .unwrap()
                .modified()
                .unwrap(),
            at
        );
        let support = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support");
        let out = std::process::Command::new("python3")
            .arg("callers_check.py")
            .current_dir(&support)
            .env(var, value)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 7, "{text}");
        assert!(lines[0].starts_with("PUT - callers_check.py:"), "{text}");
        assert!(lines[0].ends_with(" put"), "{text}");
        // a function called by another of its file: it, that one, then the
        // first frame in another file, only said (37.0.0: the helper and the
        // frame in another file, taken for a wrapper's caller)
        assert!(
            lines[1].starts_with("PUT - callers_lib.py:")
                && lines[1].contains(" _put < callers_lib.py:")
                && lines[1].contains(" put_json < callers_check.py:"),
            "{text}"
        );
        assert!(lines[1].ends_with(" wrapped"), "{text}");
        // the upload's parts, sent from the pool's threads, name upload()
        for l in &lines[2..] {
            assert!(l.ends_with(" upload"), "{text}");
        }
        // without the hook nothing is named, and nothing else changes
        let plain = std::process::Command::new("python3")
            .arg("callers_check.py")
            .current_dir(&support)
            .output()
            .unwrap();
        let plain = String::from_utf8_lossy(&plain.stdout);
        assert_eq!(plain.lines().count(), 7);
        assert!(plain.lines().all(|l| l.ends_with(" -")), "{plain}");
    }

    /// The Node.js hook names the line of a request from an ES module that
    /// imports the SDK's client (`@smithy/core/client`, where newer SDKs keep
    /// it) and from code that requires it (`@smithy/smithy-client`), against
    /// a stand-in for the SDK (`tests/support/sdk`). Skipped where there is no
    /// Node.js.
    #[test]
    fn a_node_request_names_its_line_from_an_es_module_and_from_commonjs() {
        if !std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            eprintln!("skipped: node is not here");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let env = caller_env(dir.path()).unwrap();
        let options = &env.iter().find(|(k, _)| k == "NODE_OPTIONS").unwrap().1;
        let support = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support");
        let run = |options: Option<&str>| {
            let mut cmd = std::process::Command::new("node");
            cmd.arg("callers_check.mjs")
                .current_dir(&support)
                .env("AWS_ENDPOINT_URL", "http://127.0.0.1:9")
                .env("SONDE_PROGRAM", dir.path())
                .env_remove("NODE_OPTIONS");
            if let Some(o) = options {
                cmd.env("NODE_OPTIONS", o);
            }
            let out = cmd.output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let text = run(Some(options));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4, "{text}");
        assert!(lines[0].starts_with("import callers_check.mjs:"), "{text}");
        assert!(lines[1].starts_with("require callers_check.mjs:"), "{text}");
        // a function called by another of its module: it, that one, then
        // the first frame in another file, only said
        assert!(
            lines[2].starts_with("wrapped callers_lib.mjs:")
                && lines[2].contains(" helper < callers_lib.mjs:")
                && lines[2].contains(" sendVia < callers_check.mjs:")
                && lines[2].ends_with(" wrapped"),
            "{text}"
        );
        assert_eq!(lines[3], "process true");
        // what it computed between them, at the function that did
        let looked = std::fs::read_dir(dir.path()).unwrap().flatten();
        let looked = looked
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "places"));
        let said = std::fs::read_to_string(looked.expect("its places")).unwrap();
        assert!(said.contains(" crunch\""), "{said}");
        assert!(said.contains("\"turns\":true"), "{said}");
        // without the hook nothing is named
        assert_eq!(run(None), "import -\nrequire -\nwrapped -\nprocess -\n");
    }

    /// An event loop that waits for an `asyncio.sleep` sleeps; one that waits
    /// for a thread waits for it (53.0: both were a wait for a thread).
    #[test]
    fn an_event_loop_asleep_is_not_one_that_waits_for_a_thread() {
        slept(false);
    }

    /// The same of a Python that names its library by a link to it, as
    /// Homebrew's does (53.0: the library's lines were the program's own).
    #[cfg(unix)]
    #[test]
    fn a_library_named_by_a_link_to_it_is_not_the_programs_own() {
        slept(true);
    }

    fn slept(linked: bool) {
        let support = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support");
        let dir = tempfile::tempdir().unwrap();
        let hook = tempfile::tempdir().unwrap();
        let (var, value) = python_env(hook.path()).unwrap();
        let link = tempfile::tempdir().unwrap();
        let ran = std::process::Command::new("python3")
            .arg("slept_check.py")
            .args(linked.then(|| link.path().join("lib")))
            .current_dir(&support)
            .env("AWS_ENDPOINT_URL", "http://127.0.0.1:9")
            .env("SONDE_PROGRAM", dir.path())
            .env(var, value)
            .output();
        let Ok(out) = ran else {
            eprintln!("skipped: python3 is not here");
            return;
        };
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("No module named") {
            eprintln!("skipped: {err}");
            return;
        }
        assert!(out.status.success(), "{err}");
        let said = std::fs::read_dir(dir.path()).unwrap().flatten();
        let said = said.map(|e| std::fs::read_to_string(e.path()).unwrap());
        let said: String = said.collect();
        // the library's own lines are never the program's
        assert!(!said.contains("base_events.py"), "{said}");
        // each time it was looked at asleep (3), then each waiting for the
        // thread (4), never the one said as the other: what was seen, not for
        // how long. A busy machine lets the look run a few times a second (CI's
        // macOS), and what was not seen is not said. (An event loop that begins
        // looks once at what is ready: a 4 before the first 3 is that.)
        let doing = said.lines().flat_map(|l| {
            let (_, rest) = l.split_once("\"doing\":[").unwrap();
            rest.split(']').next().unwrap().split(',')
        });
        let mut seen: Vec<&str> = doing.filter(|d| matches!(*d, "3" | "4")).collect();
        seen.dedup();
        let seen = seen.strip_prefix(&["4"]).unwrap_or(&seen);
        assert_eq!(seen, ["3", "4"], "{said}");
    }

    /// What a hook wrote in `dir` of the stores that are not sonde: each
    /// line's `[agent, host, at]`.
    fn gone(dir: &std::path::Path) -> Vec<[String; 3]> {
        let files = std::fs::read_dir(dir).unwrap().flatten();
        let said = files
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with("-elsewhere.places"));
        // (no JSON reader here: each value is what stands between its quotes)
        let of = |line: &str, key: &str| {
            let (_, rest) = line.split_once(&format!("\"{key}\":")).unwrap();
            rest.split('"').nth(1).unwrap().to_string()
        };
        said.flat_map(|p| {
            let text = std::fs::read_to_string(p).unwrap();
            text.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .map(|l| {
            let (_, e) = l.split_once("\"elsewhere\":").unwrap();
            ["agent", "host", "at"].map(|k| of(e, k))
        })
        .collect()
    }

    /// A client that names a store of its own sends sonde nothing: the hooks
    /// say which, at which line, once (52.0). Each skipped where its language
    /// (or boto3) is not here.
    #[test]
    fn a_client_that_sends_to_another_store_is_said_once_at_its_line() {
        let support = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support");
        let here = |cmd: &str, args: &[&str]| {
            (std::process::Command::new(cmd).args(args).output()).is_ok_and(|o| o.status.success())
        };
        for (cmd, args, file) in [
            ("python3", ["-c", "import boto3"], "elsewhere_check.py"),
            ("node", ["-e", ""], "elsewhere_check.mjs"),
        ] {
            if !here(cmd, &args) {
                eprintln!("skipped: {cmd} (or what it needs) is not here");
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let mut run = std::process::Command::new(cmd);
            run.arg(file).current_dir(&support);
            for (k, v) in caller_env(dir.path()).unwrap() {
                run.env(k, v);
            }
            run.env("AWS_ENDPOINT_URL", "http://127.0.0.1:11")
                .env("SONDE_PROGRAM", dir.path())
                .env("NO_PROXY", "127.0.0.1")
                .env("AWS_ACCESS_KEY_ID", "k")
                .env("AWS_SECRET_ACCESS_KEY", "s");
            let out = run.output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let said = gone(dir.path());
            let hosts: Vec<&str> = said.iter().map(|g| g[1].as_str()).collect();
            if cmd == "python3" {
                assert_eq!(hosts, ["127.0.0.1:9"], "{said:?}");
                assert!(said[0][0].starts_with("Boto3/"), "{said:?}");
                assert!(said[0][2].ends_with(" to"), "{said:?}");
            } else {
                assert_eq!(hosts, ["127.0.0.1:9", "127.0.0.1:3"], "{said:?}");
                assert!(said[0][0].contains("minio-js"), "{said:?}");
                assert!(said[0][2].contains(":9 "), "{said:?}");
            }
            assert!(said.iter().all(|g| g[2].contains(file)), "{said:?}");
        }
    }

    #[test]
    fn a_windows_path_keeps_its_backslashes_in_node_options() {
        // node unescapes inside quotes: each backslash is written twice
        assert_eq!(
            node_quoted(r"C:\Users\me\tmp\sonde-caller.cjs").as_deref(),
            Some(r#""C:\\Users\\me\\tmp\\sonde-caller.cjs""#)
        );
        assert_eq!(
            node_quoted("/tmp/with space/h.cjs").as_deref(),
            Some("\"/tmp/with space/h.cjs\"")
        );
        assert_eq!(node_quoted("/tmp/a\"b/h.cjs"), None);
    }
}
