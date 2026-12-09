use std::sync::Arc;

use clap::Args;
use decoders::{Format as Lf, Layout, Severity};
use sonde_core::Sonde;

use crate::Cli;
use crate::output::{self, Format};

// the layouts under a prefix (or a local directory with --dir), detected and decoded
#[derive(Args)]
pub struct LayoutArgs {
    /// The endpoint (default: --url, or the only one configured).
    #[arg(long, short = 'e')]
    endpoint: Option<String>,
    /// The bucket (or --dir).
    #[arg(long, short = 'b')]
    bucket: Option<String>,
    /// The key prefix to look under (default: the bucket's root).
    #[arg(long, short = 'p', default_value = "", hide_default_value = true)]
    prefix: String,
    /// A local directory instead of a bucket.
    #[arg(long)]
    dir: Option<std::path::PathBuf>,
    /// slatedb, iceberg, lakefs, woodpecker, turbopuffer, warpstream, generic (default: detect).
    #[arg(long)]
    kind: Option<String>,
    /// Replay: the logical state at this time (RFC 3339).
    #[arg(long)]
    at: Option<String>,
    /// The format written: text or json.
    #[arg(
        long,
        short = 'f',
        value_enum,
        default_value_t,
        hide_possible_values = true
    )]
    format: Format,
}

fn print(l: &Layout, at: Option<chrono::DateTime<chrono::Utc>>) {
    println!(
        "{} at {:?}{}\n{}\n",
        l.format.label(),
        l.root,
        l.format_version
            .as_ref()
            .map(|v| format!(" ({v})"))
            .unwrap_or_default(),
        l.headline
    );
    if !l.decoded {
        println!("(not decoded)\n");
    }
    println!(
        "{}",
        output::kv(
            &l.facts
                .iter()
                .map(|f| (f.label.clone(), f.value.clone()))
                .collect::<Vec<_>>()
        )
    );
    if !l.issues.is_empty() {
        println!();
        for i in &l.issues {
            let tag = match i.severity {
                Severity::Error => "error",
                Severity::Warning => "warn ",
                Severity::Info => "info ",
            };
            println!("{tag} {}", i.message);
        }
    }
    for t in &l.tables {
        if t.rows.is_empty() {
            continue;
        }
        println!("\n{}", t.title);
        let h: Vec<&str> = t.columns.iter().map(String::as_str).collect();
        println!(
            "{}",
            output::table(&h, &t.rows.iter().take(50).cloned().collect::<Vec<_>>())
        );
        if t.rows.len() > 50 {
            println!("… {} more", t.rows.len() - 50);
        }
    }
    if let Some(t) = at {
        match l.state_at(t) {
            Some(s) => {
                println!("\nState at {t}: {}", s.label);
                println!(
                    "{}",
                    output::kv(
                        &s.facts
                            .iter()
                            .map(|f| (f.label.clone(), f.value.clone()))
                            .collect::<Vec<_>>()
                    )
                );
            }
            None => println!("\nNo state recorded at or before {t}"),
        }
    }
}

/// A prefix that is not of the layout asked for, and what it was found to
/// be: "is not an Apache Iceberg layout", "a SlateDB".
fn not_of_kind(prefix: &str, label: &str, seen: &[&str]) -> String {
    let a = if label.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!(
        "{prefix:?} is not {a} {label} layout{}; --kind generic shows the write cadence of any prefix",
        if seen.is_empty() {
            String::new()
        } else {
            format!(" (found: {})", seen.join(", "))
        }
    )
}

/// What to decode: what was found under the prefix, or the `--kind` asked
/// for when it is there (any prefix is generic). `None`, said, when it is not.
fn targets(kind: Option<Lf>, prefix: &str, found: Vec<(Lf, String)>) -> Option<Vec<(Lf, String)>> {
    match kind {
        None => Some(found),
        Some(k) if k == Lf::Generic || found.iter().any(|(f, _)| *f == k) => {
            Some(vec![(k, prefix.to_string())])
        }
        Some(k) => {
            let seen: Vec<&str> = found
                .iter()
                .filter(|(f, _)| *f != Lf::Generic)
                .map(|(f, _)| f.label())
                .collect();
            eprintln!("{}", not_of_kind(prefix, k.label(), &seen));
            None
        }
    }
}

pub async fn run(s: &Arc<Sonde>, _cli: &Cli, a: &LayoutArgs) -> anyhow::Result<i32> {
    let LayoutArgs {
        endpoint,
        bucket,
        prefix,
        dir,
        kind,
        at,
        format,
    } = a;
    let at = at
        .as_deref()
        .map(|t| chrono::DateTime::parse_from_rfc3339(t).map(|d| d.with_timezone(&chrono::Utc)))
        .transpose()
        .map_err(|e| super::usage(format!("--at: {e}")))?;
    let kind = kind
        .as_deref()
        .map(|k| Lf::from_id(k).ok_or_else(|| super::usage(format!("--kind {k}: unknown"))))
        .transpose()?;
    let mut layouts: Vec<Layout> = if let Some(d) = dir {
        let src = decoders::DirSource::new(d);
        let found = if kind == Some(Lf::Generic) {
            Vec::new()
        } else {
            decoders::detect(&src, prefix)
                .await?
                .into_iter()
                .map(|d| (d.format, d.root))
                .collect()
        };
        let Some(targets) = targets(kind, prefix, found) else {
            if matches!(format, Format::Json) {
                output::print_json(&Vec::<Layout>::new());
            }
            return Ok(4);
        };
        let mut v = vec![];
        for (k, r) in targets {
            v.push(decoders::analyze(&src, k, &r).await?);
        }
        v
    } else {
        let ep = super::endpoint(s, endpoint.as_deref())?;
        let b = bucket
            .clone()
            .ok_or_else(|| super::usage("--bucket (or --dir)"))?;
        let found = if kind == Some(Lf::Generic) {
            Vec::new()
        } else {
            let v = super::wait(
                s,
                &sonde_core::services::layout::detect(s, &ep, &b, prefix),
                false,
            )
            .await?;
            serde_json::from_value::<Vec<decoders::Detection>>(v)?
                .into_iter()
                .map(|d| (d.format, d.root))
                .collect()
        };
        let Some(targets) = targets(kind, prefix, found) else {
            if matches!(format, Format::Json) {
                output::print_json(&Vec::<Layout>::new());
            }
            return Ok(4);
        };
        let mut v = vec![];
        for (k, r) in targets {
            v.push(serde_json::from_value(
                super::wait(
                    s,
                    &sonde_core::services::layout::analyze(s, &ep, &b, k, &r),
                    false,
                )
                .await?,
            )?);
        }
        v
    };
    if layouts.is_empty() {
        eprintln!(
            "no known layout under {prefix:?}; --kind generic shows the write cadence of any prefix"
        );
        if matches!(format, Format::Json) {
            output::print_json(&layouts);
        }
        return Ok(4);
    }
    match format {
        Format::Json => {
            // `--at`: the state at that time alone, as text says it
            if let Some(t) = at {
                for l in &mut layouts {
                    l.snapshots = l.state_at(t).cloned().into_iter().collect();
                }
            }
            output::print_json(&layouts)
        }
        _ => {
            for (i, l) in layouts.iter().enumerate() {
                if i > 0 {
                    println!("\n{}\n", "═".repeat(60));
                }
                print(l, at);
            }
        }
    }
    Ok(if layouts.iter().any(|l| l.has_errors()) {
        1
    } else if layouts
        .iter()
        .any(|l| l.issues.iter().any(|i| i.severity == Severity::Warning))
    {
        4
    } else {
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 24.0 said "is not a Apache Iceberg layout".
    #[test]
    fn a_prefix_of_another_layout_is_not_an_apache_iceberg_one() {
        assert_eq!(
            not_of_kind("t/", "Apache Iceberg", &["SlateDB"]),
            "\"t/\" is not an Apache Iceberg layout (found: SlateDB); --kind generic shows the write cadence of any prefix"
        );
        assert!(not_of_kind("t/", "SlateDB", &[]).starts_with("\"t/\" is not a SlateDB layout;"));
    }
}
