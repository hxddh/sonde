use std::sync::Arc;

use clap::{Args, Subcommand};
use probes::Verdict;
use probes::runner::RunOptions;
use sonde_core::Sonde;

use crate::Cli;
use crate::output::{self, Format};

#[derive(Args)]
pub struct EndpointArgs {
    #[command(subcommand)]
    action: EndpointAction,
}

#[derive(Subcommand)]
enum EndpointAction {
    /// Configured endpoints (never their credentials).
    List {
        /// The format written: text or json.
        #[arg(
            long,
            short = 'f',
            value_enum,
            default_value_t,
            hide_possible_values = true
        )]
        format: Format,
    },
    /// Lists buckets and, where the vendor has it, asks STS who the
    /// credentials belong to; with --probes, how it answers next to AWS.
    Test {
        /// The endpoint's id (default: --url, or the only one configured).
        endpoint: Option<String>,
        /// The same, as every other command names it (`-e demo`: the
        /// built-in store).
        #[arg(
            long = "endpoint",
            short = 'e',
            value_name = "ENDPOINT",
            conflicts_with = "endpoint"
        )]
        named: Option<String>,
        /// Run the compatibility probes in BUCKET (it must exist; they write
        /// under sonde-probe/ and remove what they wrote): each with its
        /// verdict next to AWS. Exit 1 when a guarantee broke, 2 when it
        /// differs from AWS.
        #[arg(long, value_name = "BUCKET")]
        probes: Option<String>,
        /// The format written: text or json.
        #[arg(
            long,
            short = 'f',
            value_enum,
            default_value_t,
            hide_possible_values = true
        )]
        format: Format,
    },
    /// Adds an endpoint: its URL, credentials from a profile or the AWS default chain (never a key on the command line).
    Add {
        /// A short id: what -e names it by.
        id: String,
        /// The endpoint URL, e.g. https://s3.eu-west-1.amazonaws.com or http://localhost:9000
        /// (--region, --path-style and --ca-file apply to it). With
        /// --profile, default: the profile's endpoint_url, else AWS in its
        /// region.
        #[arg(value_name = "URL", required_unless_present = "profile")]
        endpoint_url: Option<String>,
        /// Credentials from this profile of ~/.aws/config (default: the AWS default chain).
        #[arg(long)]
        profile: Option<String>,
        /// Replace the endpoint of this id (else an id taken is refused).
        #[arg(long)]
        replace: bool,
    },
    /// Removes a configured endpoint (its runs are kept).
    Remove {
        /// The endpoint's id.
        id: String,
    },
}

pub async fn run(s: &Arc<Sonde>, cli: &Cli, a: &EndpointArgs) -> anyhow::Result<i32> {
    // add says what it did on stderr: it has no -f
    let format = match &a.action {
        EndpointAction::List { format } | EndpointAction::Test { format, .. } => *format,
        _ => Format::Text,
    };
    match &a.action {
        EndpointAction::Add {
            id,
            endpoint_url,
            profile,
            replace,
        } => {
            if !replace && s.endpoint_config(id).is_some() {
                return Err(super::usage_hint(
                    format!(
                        "there is an endpoint {id:?} already: --replace replaces it (`sonde endpoints list` shows it)"
                    ),
                    "--replace replaces it; `sonde endpoints list` shows it",
                ));
            }
            // a profile alone: its endpoint and region, as an SDK reads them
            let mut e = match (endpoint_url, profile) {
                (None, Some(name)) => sonde_core::sonde::profile_endpoint(
                    &sonde_core::credentials::ini::AwsFiles::load(),
                    id,
                    name,
                    cli.region.as_deref(),
                )
                .ok_or_else(|| super::usage(format!("no profile {name:?} in ~/.aws/config")))?,
                (url, _) => {
                    let url = url.as_deref().unwrap_or_default();
                    let vendor = sonde_core::Vendor::guess(url);
                    let region = super::region(cli, url);
                    sonde_core::EndpointConfig::new(id, id, url, &region, vendor)
                }
            };
            e.path_style |= cli.path_style;
            e.ca_file = cli.ca_file.clone();
            if let Some(name) = profile {
                e.credentials = sonde_core::CredentialSource::Profile { name: name.clone() };
            }
            if let Err(err) = e.validate() {
                return Err(super::usage(err));
            }
            match s.upsert_endpoint(e) {
                Ok(v) => {
                    eprintln!(
                        "added {} ({}): `sonde endpoints test {}` checks it",
                        v.id, v.url, v.id
                    );
                    Ok(0)
                }
                Err(e) => {
                    eprintln!("sonde: {e}");
                    Ok(70)
                }
            }
        }
        EndpointAction::Remove { id } => {
            if s.endpoint_config(id).is_none() {
                return Err(super::usage_hint(
                    format!("no endpoint {id:?}: `sonde endpoints list` shows the configured ones"),
                    "`sonde endpoints list` shows the configured ones",
                ));
            }
            match s.remove_endpoint(id) {
                Ok(()) => {
                    eprintln!("removed {id}: its runs are kept");
                    Ok(0)
                }
                Err(e) => {
                    eprintln!("sonde: {e}");
                    Ok(70)
                }
            }
        }
        EndpointAction::List { .. } => {
            let e = s.endpoints();
            match format {
                Format::Json => output::print_json(&e),
                // none: what `run` records through then, and how to add one
                _ if e.is_empty() => println!(
                    "no endpoint configured: `sonde run` records through the AWS default chain (its credentials and region, as `aws` finds them); `sonde endpoints add ID URL` adds a store of your own"
                ),
                _ => println!(
                    "{}",
                    output::table(
                        &["id", "name", "vendor", "url", "region", "credentials"],
                        &e.iter()
                            .map(|e| vec![
                                e.id.clone(),
                                e.name.clone(),
                                e.vendor_label.clone(),
                                e.url.clone(),
                                e.region.clone(),
                                e.credentials.clone()
                            ])
                            .collect::<Vec<_>>()
                    )
                ),
            }
            Ok(0)
        }
        EndpointAction::Test {
            endpoint,
            named,
            probes: Some(bucket),
            ..
        } => {
            let ep = to_test(s, endpoint.as_deref().or(named.as_deref())).await?;
            probe(s, &ep, bucket, format).await
        }
        EndpointAction::Test {
            endpoint, named, ..
        } => {
            let ep = to_test(s, endpoint.as_deref().or(named.as_deref())).await?;
            let r = s.test_endpoint(&ep).await;
            match format {
                Format::Json => output::print_json(&r),
                _ => {
                    println!(
                        "{}: {} in {:.0} ms",
                        r.endpoint,
                        if r.ok { "reachable" } else { "FAILED" },
                        r.latency_ms
                    );
                    if let Some(c) = &r.credentials_source {
                        println!("  credentials: {c}");
                    }
                    if let Some(n) = r.bucket_count {
                        println!("  buckets: {n}");
                    }
                    if let Some(o) = &r.owner {
                        println!("  owner: {o}");
                    }
                    if let Some(srv) = &r.server {
                        println!("  server: {srv}");
                    }
                    if let Some(i) = &r.identity {
                        println!(
                            "  identity: {} (account {})",
                            i.arn.clone().unwrap_or_default(),
                            i.account.clone().unwrap_or_default()
                        );
                    }
                    if let Some(n) = &r.identity_note {
                        println!("  identity: {n}");
                    }
                    if let Some(e) = &r.error {
                        println!("  error: {e}");
                    }
                    // what to do next: record a program through it, or what
                    // to look at, by what failed
                    if r.ok {
                        let flags = super::store_flags(s, &ep);
                        let test = if ep == super::ADHOC {
                            format!("{flags} endpoints test")
                        } else {
                            format!("endpoints test {ep}")
                        };
                        println!(
                            "next: `sonde run {flags} -- <command>` records your program through it; `sonde {test} --probes BUCKET` holds it to S3's behaviour in a scratch bucket"
                        );
                    } else {
                        let url = s
                            .endpoint_config(&ep)
                            .map(|e| e.url.clone())
                            .unwrap_or_default();
                        let creds = r.credentials_source.as_deref().unwrap_or("its credentials");
                        // the command that names others, as it would run: the
                        // endpoint's own URL; `--replace` for one configured
                        // (the AWS default chain is not, and is added anew)
                        let configured = s.endpoints().iter().any(|e| e.id == ep);
                        let add = |flags: &str| {
                            let at = if url.is_empty() {
                                "URL".to_string()
                            } else {
                                sonde_analysis::program::shell_join(std::slice::from_ref(&url))
                            };
                            let replace = if configured { " --replace" } else { "" };
                            format!("`sonde endpoints add {ep} {at} {flags}{replace}`")
                        };
                        let next = match r.failure.as_deref() {
                            // no keys to sign with: here, not at the store
                            Some("credentials") => format!(
                                "next: sonde found no credentials for {ep} on this machine: check the profile it names (`aws configure list-profiles`) or the AWS_* variables, or name a profile ({}); then test it again",
                                add("--profile NAME")
                            ),
                            // no answer at all: the address
                            Some("unreachable") => format!(
                                "next: nothing answered at {url}: check the URL and its port, and that the store is running; then test it again"
                            ),
                            // an answer that refuses the keys
                            Some("keysRefused") => format!(
                                "next: the store refused the keys sonde signed with ({creds}): check them, or name others ({}); then test it again",
                                add("--profile NAME")
                            ),
                            // keys taken, the list refused: allowed fewer buckets
                            _ if r.error.as_ref().is_some_and(|e| e.status == Some(403)) => {
                                format!(
                                    "next: the store took the keys ({creds}) and refused them the list of buckets: keys allowed some buckets only still record a program that uses those (`sonde run {} -- <command>`); else check what their policy allows",
                                    super::store_flags(s, &ep)
                                )
                            }
                            _ => format!(
                                "next: check the URL ({url}), and `--path-style` for a store that is not AWS ({}); then test it again",
                                add("--path-style")
                            ),
                        };
                        println!("{next}");
                    }
                }
            }
            Ok(if r.ok { 0 } else { 70 })
        }
    }
}

/// The endpoint `endpoints test` tests: the one named, or the only one;
/// with none configured, the one `run` records through (the AWS default
/// credentials and region, as `aws`). Otherwise a usage error that says how
/// to name one here.
async fn to_test(s: &Sonde, given: Option<&str>) -> anyhow::Result<String> {
    super::builtin_if_named(s, given)?;
    let all = s.endpoints();
    if all.is_empty() && given.is_none_or(|g| g == super::AWS_DEFAULT) {
        return super::endpoint_to_record(s, None).await;
    }
    let ids = || {
        all.iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match given {
        Some(e) if s.endpoint_config(e).is_some() => Ok(e.to_string()),
        Some(e) if all.is_empty() => Err(super::usage_as(
            "no-such-endpoint",
            format!("no endpoint {e:?}: none is configured (`sonde endpoints add ID URL`)"),
            Some("`sonde endpoints add ID URL` adds one"),
        )),
        Some(e) => Err(super::usage_as(
            "no-such-endpoint",
            format!("no endpoint {e:?}: the configured ones are {}", ids()),
            Some(format!("name one of {}", ids())),
        )),
        None if all.len() == 1 => Ok(all[0].id.clone()),
        None if all.is_empty() => Err(super::usage_hint(
            "no endpoint configured: add one with `sonde endpoints add ID URL`",
            "`sonde endpoints add ID URL` adds one",
        )),
        None => Err(super::usage_hint(
            format!(
                "several endpoints configured: name one, `sonde endpoints test ID` ({})",
                ids()
            ),
            format!("`sonde endpoints test ID` ({})", ids()),
        )),
    }
}

/// `endpoints test E --probes BUCKET`: the compatibility probes on `ep`,
/// in `bucket` (naming it is the consent; the run is audited). What did
/// not pass says why in its row. Exit 1 when a guarantee broke, 2 when it
/// differs from AWS, 70 when probes could not run.
async fn probe(s: &Arc<Sonde>, ep: &str, bucket: &str, format: Format) -> anyhow::Result<i32> {
    let opts = RunOptions {
        bucket: bucket.to_string(),
        ..Default::default()
    };
    let job = probes::runner::spawn(s, ep, opts);
    let run: probes::Run = serde_json::from_value(super::wait(s, &job, false).await?)?;
    match format {
        Format::Json => output::print_json(&run),
        Format::Text => {
            let rows: Vec<Vec<String>> = run
                .results
                .iter()
                .map(|r| {
                    vec![
                        r.id.clone(),
                        format!("{} {}", r.verdict.symbol(), r.verdict.label()),
                        if r.verdict == Verdict::Pass {
                            String::new()
                        } else {
                            r.summary.clone()
                        },
                    ]
                })
                .collect();
            println!("{}", output::table(&["probe", "verdict", "why"], &rows));
            // every probe counted: those that erred or were skipped too
            let counts: Vec<String> = [
                Verdict::Pass,
                Verdict::Fail,
                Verdict::Differs,
                Verdict::Unsupported,
                Verdict::Error,
                Verdict::Skipped,
            ]
            .into_iter()
            .filter_map(|v| {
                let n = run.count(v);
                let word = match v {
                    Verdict::Differs => "differ",
                    Verdict::Error if n != 1 => "errors",
                    _ => v.label(),
                };
                (n > 0 || matches!(v, Verdict::Pass | Verdict::Fail)).then(|| format!("{n} {word}"))
            })
            .collect();
            println!(
                "\n{}: {} probes: {}",
                run.endpoint_name,
                run.results.len(),
                counts.join(", ")
            );
            // what these verdicts say nothing of, each with why
            let mut untried: Vec<(&str, Vec<&str>)> = Vec::new();
            for r in &run.results {
                if matches!(r.verdict, Verdict::Error | Verdict::Skipped) {
                    match untried.iter_mut().find(|(why, _)| *why == r.summary) {
                        Some((_, ids)) => ids.push(&r.id),
                        None => untried.push((&r.summary, vec![&r.id])),
                    }
                }
            }
            if !untried.is_empty() {
                println!("not tried, so nothing is said of:");
                for (why, ids) in untried {
                    println!("  {}: {why}", ids.join(", "));
                }
            }
            // what a failed guarantee means for a program: its own traffic, replayed
            if run.count(Verdict::Fail) + run.count(Verdict::Differs) > 0 {
                println!(
                    "next: `sonde replay RUN {}` replays a run of your program here: which of these it relies on, and how this store answers it",
                    super::store_flags(s, ep)
                );
            }
        }
    }
    Ok(probes::report::exit_code(std::slice::from_ref(&run)))
}
