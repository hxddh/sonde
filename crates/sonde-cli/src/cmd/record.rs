//! Recording: what `sonde run`, `run --listen` and the tour share (the
//! recording's arguments, the proxy started, a run's summary). Each
//! command is a module of its own, named here as it was.

use sonde_analysis::program::money_text;
use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use reqlog::{Record, RequestLog};
use sonde_analysis::profile::{Profile, RequestPrices};
use sonde_analysis::project::Project;
use sonde_analysis::run::{RunHeader, RunWriter};
use sonde_analysis::view::Analysis;
use sonde_core::Sonde;
use sonde_core::guard::human_bytes;
use sonde_proxy::{Policy, Proxy, ProxyConfig};

use crate::output;

pub use super::check::{CheckArgs, check};
pub use super::run::{RunArgs, run};
pub use super::show::{ShowArgs, show, summary_on_stderr};

#[derive(Args, Clone)]
pub struct Recording {
    /// The endpoint requests go to (default: --url, or the only one
    /// configured); `demo` is the built-in store.
    #[arg(long, short = 'e')]
    pub(super) endpoint: Option<String>,
    /// What the program may do to the store: `allow` lets everything
    /// through; `no-delete` refuses deletes, aborts and changes to lifecycle
    /// rules, bucket policies and versioning, but for what the recording
    /// made (writes go through); `read-only` lets only GET and HEAD through.
    /// Default: `[record] policy` in sonde.toml, else allow, and no-delete
    /// for --trial.
    #[arg(long, value_name = "POLICY", value_parser = ["allow", "no-delete", "read-only"])]
    pub(super) policy: Option<String>,
    /// The run's file (default: a new file in the data directory's runs/).
    #[arg(long, short = 'o')]
    pub(super) out: Option<PathBuf>,
    /// Serve TLS too, for SDKs that require it: AWS_ENDPOINT_URL is https,
    /// and the program is given a certificate made on the first run to trust
    /// (AWS_CA_BUNDLE, SSL_CERT_FILE, NODE_EXTRA_CA_CERTS). Also `tls` under
    /// `[record]` in sonde.toml.
    #[arg(long)]
    pub(super) tls: bool,
}

pub(super) struct Started {
    pub(super) proxy: Proxy,
    pub(super) log: RequestLog,
    pub(super) writer: Arc<RunWriter>,
    pub(super) path: PathBuf,
}

/// A trial run: the scenario it is put through, the clean run it is a trial
/// of, and the file it is recorded to.
pub(super) struct Under {
    pub(super) scenario: sonde_proxy::fault::Scenario,
    pub(super) of: String,
    pub(super) path: PathBuf,
    /// Its place (`{trial}`, SONDE_TRIAL): the scenario's name unless said.
    pub(super) place: Option<String>,
    /// The write its program is ended at.
    pub(super) crash: Option<Arc<sonde_proxy::crash::Crash>>,
    /// The request refused for good.
    pub(super) aim: Option<Arc<sonde_proxy::fault::Aim>>,
    /// The longest its program may run.
    pub(super) limit: Option<std::time::Duration>,
    /// No trial: the run before it once more, to confirm its time.
    pub(super) again: bool,
}

impl Under {
    /// The run's name: its place's.
    pub(super) fn name(&self) -> &str {
        self.place.as_deref().unwrap_or(&self.scenario.name)
    }
}

/// What a recording is of, beside its command: the name the program goes
/// by, and the trial it is, if it is one.
#[derive(Default)]
pub(super) struct Of<'a> {
    pub(super) name: Option<String>,
    pub(super) under: Option<&'a Under>,
    /// What the runs before it made (a trial's clean run): no-delete lets
    /// it be removed.
    pub(super) made: Option<Arc<sonde_proxy::Made>>,
    /// A trial follows (or this is one of its runs): no-delete by default.
    pub(super) trying: bool,
    /// Each request held so long (`--latency`).
    pub(super) latency_ms: Option<f64>,
}

impl Recording {
    /// The policy asked for: the flag's, else `[record] policy` of
    /// sonde.toml, else allow; a trial's runs, else no-delete (sonde's own
    /// faults could push a program down a path it would not take), but on the
    /// demo store: it is sonde's, made anew for each command, and a program
    /// that deletes what it wrote could not be tried there at all.
    fn policy(&self, trying: bool) -> anyhow::Result<Policy> {
        if let Some(p) = self.policy.as_deref().and_then(Policy::named) {
            return Ok(p);
        }
        let project = load_project(None)?;
        Ok(project.policy.unwrap_or(if trying {
            Policy::NoDelete
        } else {
            Policy::Allow
        }))
    }
}

pub(super) async fn start(
    s: &Arc<Sonde>,
    r: &Recording,
    listen: SocketAddr,
    command: Option<String>,
    allow_remote: bool,
) -> anyhow::Result<Started> {
    start_under(s, r, listen, command, allow_remote, &Of::default()).await
}

pub(super) async fn start_under(
    s: &Arc<Sonde>,
    r: &Recording,
    listen: SocketAddr,
    command: Option<String>,
    allow_remote: bool,
    of: &Of<'_>,
) -> anyhow::Result<Started> {
    let under = of.under;
    let ep = super::endpoint_to_record(s, r.endpoint.as_deref()).await?;
    let demo = s
        .endpoint_config(&ep)
        .is_some_and(|e| sonde_core::demo::is_builtin(&e));
    let policy = r.policy(!demo && (of.trying || under.is_some_and(|u| !u.again)))?;
    let client = s.client(&ep)?;
    let cfg = client.config();
    let path = match (&under, &r.out) {
        (Some(u), _) => u.path.clone(),
        (None, Some(p)) => p.clone(),
        (None, None) => {
            let dir = s.paths().runs();
            std::fs::create_dir_all(&dir)?;
            let name = sonde_analysis::program::file_stem(of.name.as_deref(), command.as_deref())
                .unwrap_or_else(|| "proxy".into());
            sonde_analysis::run::fresh_path(
                &dir,
                &format!("{}-{name}", chrono::Local::now().format("%Y%m%d-%H%M%S")),
            )
        }
    };
    // a secret given as an argument (`--token …`, `PASSWORD=… cmd` under a
    // shell) never reaches the file, which CI keeps and uploads: the command
    // is kept as `share` scrubs it (D-410), by the whole argument (36.0); as
    // typed only here, beside the runs, to run it again (D-586)
    let typed = command.clone();
    let command = command.map(|c| sonde_analysis::program::scrub_command(&c));
    let mut header = RunHeader::new(&ep, cfg.endpoint.as_str(), &cfg.region, command);
    // the folder it was recorded in, a proxy left listening's too: `check`
    // holds it to that folder's sonde.toml (docs/cli.md, `--init`)
    if let Ok(dir) = std::env::current_dir() {
        header = header.ran_in(&dir);
    }
    header.name = of.name.clone().filter(|n| !n.trim().is_empty());
    // how it is recorded, for `show`'s verify to say again: a store named
    // for this run alone (`--url`) as it was reached, and the rules. A
    // file's path, never a credential.
    if ep == super::ADHOC
        && let Some(e) = s.endpoint_config(&ep)
    {
        header.path_style = e.path_style;
        header.ca_file = e.ca_file.as_deref().map(|p| {
            std::path::absolute(p)
                .unwrap_or_else(|_| p.to_path_buf())
                .to_string_lossy()
                .into_owned()
        });
    }
    header.tls = r.tls;
    header.latency_ms = of.latency_ms;
    header.policy = Some(policy.name().into());
    // a run recorded again starts with no verdict of its last recording
    if under.is_none() {
        sonde_analysis::trial::remove(&path);
    }
    if let Some(u) = under {
        header.scenario = Some(u.scenario.name.clone());
        header.trial_of = Some(u.of.clone());
    }
    // what the program's run before found of its timing alone (found again
    // down to half its threshold) and offered its pool, as the app's Run
    // reads them: from the runs folder, else the folder `-o` writes to
    let (runs, out) = (
        s.paths().runs(),
        r.out.as_deref().map(sonde_analysis::fixloop::folder_of),
    );
    let mut folders = vec![runs.as_path()];
    folders.extend(out.as_deref());
    sonde_analysis::fixloop::hold(&mut header, &folders);
    // under no-delete a program may remove what it made (a trial's runs
    // share its clean run's)
    let made = of.made.clone().unwrap_or_default();
    // (a convenience: a runs folder that cannot be written to keeps the
    // recording going, said; 37.0: the run failed before it began)
    if let Some(t) = &typed
        && let Err(e) = sonde_analysis::typed::keep(&s.paths().runs(), &header, t, &path)
    {
        eprintln!(
            "sonde: the command as typed is not kept ({e}): a run again from this run's file is refused, its command hides a value"
        );
    }
    // not whole until it ends whole ([`sonde_analysis::run::finish`]): a
    // sonde stopped as it records leaves it said so
    header.incomplete = true;
    let writer = Arc::new(RunWriter::create(&path, &header)?);
    // a run written elsewhere is listed with the data directory's (`run`'s
    // recording under a name of its own is, once it is put in its place)
    let staged = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(".recording"));
    if under.is_none() && r.out.is_some() && !staged {
        sonde_analysis::index::note_elsewhere(&s.paths().runs(), &path);
    }
    let log = RequestLog::new(4096);
    log.set_sink(Some(writer.clone()));
    let tls = if r.tls {
        let dir = s.paths().data_dir.join("tls");
        let made = sonde_proxy::tls::Tls::load_or_make(&dir)
            .map_err(|e| anyhow::anyhow!("cannot make the endpoint's certificate: {e}"))?;
        Some(Arc::new(made))
    } else {
        None
    };
    let proxy = Proxy::start(
        client,
        log.clone(),
        ProxyConfig {
            listen,
            policy,
            allow_remote,
            faults: under.map(|u| {
                Arc::new(sonde_proxy::fault::Faults::new(&u.scenario).aimed(u.aim.clone()))
            }),
            tls,
            made,
            crash: under.and_then(|u| u.crash.clone()),
            latency: of
                .latency_ms
                .map(|ms| std::time::Duration::from_secs_f64(ms / 1000.0)),
            ..Default::default()
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!("cannot listen on {listen}: {e}"))?;
    Ok(Started {
        proxy,
        log,
        writer,
        path,
    })
}

/// Who sent a run's requests, as its head line says it: the SDK most did
/// (" from boto3 1.34"); an import (or a recording with no command) from
/// several callers (an import's principals) says how many (the profile keeps
/// the busiest 12: `12+` when it left some out, `cut`).
pub(super) fn from_whom(
    sdk: Option<&str>,
    header: &RunHeader,
    callers: usize,
    cut: bool,
) -> String {
    let no_program = header
        .command
        .as_deref()
        .is_none_or(|c| c.starts_with("imported from "));
    if no_program && callers > 1 {
        let n = if cut {
            format!("{callers}+")
        } else {
            callers.to_string()
        };
        return format!(" from {n} callers");
    }
    sdk.map(|s| format!(" from {s}")).unwrap_or_default()
}

/// The folder a run is in, where its program's runs are kept.
pub(super) fn runs_dir(run: &std::path::Path) -> PathBuf {
    match run.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Prints records as they arrive until the task is aborted.
pub(super) fn follow(log: &RequestLog, to_stderr: bool) -> tokio::task::JoinHandle<()> {
    let mut rx = log.subscribe();
    let log = log.clone();
    let color = if to_stderr {
        std::io::stderr().is_terminal()
    } else {
        std::io::stdout().is_terminal()
    };
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(id) => {
                    if let Some(r) = log.get(id) {
                        let line = timeline_line(&r, color);
                        if to_stderr {
                            eprintln!("{line}");
                        } else {
                            println!("{line}");
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            }
        }
    })
}

pub(super) fn paint(s: &str, code: &str, color: bool) -> String {
    if color {
        sonde_fmt::colour(code, s)
    } else {
        s.to_string()
    }
}

/// One request on one line: time, status, latency, bytes, operation, target.
pub fn timeline_line(r: &Record, color: bool) -> String {
    let time = r
        .time
        .with_timezone(&chrono::Local)
        .format("%H:%M:%S%.3f")
        .to_string();
    let refused = r
        .response_headers()
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("x-sonde-proxy"));
    let miss = sonde_analysis::summary::is_miss(r);
    let status = match r.status {
        _ if refused => paint("BLOCK", "33", color),
        _ if miss => paint("404", "2", color),
        Some(s) if s >= 500 => paint(&s.to_string(), "31", color),
        Some(s) if s >= 400 => paint(&s.to_string(), "33", color),
        Some(s) => paint(&s.to_string(), "2", color),
        None => paint("ERR", "31", color),
    };
    let upload = matches!(r.method.as_str(), "PUT" | "POST");
    let bytes = match (r.request_bytes.get(), r.response_bytes.get()) {
        (Some(up), _) if up > 0 || (upload && !r.is_error()) => format!("↑{}", human_bytes(up)),
        (_, Some(down)) if down > 0 && !r.is_error() => format!("↓{}", human_bytes(down)),
        _ => String::new(),
    };
    let target = match (&r.bucket, &r.key) {
        (Some(b), Some(k)) => format!("{b}/{k}"),
        (Some(b), None) => format!("{b}/"),
        _ => "/".into(),
    };
    let conditions = r.request_headers().iter().filter_map(|h| {
        let n = h.name.to_ascii_lowercase();
        (n.starts_with("if-") || n == "x-amz-copy-source-if-match")
            .then(|| format!("{n}: {}", h.value))
    });
    let detail = r
        .query()
        .iter()
        .filter(|(k, _)| {
            matches!(
                k.as_str(),
                "prefix" | "partNumber" | "start-after" | "continuation-token"
            )
        })
        .map(|(k, v)| {
            if k == "continuation-token" {
                "next page".to_string()
            } else {
                format!("{k}={v}")
            }
        })
        .chain(conditions)
        .collect::<Vec<_>>()
        .join("  ");
    // pad outside the paint: escape codes have no width
    let pad = " ".repeat(5usize.saturating_sub(visible_len(r, refused)));
    let latency = format!("{:.0} ms", sonde_analysis::signals::took_ms(r));
    let mut line = format!(
        "{}  {status}{pad}  {latency:>7}  {bytes:>10}  {:<24} {target}",
        paint(&time, "2", color),
        r.kind,
    );
    if !detail.is_empty() {
        line.push_str(&paint(&format!("  {detail}"), "2", color));
    }
    if let Some(e) = &r.rare().transport_error {
        line.push_str(&paint(&format!("  {e}"), "31", color));
    } else if r.is_error()
        && !miss
        && let Some(code) = r.rare().error_body.as_deref().and_then(|b| {
            let start = b.find("<Code>")? + 6;
            Some(&b[start..start + b[start..].find("</Code>")?])
        })
    {
        line.push_str(&paint(&format!("  {code}"), "33", color));
    }
    line
}

fn visible_len(r: &Record, refused: bool) -> usize {
    match r.status {
        _ if refused => 5,
        Some(s) => s.to_string().len(),
        None => 3,
    }
}

/// The prices of a run on `endpoint`: the ones the app shows.
pub fn request_prices_for(s: &Sonde, endpoint: &str) -> RequestPrices {
    let p = s.prices_for(endpoint);
    RequestPrices {
        per_1000_writes: p.per_1000_writes,
        per_1000_reads: p.per_1000_reads,
        per_1000_lists: p.per_1000_lists,
        currency: p.currency,
        per_gib_out: p.per_gib_out,
        egress: p.egress,
        per_gib_month: p.per_gib_month,
    }
}

/// Under this many requests a run's summary has no table of its kinds: a
/// run of a few requests reads whole on its head line, and every row of the
/// table would be a percentile of one or two requests (`--all` shows it).
pub(super) const FEW_KINDS: u64 = 10;

/// The kinds of request, in one table: how many, how many failed, how long
/// 95% took at most, the run's waiting and cost that were theirs. `all`
/// adds the median and the slowest, and every kind. Times not recorded (a
/// CloudTrail import) are "—"; so is the waiting of a log timed to the
/// second (`whole_seconds`), whose requests sonde spread over it.
pub(super) fn kinds_table(
    p: &Profile,
    all: bool,
    whole_seconds: bool,
    priced: bool,
) -> Vec<String> {
    use sonde_analysis::summary::FEW;
    if p.groups.is_empty() {
        return Vec::new();
    }
    const ROWS: usize = 8;
    let shown = if all { p.groups.len() } else { ROWS };
    // a percentile of a handful of requests is one of them: marked, when
    // others are of more
    let few = |g: &sonde_analysis::profile::Group| g.requests < FEW as usize;
    let mark = p.groups.iter().any(few) && !p.groups.iter().all(few);
    let timed = p.groups.iter().any(|g| g.max_ms > 0.0);
    let time = |ms: f64, star: &str| {
        if timed {
            format!("{}{star}", output::duration(ms))
        } else {
            "—".to_string()
        }
    };
    let rows: Vec<Vec<String>> = p
        .groups
        .iter()
        .take(shown)
        .map(|g| {
            let star = if mark && few(g) { "*" } else { "" };
            let mut row = vec![
                if g.missed {
                    format!("{} (not found)", g.kind)
                } else {
                    g.kind.clone()
                },
                output::grouped(g.requests as u64),
                if g.errors > 0 && !g.missed {
                    output::grouped(g.errors as u64)
                } else {
                    String::new()
                },
                time(g.p95_ms, star),
                if timed && !whole_seconds {
                    format!(
                        "{} ({})",
                        output::duration(g.waited_ms),
                        share_text(g.share)
                    )
                } else {
                    "—".to_string()
                },
            ];
            if priced {
                let share = if p.cost.amount > 0.0 {
                    g.cost / p.cost.amount
                } else {
                    0.0
                };
                row.push(share_text(share));
            }
            if all {
                row.push(time(g.p50_ms, star));
                row.push(time(g.max_ms, ""));
            }
            row
        })
        .collect();
    let mut heads = vec!["kind", "requests", "errors", "p95", "waiting"];
    if priced {
        heads.push("cost");
    }
    if all {
        heads.extend(["p50", "max"]);
    }
    let mut out = vec![output::table(&heads, &rows).to_string()];
    if p.groups.len() > shown {
        let more = p.groups.len() - shown;
        out.push(format!(
            "  … and {more} more {} of request (`--all` lists them)",
            if more == 1 { "kind" } else { "kinds" }
        ));
    }
    // said only of a star the table shows: no times (CloudTrail), none
    if mark && timed && p.groups.iter().take(shown).any(few) {
        out.push(format!("  * of fewer than {FEW} requests"));
    }
    out
}

/// The store a run was recorded against, as `sonde run` is told it again:
/// `--url URL` (a run against a URL given so, its query left
/// out; with `--path-style` and `--ca-file FILE` when it was reached so),
/// else `-e NAME`. None for a run of no endpoint (an import).
pub(super) fn store_args(h: &RunHeader) -> Option<String> {
    if let Some(ms) = h.latency_ms {
        return Some(format!("-e {} --latency {ms}", h.endpoint));
    }
    match h.endpoint.as_str() {
        "" => None,
        // where the AWS default chain went, nothing configured: its URL,
        // which a script must name (36.0: `-e aws`, an endpoint no one has)
        super::AWS_DEFAULT if h.url.contains(".amazonaws.com") => Some(format!(
            "--url {}",
            sonde_analysis::program::shell_join(&[super::check::url_shown(&h.url)])
        )),
        super::ADHOC => {
            let url = super::check::url_shown(&h.url);
            (!url.is_empty()).then(|| {
                let mut args = format!("--url {}", sonde_analysis::program::shell_join(&[url]));
                if h.path_style {
                    args.push_str(" --path-style");
                }
                if let Some(ca) = h.ca_file.as_deref().filter(|c| !c.is_empty()) {
                    args.push_str(" --ca-file ");
                    args.push_str(&sonde_analysis::program::shell_join(&[ca.into()]));
                }
                args
            })
        }
        e => Some(format!(
            "-e {}",
            sonde_analysis::program::shell_join(&[e.into()])
        )),
    }
}

pub(super) fn print_summary(
    records: &[Record],
    endpoint: &str,
    path: &Path,
    color: bool,
    prices: &RequestPrices,
    stdout: bool,
) {
    // (a run just recorded: its times are its own)
    let header = RunHeader::new(endpoint, "", "", None);
    let analysis = Analysis::of_records(&header, records, prices);
    print_summary_of(
        &analysis,
        &header,
        path,
        color,
        stdout,
        false,
        None,
        Says::Plan,
        None,
    );
}

/// What the figures say past the head line, when it is much: the time
/// failed attempts took before their retries, and bytes read again.
pub(super) fn notable_lines(a: &Analysis) -> Vec<String> {
    let mut out = Vec::new();
    let e = &a.signals.errors;
    let wall = a.summary.wall_ms();
    if let Some(ms) = e.failed_ms
        && ms >= 100.0
        && ms >= wall * 0.05
    {
        out.push(format!(
            "retries: the attempts that failed took {} before they were sent again",
            output::duration(ms)
        ));
    }
    if let Some(n) = a.signals.bytes.read_again
        && n >= 1 << 20
        && n * 10 >= a.summary.bytes_down
    {
        out.push(format!(
            "read {} again: ranges that overlap, or objects read whole more than once",
            sonde_fmt::bytes(n)
        ));
    }
    out
}

/// How much of a run's summary is said.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Says {
    /// The whole plan (`show`, the tour, an import).
    Plan,
    /// What changed since the program's run before (`run` again): the plan
    /// when there is none to compare with.
    Changes,
    /// The head line alone (a trial's clean run: its verdicts follow).
    Head,
}

/// Said of a run nothing was found in: with what went wrong in it all the
/// same (56.0), so that no run with failures reads as a clean one.
fn nothing(a: &Analysis, header: &RunHeader) -> String {
    let n = |n: usize, one: &str| output::count(n, one);
    let mut wrong = Vec::new();
    let gave_up = a.signals.errors.gave_up as usize;
    if gave_up > 0 {
        wrong.push(format!("{} failed for good", n(gave_up, "request")));
    }
    if a.summary.misses > 0 {
        let misses = a.summary.misses as usize;
        wrong.push(format!("{} found nothing", n(misses, "request")));
    }
    if let Some(x) = header.program_exit.filter(|x| *x != 0) {
        wrong.push(format!("the program exited with {x}"));
    }
    if wrong.is_empty() {
        return "no finding: its requests were checked, not whether its data is right".into();
    }
    format!(
        "no finding, but {}: whether the program meant it is not known from its requests",
        wrong.join(", ")
    )
}

/// Whether nothing was found in a run (what a trial did not survive is said
/// under its faults), and it is one to have judged: a program's own requests,
/// ended, and judged by nobody yet.
fn unjudged(a: &Analysis, header: &RunHeader, path: &Path) -> bool {
    a.diagnoses.is_empty()
        && !(a.observations.iter()).any(|o| o.kind == sonde_analysis::trial::TRIAL)
        && a.limit.as_ref().is_none_or(|l| l.kind != "failed")
        && a.summary.requests > 0
        && a.unreachable.is_none()
        && a.injected.is_empty()
        && header.command.is_some()
        && !header.incomplete
        && sonde_analysis::review::load(path).is_none()
}

/// What a run amounts to, in one fixed shape for `run`, `show` and
/// the tour: the head line (requests, operations, the SDK, the store, the
/// time, the waiting and the cost), the findings (each with its saving, its
/// line of code and its fix), what acting on them would leave, where its time
/// went, one table of the kinds of request, and the change since the
/// program's run before (or the run asked for: `since`'s `true`). `all` adds
/// the signals over the run and their tables. A run again (`Says::Changes`
/// with a run before to compare) says the head line, the change and where its
/// time went alone; `Says::Head` the head line alone.
#[allow(clippy::too_many_arguments)]
pub(super) fn print_summary_of(
    a: &Analysis,
    header: &RunHeader,
    path: &Path,
    color: bool,
    stdout: bool,
    all: bool,
    since: Option<(&sonde_analysis::fixloop::SinceLast, bool)>,
    says: Says,
    again: Option<&str>,
) {
    // `sonde show` answers on stdout; run keeps stdout for the program's own output
    let say = |line: String| {
        if stdout {
            println!("{line}")
        } else {
            eprintln!("{line}")
        }
    };
    let s = &a.summary;
    let p = &a.profile;
    // where its time went, unless what limits the run is the program's own
    // work: its line says that share and time already (38.0 said it twice)
    let limit_is_program = a.limit.as_ref().is_some_and(|l| l.kind == "program");
    // (nor where its bar is drawn, each part of it with its time: 51.1 said
    // the waiting in three lines)
    let drawn = a.why.whole.is_some() && s.program_ms.is_some();
    let time = (a.time.as_ref()).filter(|_| !limit_is_program && !drawn);
    // operations said when they are not the requests again (nor nearly)
    let mut head = output::count(s.requests as usize, "request");
    if a.episodes.len() * 100 < s.requests as usize * 99 {
        head.push_str(&format!(
            " ({})",
            output::count(a.episodes.len(), "operation")
        ));
    }
    head.push_str(&from_whom(
        a.sdk.as_deref(),
        header,
        a.profile.callers.len(),
        a.profile.callers_cut,
    ));
    head.push_str(&format!(
        " to {} in {}",
        header.endpoint,
        output::duration(sonde_analysis::profile::run_ms(s.program_ms, p))
    ));
    // no program's time (an import, a replay): the requests' span, named
    // once, here; every share of the run is said of it (the time account
    // names it itself)
    if s.program_ms.is_none() && time.is_none() {
        head.push_str(" (first request to last)");
    }
    // (spread over whole seconds by sonde, waiting would be sonde's guess)
    // (the time account below says it, when there is one)
    // (what of it the store was waited for, where that is known)
    let waiting = a.time.as_ref().map_or(p.waiting_ms, |t| t.waiting_ms);
    if waiting > 0.0 && !header.whole_seconds && time.is_none() && !drawn {
        head.push_str(&format!(", waiting {}", output::duration(waiting)));
    }
    // (under a cent the table's shares say it)
    if p.cost.amount >= sonde_analysis::program::CENT {
        head.push_str(&format!(
            ", cost ≈ {}",
            money_text(p.cost.amount, &p.cost.currency)
        ));
    }
    // a month of it: a log at its rate, a program at its runs a month
    if let Some(m) = &a.month
        && m.cost >= sonde_analysis::program::CENT
    {
        let rate = match m.from {
            "log" => "at this rate".to_string(),
            _ if m.times.fract() == 0.0 => {
                format!("at {} runs a month", output::grouped(m.times as u64))
            }
            _ => format!("at {} runs a month", m.times),
        };
        head.push_str(&format!(
            " · ≈ {} a month {rate}",
            money_text(m.cost, &m.currency)
        ));
    }
    if s.errors > 0 {
        // every failed attempt, and how many the program gave up on (what
        // `check`'s `max-errors` counts): 50 503s retried into 200s are 50
        // errors, none given up
        let gave_up = a.signals.errors.gave_up;
        let of = match gave_up {
            0 => " (all retried)".to_string(),
            // every one of them, too: the count `max-errors` holds
            n => format!(" ({} given up)", output::grouped(n as u64)),
        };
        head.push_str(&format!(
            " · {}",
            paint(
                &format!("{}{of}", output::count(s.errors as usize, "error")),
                "33",
                color
            )
        ));
    }
    if s.misses > 0 {
        head.push_str(&format!(" · {} not found", output::grouped(s.misses)));
    }
    // sonde was stopped as it recorded it, or requests were not written
    if header.incomplete {
        head.push_str(&format!(" · {}", paint("incomplete", "33", color)));
    }
    say(format!("\n{}", paint(&head, "1", color)));
    // a store never reached: why, and where to look, before anything else
    if let Some(why) = &a.unreachable {
        let why = sonde_analysis::signals::unreachable_said(why, &header.endpoint);
        say(format!("  {}", paint(&why, "33", color)));
    }
    // what the program sent where sonde was not: this run is not all of it
    for g in a.elsewhere.iter().filter(|_| stdout || s.requests > 0) {
        say(format!("  {}", paint(&g.text, "33", color)));
    }
    if says == Says::Head {
        return;
    }
    // where its time went, said once what was found is: a run is read for what
    // to change (51.1; its first finding was at its tenth line)
    let mut spent: Vec<String> = Vec::new();
    // what limits it: the one thing most of its time went to (a run
    // timed to the second says why it cannot tell on its time line, below);
    // every request failed, why in its place (a store never reached is
    // said above)
    if let Some(l) = a
        .limit
        .as_ref()
        .filter(|l| !matches!(l.why, Some("untimed" | "unreachable")))
    {
        if l.kind == "failed" && l.why.is_some() {
            say(format!("  {}", paint(&l.text, "33", color)));
        } else {
            // (the demo store's caveat goes with the time line, or here without it)
            let caveat = match (&a.time, time) {
                (Some(t), None) if t.indicative => {
                    sonde_analysis::phrase::p("time.indicative", &[]).en()
                }
                _ => String::new(),
            };
            spent.push(format!("  {}{caveat}", paint(&l.text, "1", color)));
        }
    }
    // a run again, against the program's run before: what changed
    let changes = (says == Says::Changes)
        .then_some(since)
        .flatten()
        .filter(|(s, _)| super::fixloop::comparable(s));
    if let (None, Some(line)) = (changes, p.cost.line()) {
        spent.push(format!("  {line}"));
    }
    // where its time went: the program's own, the round trips, the bytes
    if let Some(t) = time {
        spent.push(format!("  {}", t.text));
    }
    // what the program did itself, and the run at a store's distance
    if says == Says::Plan || all {
        for line in why_lines(a, color) {
            spent.push(format!("  {line}"));
        }
    } else if let Some(w) = &a.why.whole {
        // (after a run, its bar and what is in it: the rest is `show`'s)
        let lines = super::whole::lines(w, color);
        for line in lines.into_iter().skip(1) {
            spent.push(format!("  {line}"));
        }
    }
    if says == Says::Plan {
        for line in notable_lines(a) {
            spent.push(format!("  {line}"));
        }
    }
    // a trial's faults are sonde's doing: said before the figures they are in
    if !a.injected.is_empty() {
        say(format!(
            "  a trial{}: {} met a fault sonde injected, so the errors and retries here are the trial's, not the store's",
            header
                .scenario
                .as_deref()
                .map(|s| format!(" under {s}"))
                .unwrap_or_default(),
            output::count(a.injected.len(), "request")
        ));
    }
    if header.whole_seconds {
        // where in its second a request began is not known
        spent.push("  its times are to the second (an imported log): a second's requests are spread over it in the log's order, and how many were in flight at once, and so the waiting, is not known".into());
    }
    if let Some((since, asked)) = changes {
        for line in super::fixloop::since_lines(since, asked, Some(a), color) {
            say(line);
        }
        spent.into_iter().for_each(&say);
        say_refused(s, color, &say);
        // (the plan is the run's diagnoses: none, no plan to point at)
        let plan = if a.diagnoses.is_empty() {
            ""
        } else {
            " (the whole plan: sonde show)"
        };
        say(paint(&format!("run: {}{plan}", path.display()), "2", color));
        return;
    }
    for line in super::fixloop::diagnosis_lines(a, all, color) {
        say(line);
    }
    // the list's total: acting on all of them, at once (one says it already)
    let saving = a
        .diagnoses
        .iter()
        .filter(|d| !d.saving_text.is_empty())
        .count();
    if let Some(w) = a.what_if.as_ref().filter(|_| saving > 1) {
        say(paint(&w.line(a.month.as_ref()), "32", color));
        if let Some(line) = super::fixloop::replayed(
            w.simulated.as_ref(),
            w.waiting_ms.map(|(was, now)| was - now + w.work_ms),
            a,
        ) {
            say(paint(&format!("  {line}"), "2", color));
        }
    }
    // no finding is no word on what the data means: said, and who can tell
    if unjudged(a, header, path) {
        let run = sonde_analysis::program::shell_join(&[path.to_string_lossy().into_owned()]);
        say(paint(
            &format!(
                "  {}. An agent can judge that: `sonde review {run} --with \"claude -p\"`",
                nothing(a, header)
            ),
            "2",
            color,
        ));
    }
    spent.into_iter().for_each(&say);
    // whether a table takes several writers: said of each, once (one that
    // takes one alone is among what the run takes for granted)
    if let Some(p) = &a.why.publishing {
        for t in &p.tables {
            if t.guard != sonde_analysis::tables::Guard::None {
                say(format!("  {}", t.text));
            }
        }
    }
    // what it takes for granted: no mistake, and no finding
    if let Some(x) = (a.why.premises.as_ref()).filter(|x| !x.premises.is_empty()) {
        const SAID: usize = 3;
        say(format!("  {}:", x.text));
        let said = if all { x.premises.len() } else { SAID };
        for line in (x.premises.iter().take(said)).flat_map(|x| super::whole::premise(x, color)) {
            say(format!("  {line}"));
        }
        let more = x.premises.len().saturating_sub(said) + x.more;
        if more > 0 {
            say(paint(
                &format!("  … and {more} more: sonde show --by premise"),
                "2",
                color,
            ));
        }
    }
    // where the slowest requests' time went (--all), and a prefix near
    // throttling (each one with --all)
    if all && let Some(t) = &a.tail {
        say(format!("  {}", t.text));
    }
    for h in a
        .headroom
        .iter()
        .filter(|h| all || sonde_analysis::depth::near(h))
    {
        say(paint(&format!("  {}", h.text), "33", color));
    }
    // (shares of under a cent nobody acts on: no cost column)
    let priced = p.cost.amount >= sonde_analysis::program::CENT
        || a.month
            .as_ref()
            .is_some_and(|m| m.cost >= sonde_analysis::program::CENT);
    // a handful of requests: the head line says them, a table of a
    // percentile of each kind's two or three is no help ([`FEW_KINDS`])
    let grouped = a.why.kinds.iter().any(|k| k.requests > k.count);
    if grouped && (all || s.requests >= FEW_KINDS) {
        for line in operations_table(&a.why) {
            say(line);
        }
    }
    if all || (s.requests >= FEW_KINDS && !grouped) {
        for line in kinds_table(p, all, header.whole_seconds, priced) {
            say(line);
        }
    }
    // who in the program sent what (--all: one table by default), with two
    // callers or more
    if let Some(l) = a.ledger.as_ref().filter(|l| all && l.callers.len() > 1) {
        for line in ledger_table(l, priced, &p.cost.currency) {
            say(line);
        }
    }
    for (what, n) in &s.error_codes {
        let refused = refused_lines(s, *n);
        if what == "refused by sonde" && !refused.is_empty() {
            for line in refused {
                say(paint(&line, "33", color));
            }
        } else {
            say(format!("  {} × {what}", output::grouped(*n)));
        }
    }
    if all {
        let mut signals = a.signals.clone();
        if header.whole_seconds {
            signals.in_flight.peak = 0;
        }
        for line in sonde_analysis::signals::text(&signals, color).lines() {
            say(line.to_string());
        }
    }
    // (a run just made that recorded nothing says so once, with what to do)
    if let Some((since, asked)) = since.filter(|(s, _)| stdout || !s.empty) {
        for line in super::fixloop::since_lines(since, asked, None, color) {
            say(line);
        }
    }
    say(paint(&format!("run: {}", path.display()), "2", color).to_string());
    // a fix made, and nothing yet to keep it: the step that holds it in CI
    if let Some((since, _)) = since
        && says == Says::Changes
        && !stdout
        && header.endpoint != "demo"
        && since
            .findings
            .iter()
            .any(|f| f.state == sonde_analysis::fixloop::State::Fixed)
        && header
            .cwd
            .as_deref()
            .and_then(|d| sonde_analysis::code::local_dir(Path::new(d)))
            .is_some_and(|d| sonde_analysis::project::find(&d).is_none())
    {
        say(paint(
            "next: `sonde check --init` writes a sonde.toml this run passes: CI then fails a run that brings what was fixed back",
            "2",
            color,
        ));
    }
    // a program's first run with a plan: the step that closes the loop
    // (not of a run cut short: what it did not get to is not in its plan)
    if says == Says::Changes && !stdout && !a.diagnoses.is_empty() && !header.incomplete {
        // a run written with `-o`: the command that writes the next file
        // beside it (the same command would find this one there)
        let next = match again {
            Some(cmd) => format!(
                "next: make the change above, then run `{cmd}`: sonde says what it fixed and what it saved"
            ),
            None => "next: make the change above, then run the same command again: sonde says what it fixed and what it saved".to_string(),
        };
        say(paint(&next, "2", color));
    }
}

/// What of a run its requests alone do not say ([`sonde_analysis::why`]):
/// its own time as computing and waiting, the lines most of it passed at,
/// the run at a store's distance.
fn why_lines(a: &Analysis, color: bool) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(w) = &a.why.whole {
        out.extend(super::whole::lines(w, color));
    } else if let Some(o) = &a.why.own {
        let mut line = o.text.clone();
        let mut lines: Vec<_> = a.why.lines.iter().collect();
        lines.sort_by(|x, y| y.own_ms.total_cmp(&x.own_ms));
        let at: Vec<String> = lines
            .iter()
            .filter(|l| l.own_ms * 10.0 >= o.ms)
            .take(2)
            .map(|l| format!("{} ({})", l.place, output::duration(l.own_ms)))
            .collect();
        if !at.is_empty() {
            line.push_str(&format!(" · at {}", at.join(", ")));
        }
        out.push(line);
    }
    if let Some(p) = a.why.paths.as_ref().filter(|p| p.phrases.len() > 1) {
        out.push(p.text.clone());
    }
    if let Some(s) = &a.why.at_store {
        out.push(format!("{} (modelled)", s.text));
    }
    out
}

/// The operations the default table has.
const MOST_OPERATIONS: usize = 5;

/// The run's operations by what they are, each a line: how many, what one
/// takes, how much of it is its table's log and how much was read before;
/// then how one grows.
fn operations_table(w: &sonde_analysis::why::Why) -> Vec<String> {
    let kinds = &w.kinds[..w.kinds.len().min(MOST_OPERATIONS)];
    let share = |n: usize, of: usize| match n {
        0 => String::new(),
        n => sonde_fmt::percent(n as f64 / of.max(1) as f64),
    };
    let rows: Vec<Vec<String>> = kinds
        .iter()
        .map(|k| {
            vec![
                k.text.clone(),
                output::grouped(k.requests as u64),
                match &k.growth {
                    Some(g) => format!("{} → {}", g.first, g.last),
                    None if k.most_requests > k.median_requests => {
                        format!("{} (most {})", k.median_requests, k.most_requests)
                    }
                    None => k.median_requests.to_string(),
                },
                output::duration(k.median_ms),
                k.metadata
                    .map(|m| share(m.requests, k.requests))
                    .unwrap_or_default(),
                share(k.again_requests, k.requests),
            ]
        })
        .collect();
    let mut heads = vec!["operations", "requests", "each", "median time"];
    heads.extend(["log and metadata", "read before"]);
    // (a column nothing is in is left out)
    let keep: Vec<usize> = (0..heads.len())
        .filter(|c| rows.iter().any(|r| !r[*c].is_empty()))
        .collect();
    let of = |r: &[String]| keep.iter().map(|c| r[*c].clone()).collect::<Vec<_>>();
    let heads: Vec<&str> = keep.iter().map(|c| heads[*c]).collect();
    let rows: Vec<Vec<String>> = rows.iter().map(|r| of(r)).collect();
    let mut out: Vec<String> = output::table(&heads, &rows)
        .lines()
        .map(String::from)
        .collect();
    out.extend(kinds.iter().filter_map(|k| {
        Some(format!(
            "  {}: {} (modelled)",
            k.text,
            k.growth.as_ref()?.text
        ))
    }));
    out
}

/// The run's ledger by caller ([`sonde_analysis::depth::Ledger`]) as a
/// table: requests, bytes each way, their part of the waiting (attributed),
/// errors, cost from a cent, the findings that name each.
fn ledger_table(l: &sonde_analysis::depth::Ledger, priced: bool, currency: &str) -> Vec<String> {
    let rows: Vec<Vec<String>> = l
        .callers
        .iter()
        .map(|c| {
            let mut row = vec![
                c.place.clone(),
                output::grouped(c.requests as u64),
                [(c.bytes_up, "↑"), (c.bytes_down, "↓")]
                    .iter()
                    .filter(|(n, _)| *n > 0)
                    .map(|(n, way)| format!("{} {way}", human_bytes(*n)))
                    .collect::<Vec<_>>()
                    .join(" "),
                output::duration(c.waited_ms),
                match c.errors {
                    0 => String::new(),
                    n => output::grouped(n as u64),
                },
            ];
            if priced {
                row.push(money_text(c.cost, currency));
            }
            row.push(match c.findings {
                0 => String::new(),
                n => n.to_string(),
            });
            row
        })
        .collect();
    let who = if l.requesters { "requester" } else { "caller" };
    let mut heads = vec![who, "requests", "bytes", "time (attributed)", "errors"];
    if priced {
        heads.push("cost");
    }
    heads.push("findings");
    let mut out = vec![String::new()];
    out.extend(output::table(&heads, &rows).lines().map(String::from));
    if l.cut {
        out.push(format!(
            "  the busiest {} of more (`show --by caller` splits them all)",
            l.callers.len()
        ));
    }
    out
}

/// What sonde refused of a run's requests, each reason a line: said by a run
/// again too (what changed leaves out the other errors, said as findings).
fn say_refused(s: &sonde_analysis::summary::Summary, color: bool, say: &dyn Fn(String)) {
    for (what, n) in &s.error_codes {
        if what == "refused by sonde" {
            for line in refused_lines(s, *n) {
                say(paint(&line, "33", color));
            }
        }
    }
}

/// `-o FILE` and a file there: refused (64) unless `--force`; in a folder
/// that is not there, refused. One rule for
/// every command that writes a file it is given (`run`, `import`, `share`).
pub(super) fn refuse_existing(out: &Path, force: bool) -> anyhow::Result<()> {
    refuse_existing_for(out, out, force)
}

/// [`refuse_existing`] of a file `-o asked` writes too (the tour's
/// `x-fixed.sonde`): the free name said is one beside what was asked.
pub(super) fn refuse_existing_for(out: &Path, asked: &Path, force: bool) -> anyhow::Result<()> {
    // (51.1 failed as it began to write, with the name of a hidden file of its own)
    if let Some(folder) = out.parent().filter(|p| !p.as_os_str().is_empty())
        && !folder.is_dir()
    {
        return Err(super::usage_hint(
            format!("-o {}: no folder {}", out.display(), folder.display()),
            "make the folder first, or -o a file in one that is there",
        ));
    }
    if !force && out.symlink_metadata().is_ok() {
        // (the file there is often the run a new one is to be compared
        // with: a name beside it keeps both)
        let free = super::show::free_beside(asked)
            .map(|p| {
                format!(
                    "; -o {} keeps it",
                    sonde_analysis::program::shell_join(&[p.to_string_lossy().into_owned()])
                )
            })
            .unwrap_or_default();
        return Err(super::usage_hint(
            format!(
                "-o {}: the file is there; --force writes over it{free}",
                out.display()
            ),
            format!("--force writes over it{free}"),
        ));
    }
    Ok(())
}

/// The requests sonde refused, named, a line for each reason: a policy's
/// with the flag that lifts it (`1 × refused by sonde's no-delete policy:
/// DeleteObject demo/old/report.csv (--policy allow lets it through)`), and
/// the rest (S3 Express, a path that names no bucket), which no flag lifts.
fn refused_lines(s: &sonde_analysis::summary::Summary, n: u64) -> Vec<String> {
    let mut reasons: Vec<(&str, Vec<&str>)> = Vec::new();
    for r in &s.refusals {
        match reasons.iter_mut().find(|(p, _)| *p == r.policy) {
            Some((_, named)) => named.push(&r.request),
            None => reasons.push((&r.policy, vec![&r.request])),
        }
    }
    let named = s.refusals.len() as u64;
    let last = reasons.len().saturating_sub(1);
    reasons
        .iter()
        .enumerate()
        .map(|(i, (policy, requests))| {
            // the requests past those named are counted on the last line
            let more = if i == last && n > named {
                format!(" and {} more", output::grouped(n - named))
            } else {
                String::new()
            };
            let count = if i == last {
                requests.len() as u64 + n.saturating_sub(named)
            } else {
                requests.len() as u64
            };
            let it = if count == 1 { "it" } else { "them" };
            match *policy {
                "" => format!(
                    "  {} × refused by sonde: {}{more}",
                    output::grouped(count),
                    requests.join(", ")
                ),
                policy => format!(
                    "  {} × refused by sonde's {policy} policy: {}{more} (--policy allow lets {it} through)",
                    output::grouped(count),
                    requests.join(", ")
                ),
            }
        })
        .collect()
}

/// A share as a percentage: `0.4%`, `12%` ([`sonde_fmt::percent`]).
pub(super) fn share_text(share: f64) -> String {
    sonde_fmt::percent(share)
}

/// `sonde.toml` at `explicit`, or here or in a folder above. A file that
/// does not read, or says what sonde does not know, is a mistake in the
/// configuration (64): nothing of it is passed over in silence.
pub(super) fn load_project(explicit: Option<&PathBuf>) -> anyhow::Result<Project> {
    let found = explicit.cloned().or_else(|| {
        std::env::current_dir()
            .ok()
            .and_then(|d| sonde_analysis::project::find(&d))
    });
    let Some(path) = found else {
        return Ok(Project::default());
    };
    // a file named that is not there: said so, with the next step (40.0:
    // the os error, and "`sonde help <command>` lists its flags")
    if explicit.is_some() && !path.exists() {
        return Err(super::usage_hint(
            format!("--config {}: no such file", path.display()),
            format!(
                "give the path of a sonde.toml; `sonde check RUN --init --config {}` writes one",
                path.display()
            ),
        ));
    }
    sonde_analysis::project::read(&path).map_err(super::usage)
}

/// How long a stopping proxy waits for the requests in flight.
pub(super) const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Stops the proxy and waits `grace` for what is in flight. When requests
/// were still open after it, says so once: the run is short of them, and
/// nothing else would tell.
pub(super) async fn shut_down(proxy: &mut Proxy, grace: std::time::Duration) -> bool {
    let drained = proxy.shutdown(grace).await;
    if !drained {
        eprintln!("sonde: {}", not_drained(grace));
    }
    drained
}

/// Says the requests that finished after the recording ended
/// ([`RunWriter::seal`]): not written, and not in the run.
pub(super) fn said_late(writer: &RunWriter) {
    match writer.late() {
        0 => {}
        1 => eprintln!(
            "sonde: 1 request finished after the recording ended: the run does not have it"
        ),
        n => eprintln!(
            "sonde: {n} requests finished after the recording ended: the run does not have them"
        ),
    }
}

pub(super) fn not_drained(grace: std::time::Duration) -> String {
    format!(
        "requests were still in flight {} s after the proxy stopped: the run does not have them",
        grace.as_secs_f64()
    )
}

/// The run a command is about when none is named: one rule for `show`,
/// `share` and `check`. The newest run of the project's program
/// (`[program] name` in sonde.toml), else of the program recorded in this
/// folder (the run's `cwd`); else none, said (another folder's run is
/// another program's); else the newest import (39.0). A replay and a trial
/// are named to be read. Runs written elsewhere (`-o`) that the runs folder
/// lists are runs like its own. The run, and which it is in words.
pub fn which_run(s: &Sonde, name: Option<&str>) -> anyhow::Result<(PathBuf, String)> {
    which_run_of(s, name, true)
}

/// [`which_run`], the tour's runs (`sonde run --demo`, sonde's own job)
/// taken only when `tour`: `check --init` writes the step of the folder's
/// own program, never the tour's.
pub fn which_run_of(
    s: &Sonde,
    name: Option<&str>,
    tour: bool,
) -> anyhow::Result<(PathBuf, String)> {
    let dir = s.paths().runs();
    let here = std::env::current_dir().ok();
    let here = here.as_ref().map(|h| h.canonicalize().unwrap_or(h.clone()));
    // the newest of the program named, of this folder, and of all
    type Newest = Option<(chrono::DateTime<chrono::Utc>, PathBuf, String)>;
    let (mut named, mut local, mut any): (Newest, Newest, Newest) = (None, None, None);
    // and of the imports (a log, a trace): the newest when no run of this
    // folder's is there (39.0: "no recorded runs" with imports listed)
    let mut imported: Newest = None;
    let keep = |n: &mut Newest, at: chrono::DateTime<chrono::Utc>, p: &PathBuf, key: &str| {
        if n.as_ref().is_none_or(|(t, ..)| at > *t) {
            *n = Some((at, p.clone(), key.to_string()));
        }
    };
    let own = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("sonde"));
    for p in own.chain(sonde_analysis::index::elsewhere(&dir)) {
        let Some(h) = sonde_analysis::run::read_header(&p) else {
            continue;
        };
        if !h.is_recording() {
            let import = h.command.as_deref().is_some_and(|c| {
                c.starts_with("imported from ") || c.starts_with(sonde_analysis::program::LOGS_OF)
            });
            if import && h.scenario.is_none() && h.trial_of.is_none() {
                keep(&mut imported, h.created, &p, "");
            }
            continue;
        }
        if !tour && h.command.as_deref() == Some(super::demo::TOUR) {
            continue;
        }
        let key = sonde_analysis::program::key_of(&h).unwrap_or_else(|| "proxy".into());
        keep(&mut any, h.created, &p, &key);
        if let Some(n) = name
            && of_program(&h, n)
        {
            keep(&mut named, h.created, &p, &key);
        }
        let cwd = h
            .cwd
            .as_deref()
            .and_then(|d| sonde_analysis::code::local_dir(Path::new(d)));
        let cwd = cwd.map(|c| c.canonicalize().unwrap_or(c));
        if cwd.is_some() && cwd == here {
            keep(&mut local, h.created, &p, &key);
        }
    }
    match (name, named, local, any) {
        (Some(n), Some((_, p, _)), ..) => Ok((
            p,
            format!("the newest run of program `{n}` ([program] name in sonde.toml)"),
        )),
        (Some(n), None, ..) => Err(super::usage_as(
            "no-run",
            format!(
                "no run of program `{n}` ([program] name in sonde.toml) in {}: record one with `sonde run -e NAME -- <command>` (`-e demo` for the built-in store), or name the run",
                dir.display()
            ),
            Some(
                "record one with `sonde run -e demo -o r.sonde -- <command>` (the built-in store; `-e NAME` or `--url URL` for yours), or name a run (`sonde runs` lists them)",
            ),
        )),
        (None, _, Some((_, p, key)), _) => Ok((
            p,
            format!("the newest run of program `{key}` recorded in this folder"),
        )),
        (None, _, None, _) if imported.is_some() => {
            let (_, p, _) = imported.expect("an import");
            Ok((
                p,
                "the newest import (no run recorded in this folder)".into(),
            ))
        }
        // another folder's program is not this one's: named, never taken
        (None, _, None, Some((_, _, key))) => Err(super::usage_as(
            "no-run",
            format!(
                "no run recorded in this folder (the newest, of program `{key}`, was recorded in another): name the run (`sonde runs` lists them), or record one here with `sonde run -e NAME -- <command>` (`-e demo` for the built-in store)"
            ),
            Some(
                "record one with `sonde run -e demo -o r.sonde -- <command>` (the built-in store; `-e NAME` or `--url URL` for yours), or name a run (`sonde runs` lists them)",
            ),
        )),
        (None, _, None, None) => Err(super::usage_as(
            "no-run",
            format!(
                "no recorded runs in {} yet: record one with `sonde run -e NAME -- <command>` (`-e demo` for the built-in store)",
                dir.display()
            ),
            Some(
                "record one with `sonde run -e demo -o r.sonde -- <command>` (the built-in store; `-e NAME` or `--url URL` for yours), or name a run (`sonde runs` lists them)",
            ),
        )),
    }
}

/// Whether a run is of the program named `name`.
pub fn of_program(h: &RunHeader, name: &str) -> bool {
    sonde_analysis::program::key_of(h).as_deref() == Some(name)
}

/// The project's program's name here (`[program] name` of the sonde.toml
/// this folder is in), when it says one. A sonde.toml that cannot be read
/// names none here: `run` and `check` say what is wrong with it.
pub fn project_name() -> Option<String> {
    let here = std::env::current_dir().ok()?;
    sonde_analysis::project::of(&here)
        .ok()??
        .file
        .program
        .name
        .filter(|n| !n.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 29.0's eval: `verify` of a run against `--url` said `sonde run -e
    /// adhoc`, an endpoint no one has. The store as the run was told it.
    #[test]
    fn a_runs_store_is_said_as_it_was_given() {
        let h = |e: &str, url: &str| RunHeader::new(e, url, "", Some("python3 etl.py".into()));
        assert_eq!(
            store_args(&h(
                super::super::ADHOC,
                "http://127.0.0.1:9000/?X-Amz-Signature=s"
            ))
            .as_deref(),
            Some("--url http://127.0.0.1:9000/")
        );
        assert_eq!(store_args(&h("demo", "")).as_deref(), Some("-e demo"));
        assert_eq!(
            store_args(&h("prod", "https://s3")).as_deref(),
            Some("-e prod")
        );
        assert_eq!(store_args(&h("", "")), None);
        // 33.0: a store reached path-style, or trusted by a file of its
        // own, is said so again; a path is quoted as a shell needs it
        let mut custom = h(super::super::ADHOC, "https://minio.internal:9000/");
        custom.path_style = true;
        custom.ca_file = Some("/etc/my certs/it's ca.pem".into());
        let quoted = if cfg!(windows) {
            "\"/etc/my certs/it's ca.pem\""
        } else {
            "'/etc/my certs/it'\\''s ca.pem'"
        };
        assert_eq!(
            store_args(&custom).unwrap(),
            format!("--url https://minio.internal:9000/ --path-style --ca-file {quoted}")
        );
        // a configured endpoint keeps its own: nothing to say again
        let mut named = h("prod", "https://s3");
        named.path_style = true;
        named.ca_file = Some("/ca.pem".into());
        assert_eq!(store_args(&named).as_deref(), Some("-e prod"));
        // 35.1: a run recorded before kept the URL's password: never said
        let mut old = h(super::super::ADHOC, "");
        old.url = "https://me:hunter2@minio.internal:9000/".into();
        assert_eq!(
            store_args(&old).as_deref(),
            Some("--url https://minio.internal:9000/")
        );
    }

    /// 24.0 said `from 12+ callers` of exactly 12.
    #[test]
    fn an_import_s_callers_are_12_plus_only_when_the_profile_left_some_out() {
        let h = RunHeader::new("aws", "", "", Some("imported from access.log".into()));
        assert_eq!(from_whom(None, &h, 12, false), " from 12 callers");
        assert_eq!(from_whom(None, &h, 12, true), " from 12+ callers");
        assert_eq!(from_whom(None, &h, 3, false), " from 3 callers");
    }

    /// 24.0 footnoted a star of fewer than 20 requests under a CloudTrail
    /// import's table, whose times are not known and show no star.
    #[test]
    fn the_footnote_of_a_star_is_said_only_with_a_star() {
        use sonde_analysis::profile::{RequestPrices, profile};
        let rec = |id: u64, kind: &str, latency_ms: f64| Record {
            id,
            time: chrono::DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 20)
                .unwrap(),
            method: if kind == "PutObject" { "PUT" } else { "GET" }.into(),
            kind: kind.into(),
            bucket: Some("b".into()),
            key: Some(format!("k{id}").into()),
            status: Some(200),
            latency_ms,
            ..Default::default()
        };
        let of = |latency_ms: f64| -> Vec<Record> {
            (0..30)
                .map(|i| {
                    rec(
                        i + 1,
                        if i < 27 { "GetObject" } else { "PutObject" },
                        latency_ms,
                    )
                })
                .collect()
        };
        let timed = kinds_table(
            &profile(&of(5.0), &RequestPrices::default()),
            false,
            false,
            true,
        );
        assert!(timed.iter().any(|l| l.contains('*')), "{timed:?}");
        assert!(timed.last().unwrap().contains("of fewer than"));
        // no times: every p95 is —, no star, no footnote
        let untimed = kinds_table(
            &profile(&of(0.0), &RequestPrices::default()),
            false,
            false,
            true,
        );
        assert!(
            untimed.iter().all(|l| !l.contains("of fewer than")),
            "{untimed:?}"
        );
    }

    /// 20.0 said `1 × refused by sonde` and nothing of what, why or how to
    /// let it through; 21.0 blamed an S3 Express refusal on the policy.
    #[test]
    fn refused_requests_are_named_a_line_for_each_reason() {
        use sonde_analysis::summary::{Refusal, Summary};
        let refusal = |policy: &str, request: &str| Refusal {
            policy: policy.into(),
            request: request.into(),
        };
        let mut s = Summary {
            refused: 1,
            refusals: vec![refusal("no-delete", "DeleteObject demo/old/report.csv")],
            ..Default::default()
        };
        assert_eq!(
            refused_lines(&s, 1),
            [
                "  1 × refused by sonde's no-delete policy: DeleteObject demo/old/report.csv (--policy allow lets it through)"
            ]
        );
        s.refusals.push(refusal("no-delete", "DeleteObject demo/a"));
        s.refusals.push(refusal("no-delete", "DeleteObject demo/b"));
        let lines = refused_lines(&s, 7);
        assert!(
            lines[0].ends_with("demo/b and 4 more (--policy allow lets them through)"),
            "{lines:?}"
        );
        // S3 Express is no policy's: its own line, with no flag
        s.refusals = vec![
            refusal("no-delete", "DeleteObject demo/a"),
            refusal("", "CreateSession b--use1-az4--x-s3"),
        ];
        assert_eq!(
            refused_lines(&s, 2),
            [
                "  1 × refused by sonde's no-delete policy: DeleteObject demo/a (--policy allow lets it through)",
                "  1 × refused by sonde: CreateSession b--use1-az4--x-s3"
            ]
        );
    }

    #[tokio::test]
    async fn a_proxy_stopped_with_a_request_in_flight_is_not_said_to_have_drained() {
        use s3raw::{ClientConfig, Credentials, S3Client, S3Request, StaticProvider};
        // a store that takes the request and never answers
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let store = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((sock, _)) = listener.accept().await {
                held.push(sock);
            }
        });
        let client = |url: &str, key: &str, secret: &str| {
            S3Client::new(
                ClientConfig::new("t", url, "us-east-1").unwrap(),
                Arc::new(StaticProvider(Some(Credentials::new(key, secret, None)))),
                RequestLog::default(),
            )
            .unwrap()
        };
        let mut proxy = Proxy::start(
            client(&store, "k", "s"),
            RequestLog::default(),
            ProxyConfig::default(),
        )
        .await
        .unwrap();
        let (key, secret) = proxy.client_keys();
        let app = client(&proxy.url(), key, secret);
        let asking = tokio::spawn(async move {
            let get = S3Request::new("GetObject", http::Method::GET)
                .bucket("b")
                .key("k")
                .no_retry();
            let _ = app.send_raw(get).await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let grace = std::time::Duration::from_millis(200);
        assert!(!shut_down(&mut proxy, grace).await);
        assert!(not_drained(grace).contains("still in flight 0.2 s after"));
        asking.abort();

        // with nothing in flight it drains, and nothing is said
        let mut idle = Proxy::start(
            client(&store, "k", "s"),
            RequestLog::default(),
            ProxyConfig::default(),
        )
        .await
        .unwrap();
        assert!(shut_down(&mut idle, grace).await);
    }
}
