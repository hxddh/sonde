//! The agent skill file (`.agents/skills/sonde/SKILL.md`) in step with sonde
//! and with docs/agents.md: every flag it names is one its command takes,
//! every field it names is one docs/agents.md describes, and it stays short.

use std::path::Path;
use std::process::Command;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn read(p: &str) -> String {
    std::fs::read_to_string(root().join(p)).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn help(sub: &str) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_sonde"))
        .args(["help", sub])
        .output()
        .unwrap();
    assert!(o.status.success(), "sonde help {sub}");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// What is in backticks and code blocks, a piece each.
fn quoted(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut block = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            block = !block;
            continue;
        }
        if block {
            out.push(line.trim().to_string());
            continue;
        }
        out.extend(line.split('`').skip(1).step_by(2).map(String::from));
    }
    out
}

#[test]
fn the_skill_file_names_only_flags_sonde_takes_and_fields_agents_md_describes() {
    let skill = read(".agents/skills/sonde/SKILL.md");
    assert!(skill.lines().count() <= 80, "SKILL.md is past 80 lines");
    // what agents read first: its name and when to use it
    let front: Vec<&str> = skill.lines().take_while(|l| !l.is_empty()).collect();
    assert_eq!(front.first(), Some(&"---"), "{front:?}");
    assert!(front.contains(&"name: sonde"), "{front:?}");
    assert!(
        front
            .iter()
            .any(|l| l.starts_with("description: ") && l.contains("S3")),
        "{front:?}"
    );
    let pieces = quoted(&skill);
    let mut wrong = Vec::new();
    // each command's flags in its help; a flag alone is `run`'s or `show`'s
    let mut helps = std::collections::BTreeMap::new();
    for piece in &pieces {
        let words: Vec<&str> = piece.split_whitespace().collect();
        let sub = match words.as_slice() {
            ["sonde", sub, ..] if !sub.starts_with('-') => *sub,
            [first, ..] if first.starts_with('-') => "run",
            _ => continue,
        };
        let text = helps.entry(sub).or_insert_with(|| help(sub));
        for w in words.iter().take_while(|w| **w != "--") {
            let flag = w.split('=').next().unwrap_or(w);
            let is_flag = flag.starts_with('-') && flag.len() > 1 && !flag.ends_with('-');
            let takes =
                |t: &str| t.contains(&format!("{flag} ")) || t.contains(&format!("{flag},"));
            let alone = words[0].starts_with('-');
            if is_flag && !takes(text) && !(alone && takes(&help("show"))) {
                wrong.push(format!("`{piece}`: sonde {sub} takes no {flag}"));
            }
        }
    }
    // each field it names, described where agents read them
    let agents = read("docs/agents.md").replace("[0]", "[]");
    for piece in &pieces {
        let field = piece.split_whitespace().next().unwrap_or_default();
        let top = field.split(['.', '[']).next().unwrap_or_default();
        if [
            "diagnoses",
            "since",
            "sinceMissing",
            "verify",
            "run",
            "trials",
        ]
        .contains(&top)
            && field.len() > top.len()
            && !agents.contains(&field.replace("[0]", "[]"))
        {
            wrong.push(format!("`{field}` is not in docs/agents.md"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The exit codes are written out once, in docs/cli.md; agents.md and the
/// skill quote the rows of `run`, `show` and `check`, word for word (38.0:
/// four copies had drifted to three words for one code).
#[test]
fn the_skills_exit_codes_are_agents_mds_word_for_word() {
    let skill = read(".agents/skills/sonde/SKILL.md");
    let agents = read("docs/agents.md");
    let rows: Vec<&str> = skill
        .lines()
        .skip_while(|l| *l != "## Exit codes")
        .filter(|l| l.starts_with("| `"))
        .collect();
    assert!(rows.len() >= 4, "{rows:?}");
    for row in rows {
        assert!(
            agents.lines().any(|l| l == row),
            "not in docs/agents.md: {row}"
        );
    }
    let cli = read("docs/cli.md");
    for doc in [&skill, &agents, &cli] {
        assert!(!doc.contains("not told"), "5 is `unclear`");
        assert!(
            !doc.contains("the command failed"),
            "6 is \"the program failed\""
        );
    }
}
