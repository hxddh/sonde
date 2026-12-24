//! What a whole run went to and what called what, as text: the bar of its
//! states, a lane per process, the tree of calls (`show --by state|path`).

use std::path::Path;

use sonde_analysis::run::RunHeader;
use sonde_analysis::view::Analysis;
use sonde_analysis::whole::{Node, State, Whole};

use super::show::By;
use crate::output::{self, Format};

/// The bar's width, in characters.
const WIDE: usize = 60;
/// The states a line says; `--by state` has them all.
const FEW: usize = 6;

/// A state's letter in the bar where there are no colours, and its colour.
fn mark(s: State) -> (char, &'static str) {
    match s {
        State::Starting => ('^', "90"),
        State::Loading => ('l', "36"),
        State::Computing => ('#', "34"),
        State::Store => ('=', "33"),
        State::Threads => ('t', "35"),
        State::Sleeping => ('z', "35"),
        State::Children => ('p', "35"),
        State::Network => ('n', "32"),
        State::Waiting => ('.', "90"),
        State::Ending => ('$', "90"),
        State::Unknown => ('?', "90"),
    }
}

/// A strip of slices as a bar of `WIDE`: each character the state most of
/// its slices had.
fn bar(strip: &[u8], states: &[State], color: bool) -> String {
    let of = |i: u8| states.get(i as usize).copied();
    let mut out = String::new();
    for at in 0..WIDE {
        let (a, b) = (at * strip.len() / WIDE, (at + 1) * strip.len() / WIDE);
        let mut seen: Vec<(State, usize)> = Vec::new();
        for s in strip[a..b.max(a + 1).min(strip.len())]
            .iter()
            .filter_map(|i| of(*i))
        {
            match seen.iter_mut().find(|(x, _)| *x == s) {
                Some((_, n)) => *n += 1,
                None => seen.push((s, 1)),
            }
        }
        // (the first of two as many)
        let most = seen.iter().rev().max_by_key(|(_, n)| *n).map(|(s, _)| *s);
        match most {
            Some(s) if color => {
                out.push_str(&format!("\x1b[{}m█\x1b[0m", mark(s).1));
            }
            Some(s) => out.push(mark(s).0),
            None => out.push(' '),
        }
    }
    out
}

/// The bar of a whole run, what its parts are, and the longest stretch with
/// nothing done.
pub(super) fn lines(w: &Whole, color: bool) -> Vec<String> {
    if w.parts.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<_> = w.parts.iter().collect();
    parts.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    let key: Vec<String> = parts
        .iter()
        .take(FEW)
        .filter(|p| p.share >= 0.005)
        .map(|p| {
            let mark = match color {
                true => format!("\x1b[{}m█\x1b[0m", mark(p.state).1),
                false => mark(p.state).0.to_string(),
            };
            format!("{mark} {} {}", p.state.text(), output::duration(p.ms))
        })
        .collect();
    let mut out = vec![w.text.clone()];
    out.push(format!(
        "{} {}",
        bar(&w.strip, &w.states, color),
        output::duration(w.ms)
    ));
    out.push(key.join("  "));
    out.extend(w.quiet.as_ref().map(|q| q.text.clone()));
    out
}

pub(super) fn print(
    a: &Analysis,
    header: &RunHeader,
    file: &Path,
    by: By,
    format: Format,
) -> anyhow::Result<i32> {
    use std::io::IsTerminal;
    let color = std::io::stdout().is_terminal();
    if let Format::Json = format {
        let (name, v) = match by {
            By::Path => ("paths", serde_json::json!(a.why.paths)),
            _ => ("whole", serde_json::json!(a.why.whole)),
        };
        let mut doc = serde_json::json!({
            "run": super::show::run_json(header, file, a.summary.requests == 0, true),
        });
        doc[name] = v;
        super::show::lean(&mut doc[name]);
        output::rounded(&mut doc[name], name);
        output::print_json(&doc);
        return Ok(0);
    }
    if let Some(c) = &header.command {
        println!("{}", super::record::paint(&format!("$ {c}"), "1", color));
    }
    let lines = match by {
        By::Path => paths(a, color),
        _ => states(a, color),
    };
    if lines.is_empty() {
        println!("{}", none(by));
    }
    for l in lines {
        println!("{l}");
    }
    Ok(0)
}

fn none(by: By) -> &'static str {
    match by {
        By::Path => {
            "nothing said which code sent the requests: record the program with `sonde run -- <command>` (Python, JavaScript, Java)"
        }
        _ => "its times are not known: record the program with `sonde run -- <command>`",
    }
}

fn states(a: &Analysis, color: bool) -> Vec<String> {
    let Some(w) = &a.why.whole else {
        return Vec::new();
    };
    let mut out = lines(w, color);
    let mut rows = Vec::new();
    let mut parts: Vec<_> = w.parts.iter().collect();
    parts.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    for p in parts {
        rows.push(vec![
            p.state.text(),
            output::duration(p.ms),
            sonde_fmt::percent(p.share),
            String::new(),
        ]);
        for l in &p.lines {
            rows.push(vec![
                String::new(),
                output::duration(l.ms),
                sonde_fmt::percent(l.ms / w.ms.max(1e-9)),
                l.place.clone(),
            ]);
        }
    }
    out.push(String::new());
    let table = output::table(&["state", "time", "of the run", "at"], &rows);
    out.extend(table.to_string().lines().map(|l| l.trim_end().to_string()));
    if !w.processes.is_empty() {
        out.push(String::new());
        out.extend(w.processes.iter().map(|l| {
            format!(
                "{} process {} · {} requests · computing {} · waiting for the store {}",
                bar(&l.strip, &w.states, color),
                l.pid,
                output::grouped(l.requests as u64),
                output::duration(l.computing_ms),
                output::duration(l.store_ms),
            )
        }));
    }
    if w.more_processes > 0 {
        out.push(format!("… and {} more processes", w.more_processes));
    }
    out
}

fn paths(a: &Analysis, color: bool) -> Vec<String> {
    let Some(p) = a.why.paths.as_ref().filter(|p| !p.nodes.is_empty()) else {
        return Vec::new();
    };
    let currency = &a.profile.cost.currency;
    let priced = p.nodes.iter().any(|n| n.cost > 0.0);
    let depths = depths(&p.nodes);
    let last = |i: usize| {
        p.nodes[i + 1..]
            .iter()
            .zip(&depths[i + 1..])
            .take_while(|(_, d)| **d >= depths[i])
            .all(|(_, d)| *d != depths[i])
    };
    let mut open: Vec<bool> = Vec::new();
    let mut rows = Vec::new();
    for (i, n) in p.nodes.iter().enumerate() {
        open.truncate(depths[i]);
        let ends = last(i);
        let mut tree: String = open
            .iter()
            .skip(1)
            .map(|o| if *o { "│ " } else { "  " })
            .collect();
        if depths[i] > 0 {
            tree.push_str(if ends { "└ " } else { "├ " });
        }
        open.push(!ends);
        let mut row = vec![
            format!("{tree}{}", n.place),
            output::grouped(n.requests as u64),
            output::duration(n.store_ms),
            output::duration(n.own_ms),
            sonde_fmt::bytes(n.bytes),
        ];
        if priced {
            row.push(sonde_analysis::program::money_text(n.cost, currency));
        }
        rows.push(row);
    }
    let mut heads = vec!["called from", "requests", "store", "itself", "bytes"];
    if priced {
        heads.push("cost");
    }
    let mut out = vec![super::record::paint(&p.text, "1", color)];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    if p.unnamed > 0 {
        out.push(format!(
            "{} requests whose caller nothing said",
            output::grouped(p.unnamed as u64)
        ));
    }
    if p.more > 0 {
        out.push(format!("… and {} more, each under a thousandth", p.more));
    }
    out
}

/// How deep each node is: a node is after its caller.
fn depths(nodes: &[Node]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::with_capacity(nodes.len());
    for n in nodes {
        out.push(usize::try_from(n.parent).map_or(0, |p| out[p] + 1));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_says_each_part_by_its_state() {
        let strip: Vec<u8> = (0..120).map(|i| u8::from(i >= 60)).collect();
        let b = bar(&strip, &[State::Loading, State::Store], false);
        assert_eq!(b, format!("{}{}", "l".repeat(30), "=".repeat(30)));
    }
}
