//! What a whole run went to and what called what, as text: the bar of its
//! states, a lane per process, the tree of calls, what decided how long it
//! took and what its retries cost (`show --by state|path|critical|retry`),
//! and what became of its bytes and the order it needed (`data`, `order`).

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
        State::Client => ('c', "34"),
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
                out.push_str(&sonde_fmt::colour(mark(s).1, "█"));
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
                true => sonde_fmt::colour(mark(p.state).1, "█"),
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
            By::Critical => ("critical", serde_json::json!(a.why.critical)),
            By::Retry => ("retries", serde_json::json!(a.why.retries)),
            By::Data => ("data", serde_json::json!(a.why.data)),
            By::Order => ("order", serde_json::json!(a.why.order)),
            By::Publish => ("publishing", serde_json::json!(a.why.publishing)),
            By::History => ("history", serde_json::json!(a.why.history)),
            By::Origin => ("origins", serde_json::json!(a.why.origins)),
            By::Failure => ("aftermath", serde_json::json!(a.why.aftermath)),
            By::Overwrite => ("over", serde_json::json!(a.why.over)),
            By::Premise => ("premises", serde_json::json!(a.why.premises)),
            By::Arrival => ("came", serde_json::json!(a.why.came)),
            By::Listing => ("taken", serde_json::json!(a.why.taken)),
            By::Lineage => ("lineage", serde_json::json!(a.why.lineage)),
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
        By::Critical => critical(a, color),
        By::Retry => retries(a),
        By::Data => data(a),
        By::Order => order(a),
        By::Publish => publishing(a),
        By::History => history(a),
        By::Origin => origins(a),
        By::Failure => aftermath(a),
        By::Overwrite => over(a),
        By::Premise => premises(a),
        By::Arrival => came(a),
        By::Listing => taken(a),
        By::Lineage => lineage(a),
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
        By::Critical => "a run of one request, or with no times of its own, has no path to say",
        By::Retry => "no request was sent again after a failure",
        By::Data => "no byte of an object was read or written",
        By::Publish => "it wrote no marker beside data, and deleted nothing before its replacement",
        By::History => "it wrote no object more than once",
        By::Origin => "no key it asked for came of an answer before: nothing it shows had to wait",
        By::Failure => "no request failed",
        By::Overwrite => "no write took the place of another of the run's",
        By::Premise => "nothing its requests show it to rest on",
        By::Arrival => "nothing came to a folder it had listed",
        By::Lineage => "it wrote nothing of what it had read",
        By::Listing => "it listed no folder, or no answer said how many names it gave",
        By::Order => {
            "nothing went one after another: ten requests or more, each sent once the one before it was answered"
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

/// The run's critical path: its bar (a letter each of its groups, `·` the
/// program itself, `z` waiting to send one again), and a row a group.
fn critical(a: &Analysis, color: bool) -> Vec<String> {
    let Some(c) = &a.why.critical else {
        return Vec::new();
    };
    const COLORS: [&str; 6] = ["33", "34", "35", "36", "32", "31"];
    let letter = |g: i32| (b'a' + (g as u8).min(24)) as char;
    let mark = |g: i32| match g {
        0.. if color => sonde_fmt::colour(COLORS[g as usize % COLORS.len()], "█"),
        0.. => letter(g).to_string(),
        -1 => "·".into(),
        -3 => "z".into(),
        _ => "?".into(),
    };
    let bar: String = (0..WIDE)
        .map(|i| {
            let (x, y) = (i * c.strip.len() / WIDE, (i + 1) * c.strip.len() / WIDE);
            // (the first of two as many)
            let of = &c.strip[x..y];
            let n = |g: i32| of.iter().filter(|o| **o == g).count();
            mark(of.iter().rev().copied().max_by_key(|g| n(*g)).unwrap_or(-1))
        })
        .collect();
    let mut out = vec![c.text.clone()];
    out.push(format!(
        "{bar} {}",
        output::duration(c.request_ms + c.own_ms + c.retry_ms)
    ));
    out.push(String::new());
    let rows: Vec<Vec<String>> = c
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            vec![
                mark(i as i32),
                format!("{} {}", g.kind, g.on).trim_end().to_string(),
                output::grouped(g.requests as u64),
                output::duration(g.ms),
                sonde_fmt::percent(g.share),
                output::duration(g.own_ms),
                g.place.clone().unwrap_or_default(),
            ]
        })
        .collect();
    let heads = [
        "",
        "operation",
        "on the path",
        "time",
        "of the run",
        "program before",
        "at",
    ];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    out
}

/// What became of a request's bytes, in words.
fn became(x: sonde_analysis::used::As) -> &'static str {
    use sonde_analysis::used::As::*;
    match x {
        First => "read for the first time",
        Again => "read again",
        Copied => "copied through the program",
        Left => "left unread to its end",
        New => "written",
        Same => "written as it was",
        Replaced => "written, then written over",
        Failed => "failed",
    }
}

/// What became of the bytes the run moved, and the way they went: the
/// folder, the line, the bytes.
fn data(a: &Analysis) -> Vec<String> {
    let Some(d) = &a.why.data else {
        return Vec::new();
    };
    let all = (d.read.bytes + d.written.bytes).max(1) as f64;
    let mut out = vec![d.text.clone(), String::new()];
    let rows: Vec<Vec<String>> = d
        .read
        .parts
        .iter()
        .chain(&d.written.parts)
        .map(|x| {
            vec![
                became(x.became).into(),
                sonde_fmt::bytes(x.bytes),
                sonde_fmt::percent(x.bytes as f64 / all),
                output::grouped(x.requests as u64),
            ]
        })
        .collect();
    let table = output::table(&["", "bytes", "of all moved", "requests"], &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    out.push(String::new());
    let rows: Vec<Vec<String>> = d
        .ways
        .iter()
        .map(|w| {
            vec![
                match w.op {
                    "read" => "from".into(),
                    _ => "to".into(),
                },
                w.folder.clone().unwrap_or("others".into()),
                sonde_fmt::bytes(w.bytes),
                became(w.became).into(),
                w.place.clone().unwrap_or_default(),
            ]
        })
        .collect();
    let table = output::table(&["", "folder", "bytes", "", "at"], &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    out
}

/// What of the requests sent one after another could go at once, a row a
/// loop: its rounds, and what the later of them wait for.
fn order(a: &Analysis) -> Vec<String> {
    let Some(o) = &a.why.order else {
        return Vec::new();
    };
    let rows: Vec<Vec<String>> = o
        .loops
        .iter()
        .map(|l| {
            vec![
                format!("{} {}", l.kind, l.on),
                output::grouped(l.requests as u64),
                output::duration(l.now_ms),
                output::duration(l.at_once_ms),
                output::grouped((l.rounds.len() + l.more_rounds) as u64),
                match l.waits.first() {
                    Some(f) => sonde_analysis::phrase::en_of(f.what.said(), &Default::default()),
                    None => "nothing".into(),
                },
                l.place.clone().unwrap_or_default(),
            ]
        })
        .collect();
    let heads = [
        "one after another",
        "requests",
        "now",
        "at once",
        "rounds",
        "waits for",
        "at",
    ];
    let mut out = vec![o.text.clone(), String::new()];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    out
}

/// What the run wrote, marked and deleted, in the order each began, and the
/// stretches in which a crash leaves what it should not.
fn publishing(a: &Analysis) -> Vec<String> {
    use sonde_analysis::publish::{Does, What};
    let Some(w) = &a.why.publishing else {
        return Vec::new();
    };
    let from = |ms: f64| format!("+{}", output::duration(ms));
    let mut rows: Vec<Vec<String>> = (w.steps.iter())
        .filter_map(|s| {
            let (first, last) = (s.spans.first()?, s.spans.last()?);
            Some(vec![
                match s.does {
                    Does::Write => "written".into(),
                    Does::Mark => "marker".into(),
                    Does::Delete => "deleted".into(),
                },
                s.on.clone(),
                output::grouped(s.requests as u64),
                from(first.from_ms),
                from(last.to_ms),
                s.place.clone().unwrap_or_default(),
            ])
        })
        .collect();
    rows.extend(w.gaps.iter().map(|g| {
        vec![
            "at risk".into(),
            match g.what {
                What::Gone => "deleted, and not replaced yet".into(),
                What::Early => "marked, and not there yet".into(),
            },
            output::grouped(g.objects as u64),
            from(g.from_ms),
            from(g.to_ms),
            String::new(),
        ]
    }));
    let mut out = vec![w.text.clone()];
    let add = |out: &mut Vec<String>, heads: &[&str], rows: &[Vec<String>]| {
        out.push(String::new());
        let table = output::table(heads, rows).to_string();
        out.extend(table.lines().map(|l| l.trim_end().to_string()));
    };
    if !rows.is_empty() {
        add(&mut out, &["", "", "requests", "from", "to", "at"], &rows);
    }
    // each table's versions: what each brought, how long its files waited,
    // and whether anything held it
    for t in &w.tables {
        let of: Vec<Vec<String>> = (t.versions.iter())
            .map(|c| {
                vec![
                    c.version.clone().unwrap_or_default(),
                    output::grouped(c.n as u64),
                    output::grouped(c.files as u64),
                    from(c.from_ms),
                    output::duration(c.sent_ms - c.wrote_ms),
                    from(c.to_ms),
                    if c.held { "" } else { "no condition or lock" }.into(),
                ]
            })
            .collect();
        add(
            &mut out,
            &[
                &t.name,
                "commits",
                "files",
                "from",
                "waited",
                "committed",
                "",
            ],
            &of,
        );
        out.push(t.text.clone());
    }
    if w.more_tables > 0 {
        out.push(format!(
            "… and {} more",
            output::grouped(w.more_tables as u64)
        ));
    }
    out
}

/// Where the keys came from, a row a kind of request and folder.
fn origins(a: &Analysis) -> Vec<String> {
    use sonde_analysis::origins::How;
    let Some(o) = &a.why.origins else {
        return Vec::new();
    };
    let from = |ms: f64| format!("+{}", output::duration(ms));
    let rows: Vec<Vec<String>> = (o.steps.iter().enumerate())
        .filter_map(|(i, s)| {
            let (first, last) = (s.spans.first()?, s.spans.last()?);
            let of = match s.from {
                Some(f) if f == i => " the one before".into(),
                Some(f) => format!(" {}", f + 1),
                None => String::new(),
            };
            Some(vec![
                (i + 1).to_string(),
                s.kind.clone(),
                s.on.clone(),
                match s.how {
                    How::Given => "the program's own".into(),
                    How::Named => format!("named by{of}"),
                    How::Listed => format!("listed by{of}"),
                    How::Page => "the page before".into(),
                    How::Written => format!("written by{of}"),
                },
                output::grouped(s.requests as u64),
                output::grouped(s.at_once as u64),
                s.could.map_or(String::new(), |n| output::grouped(n as u64)),
                from(first.from_ms),
                from(last.to_ms),
                s.place.clone().unwrap_or_default(),
            ])
        })
        .collect();
    let mut out = vec![o.text.clone(), String::new()];
    let heads = [
        "", "kind", "on", "its keys", "requests", "at once", "could", "from", "to", "at",
    ];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    if o.more_steps > 0 {
        out.push(format!(
            "… and {} more",
            output::grouped(o.more_steps as u64)
        ));
    }
    out
}

/// What became of the calls that failed, a row a kind, line and end.
fn aftermath(a: &Analysis) -> Vec<String> {
    use sonde_analysis::aftermath::Fate;
    let Some(x) = &a.why.aftermath else {
        return Vec::new();
    };
    let rows: Vec<Vec<String>> = (x.groups.iter())
        .map(|g| {
            vec![
                output::grouped(g.calls as u64),
                g.kind.clone(),
                g.failed.clone(),
                match g.became {
                    Fate::WentOn => "never answered; went on".into(),
                    Fate::Stopped => "never answered; ended with an error".into(),
                    Fate::Unknown => "never answered".into(),
                    Fate::Again => "sent again, answered".into(),
                    Fate::Told => "a condition not met".into(),
                },
                output::grouped(g.attempts as u64),
                format!("#{}", g.first),
                g.place.clone().unwrap_or_default(),
            ]
        })
        .collect();
    let mut out = vec![x.text.clone(), String::new()];
    let heads = ["calls", "kind", "failed", "then", "attempts", "first", "at"];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    if x.more > 0 {
        out.push(format!("… and {} more", output::grouped(x.more as u64)));
    }
    out
}

/// A premise in three lines: what must hold and where, what breaks it, how
/// to make sure of it.
pub(super) fn premise(x: &sonde_analysis::premises::Premise, color: bool) -> Vec<String> {
    let at = match (&x.looked, &x.acted) {
        (Some(l), Some(a)) if l != a => format!(" · {l} → {a}"),
        (_, Some(a)) | (Some(a), None) => format!(" · {a}"),
        _ => format!(" · #{}", x.at),
    };
    let dim = |s: String| super::record::paint(&s, "2", color);
    let mut out = vec![
        format!("- {}{}", x.text, dim(at)),
        dim(format!("  breaks: {}", x.breaks)),
        dim(format!("  ensure: {}", x.ensure)),
    ];
    if let Some(t) = x.trial {
        out.push(dim(format!("  try it: sonde run --trial={t}")));
    }
    out
}

fn premises(a: &Analysis) -> Vec<String> {
    use std::io::IsTerminal;
    let Some(x) = &a.why.premises else {
        return Vec::new();
    };
    let color = std::io::stdout().is_terminal();
    let mut out = vec![x.text.clone()];
    out.extend(x.premises.iter().flat_map(|x| premise(x, color)));
    if x.more > 0 {
        out.push(format!("… and {} more", output::grouped(x.more as u64)));
    }
    if !x.windows.is_empty() {
        let rows: Vec<Vec<String>> = (x.windows.iter().take(12))
            .map(|w| {
                vec![
                    w.key.clone(),
                    output::duration(w.to_ms - w.from_ms),
                    format!("#{} → #{}", w.look, w.act),
                    match (w.broken, w.held) {
                        (true, _) => "another write came in it".into(),
                        (_, true) => "held to a condition".into(),
                        _ => String::new(),
                    },
                ]
            })
            .collect();
        out.push(String::new());
        let table = output::table(&["key", "open for", "from → to", ""], &rows).to_string();
        out.extend(table.lines().map(|l| l.trim_end().to_string()));
        let more = x.windows.len().saturating_sub(12) + x.more_windows;
        if more > 0 {
            out.push(format!("… and {} more", output::grouped(more as u64)));
        }
    }
    out
}

/// What came to a folder listed, those never asked for first.
fn came(a: &Analysis) -> Vec<String> {
    use sonde_analysis::came::Fate;
    const ROWS: usize = 20;
    let Some(x) = &a.why.came else {
        return Vec::new();
    };
    let mut all: Vec<_> = x.objects.iter().collect();
    all.sort_by_key(|o| o.fate);
    let rows: Vec<Vec<String>> = (all.iter().take(ROWS))
        .map(|o| {
            vec![
                o.key.clone(),
                output::duration(o.came_ms),
                (o.asked_ms).map_or(String::new(), |t| {
                    output::duration((t - o.came_ms).max(0.0))
                }),
                match o.fate {
                    Fate::Missed => "never asked for, though a listing was to show it".into(),
                    Fate::Unlooked => "came after the last listing".into(),
                    Fate::Left => "not asked for".into(),
                    Fate::Asked => String::new(),
                },
            ]
        })
        .collect();
    let mut out = vec![x.text.clone(), String::new()];
    let table = output::table(&["key", "came at", "asked for after", ""], &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    let more = x.came - rows.len();
    if more > 0 {
        out.push(format!("… and {} more", output::grouped(more as u64)));
    }
    if x.more_folders > 0 {
        out.push(format!(
            "… and objects came to {} more folder{} it lists",
            x.more_folders,
            if x.more_folders == 1 { "" } else { "s" }
        ));
    }
    out
}

/// The names its listings gave, a row a folder.
fn taken(a: &Analysis) -> Vec<String> {
    let Some(x) = &a.why.taken else {
        return Vec::new();
    };
    let rows: Vec<Vec<String>> = (x.folders.iter())
        .map(|f| {
            vec![
                f.folder.clone(),
                output::grouped(f.requests as u64),
                output::grouped(f.names),
                f.objects.map(output::grouped).unwrap_or_default(),
                output::grouped(f.asked),
                f.place.clone().unwrap_or_default(),
            ]
        })
        .collect();
    let mut out = vec![x.text.clone(), String::new()];
    let heads = ["folder", "listings", "names", "objects", "asked for", "at"];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    if x.more > 0 {
        out.push(format!("… and {} more", output::grouped(x.more as u64)));
    }
    out
}

/// What each output was made of, those wrong first.
fn lineage(a: &Analysis) -> Vec<String> {
    use sonde_analysis::lineage::Fate;
    let Some(x) = &a.why.lineage else {
        return Vec::new();
    };
    let file = |key: &str| key.rsplit('/').next().unwrap_or(key).to_string();
    let rows: Vec<Vec<String>> = (x.outputs.iter())
        .map(|o| {
            let mut of: Vec<String> = (o.inputs.iter().take(3))
                .map(|i| match i.stale_ms {
                    Some(ms) => {
                        let at = output::duration(ms);
                        format!("{} (replaced at +{at})", file(&i.key))
                    }
                    None => file(&i.key),
                })
                .collect();
            let more = o.inputs.len().saturating_sub(3) + o.more_inputs;
            if more > 0 {
                of.push(format!("{} more", output::grouped(more as u64)));
            }
            vec![
                o.key.clone(),
                of.join(", "),
                format!("+{}", output::duration(o.wrote_ms)),
                match o.fate {
                    Fate::Stands => String::new(),
                    Fate::Used => "gone once read".into(),
                    Fate::Lost => "written over, never read".into(),
                },
                o.place.clone().unwrap_or_default(),
            ]
        })
        .collect();
    let mut out = vec![x.text.clone(), String::new()];
    let heads = ["output", "made of", "written", "then", "at"];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    if x.more > 0 {
        out.push(format!("… and {} more", output::grouped(x.more as u64)));
    }
    out
}

/// Which writes took the place of others, a row a pair of lines.
fn over(a: &Analysis) -> Vec<String> {
    use sonde_analysis::over::Was;
    let Some(x) = &a.why.over else {
        return Vec::new();
    };
    let rows: Vec<Vec<String>> = (x.groups.iter())
        .map(|g| {
            vec![
                output::grouped(g.writes as u64),
                g.on.clone(),
                g.first.clone().unwrap_or_default(),
                g.then.clone().unwrap_or_default(),
                match g.was {
                    Was::Unread => "never read".into(),
                    Was::Read => "read before".into(),
                    Was::Same => "the same contents".into(),
                },
                output::grouped(g.at_once as u64),
                g.key.clone(),
            ]
        })
        .collect();
    let mut out = vec![x.text.clone(), String::new()];
    let heads = [
        "writes",
        "on",
        "of",
        "replaced by",
        "it was",
        "at once",
        "such as",
    ];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
    if x.more > 0 {
        out.push(format!("… and {} more", output::grouped(x.more as u64)));
    }
    out
}

/// What a few objects went through, a row a version.
fn history(a: &Analysis) -> Vec<String> {
    let Some(h) = &a.why.history else {
        return Vec::new();
    };
    let from = |ms: f64| format!("+{}", output::duration(ms));
    let mut out = vec![h.text.clone()];
    for o in &h.objects {
        let rows: Vec<Vec<String>> = (o.lives.iter())
            .map(|l| {
                let late = l.reads.iter().filter(|r| r.outlived).count();
                vec![
                    output::grouped(l.n as u64),
                    l.from_ms.map_or("before the run".into(), from),
                    match l.to_ms {
                        Some(t) if l.deleted => format!("{} (deleted)", from(t)),
                        Some(t) => from(t),
                        None => "still there".into(),
                    },
                    l.bytes.map(sonde_fmt::bytes).unwrap_or_default(),
                    output::grouped((l.reads.len() + l.more_reads) as u64),
                    match late {
                        0 => String::new(),
                        n => output::grouped(n as u64),
                    },
                    l.place.clone().unwrap_or_default(),
                ]
            })
            .collect();
        let heads = [
            "version",
            "written",
            "replaced",
            "bytes",
            "reads",
            "ended after",
            "at",
        ];
        out.push(String::new());
        out.push(o.key.clone());
        let table = output::table(&heads, &rows).to_string();
        out.extend(table.lines().map(|l| l.trim_end().to_string()));
    }
    out
}

/// What the run's retries cost it, a row a group.
fn retries(a: &Analysis) -> Vec<String> {
    let Some(r) = &a.why.retries else {
        return Vec::new();
    };
    let currency = &a.profile.cost.currency;
    let mut out = vec![r.text.clone()];
    out.push(format!(
        "failed attempts {} · waiting to send again {} · {} · {}",
        output::duration(r.failed_ms),
        output::duration(r.wait_ms),
        sonde_fmt::bytes(r.bytes),
        sonde_analysis::program::money_text(r.cost, currency),
    ));
    out.push(String::new());
    let rows: Vec<Vec<String>> = r
        .groups
        .iter()
        .map(|g| {
            vec![
                format!("{} {}", g.kind, g.on).trim_end().to_string(),
                g.failed.clone(),
                output::grouped(g.calls as u64),
                output::grouped(g.again as u64),
                output::grouped(g.gave_up as u64),
                output::duration(g.lost_ms),
                output::duration(g.failed_ms + g.wait_ms),
                g.place.clone().unwrap_or_default(),
            ]
        })
        .collect();
    let heads = [
        "operation",
        "failed",
        "calls",
        "again",
        "given up",
        "run stood still",
        "in all",
        "at",
    ];
    let table = output::table(&heads, &rows).to_string();
    out.extend(table.lines().map(|l| l.trim_end().to_string()));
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
