//! A table of a format (Delta, Iceberg, Lance, Hudi, Paimon) used in a way
//! that costs it many requests: committed to a little at a time, opened
//! again and again. What each names is the cause of what other detectors
//! would say of its requests (a log file read 70 times, small files, small
//! uploads in parts): they leave its requests out ([`Claims::table`]).

use super::*;
use crate::why::{again, growth, of_metadata, table_step};

/// The commits that make a finding, and the data one adds at most, on
/// the whole: a table's files are best of 128 MiB and more.
const COMMITS: usize = 8;
const LITTLE: u64 = 1024 * 1024;
const FILE: u64 = 128 * 1024 * 1024;

/// Many commits to a table that each add a little (`obs.commits`).
pub(super) fn commits(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let mut tables: std::collections::BTreeMap<(&str, &str), Vec<(&Episode, u64)>> =
        Default::default();
    for e in ctx.episodes.iter().filter(|e| e.format.is_some()) {
        let Some(("commits", table)) = table_step(e, &ctx.by_id) else {
            continue;
        };
        let added: u64 = e
            .records
            .iter()
            .filter_map(|id| ctx.by_id.get(id))
            .filter(|r| is_write(r) && !r.is_error() && !of_metadata(r))
            .map(|r| r.request_bytes.get().unwrap_or(0))
            .sum();
        // (one that adds no data, making the table or deleting, is none of them)
        if added > 0 {
            tables.entry(table).or_default().push((e, added));
        }
    }
    for (table, of) in tables {
        let n = of.len();
        if n < ctx.at(COMMITS, 2) {
            continue;
        }
        let bytes: u64 = of.iter().map(|c| c.1).sum();
        let keep = (bytes.div_ceil(FILE) as usize).max(1);
        if bytes / n as u64 >= LITTLE || keep >= n {
            continue;
        }
        let ids: Vec<u64> = of
            .iter()
            .flat_map(|c| c.0.records.iter().copied())
            .collect();
        let saved: Vec<u64> = of[keep..]
            .iter()
            .flat_map(|c| c.0.records.iter().copied())
            .collect();
        if !ctx.any && saved.len() * 20 < ctx.total {
            continue;
        }
        let each: Vec<usize> = of.iter().map(|c| c.0.records.len()).collect();
        let mut median = each.clone();
        median.sort_unstable();
        let mut found = info(
            p(
                "obs.commits",
                &[
                    ("n", n.to_string()),
                    ("prefix", format!("{}/{}", table.0, table.1)),
                    ("size", human(bytes)),
                    ("m", ids.len().to_string()),
                    ("each", median[n / 2].to_string()),
                ],
            ),
            ctx.of_records(&mut ids.iter().copied()),
        );
        if let Some(g) = growth(&each) {
            found.phrases.push(p(
                "obs.commits.grows",
                &[("first", g.first.to_string()), ("last", g.last.to_string())],
            ));
            found.text = crate::phrase::en(&found.phrases);
        }
        Arc::make_mut(&mut claims.table).extend(ids.iter().copied());
        out.push(
            found
                .weigh(ids.len(), saved.len(), ctx.total)
                .saving_of(saved)
                // the same rows are written, in fewer commits
                .keeping_bytes(),
        );
    }
}

/// A table's log read again each time it is opened (`obs.relog`), where the
/// format's library keeps an open table up to date by its newest commits
/// alone: Delta and Lance.
pub(super) fn relog(ctx: &Ctx, claims: &mut Claims, out: &mut Vec<Observation>) {
    let repeated = again(ctx.records);
    // each table's reads of its log: those again, the first of each, and
    // how often each file was read
    #[derive(Default)]
    struct Of<'a> {
        again: Vec<u64>,
        firsts: Vec<u64>,
        times: HashMap<&'a str, usize>,
    }
    let mut tables: std::collections::BTreeMap<(&str, &str), Of> = Default::default();
    for e in ctx
        .episodes
        .iter()
        .filter(|e| matches!(e.format, Some(Format::Delta | Format::Lance)))
    {
        let Some((_, table)) = table_step(e, &ctx.by_id) else {
            continue;
        };
        let of = tables.entry(table).or_default();
        for r in e.records.iter().filter_map(|id| ctx.by_id.get(id)) {
            let Some(k) = r.key.as_deref().filter(|_| of_metadata(r)) else {
                continue;
            };
            if r.method != "GET" || r.is_error() || is_miss(r) {
                continue;
            }
            // (a file read whole twice by its ranges was read twice)
            if repeated.contains(r.id) {
                of.again.push(r.id);
                *of.times.entry(k).or_insert(1) += 1;
            } else {
                of.firsts.push(r.id);
            }
        }
    }
    for (table, of) in tables {
        let enough = match ctx.any {
            true => !of.again.is_empty(),
            false => of.again.len() >= 10 && ctx.worth(&of.again),
        };
        if !enough {
            continue;
        }
        let n = of.again.len();
        let times = of.times.values().copied().max().unwrap_or(2);
        Arc::make_mut(&mut claims.table).extend(of.again.iter().chain(&of.firsts));
        out.push(
            info(
                p(
                    "obs.relog",
                    &[
                        ("prefix", format!("{}/{}", table.0, table.1)),
                        ("n", n.to_string()),
                        ("times", times.to_string()),
                    ],
                ),
                ctx.of_records(&mut of.again.iter().copied()),
            )
            .weigh(n + of.firsts.len(), n, ctx.total)
            .saving_of(of.again)
            .keeping(of.firsts),
        );
    }
}
