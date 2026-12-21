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

/// The exit codes are written out once, in docs/cli.md's table; agents.md
/// and the skill link to it and carry no table of their own (41.0: both
/// quoted a table a command each; 38.0: four copies had drifted to three
/// words for one code). The skill keeps `run --verdict`'s codes, the loop's.
#[test]
fn the_exit_codes_are_written_once_and_linked() {
    let skill = read(".agents/skills/sonde/SKILL.md");
    let agents = read("docs/agents.md");
    let cli = read("docs/cli.md");
    let llms = read("llms.txt");
    for (name, doc) in [("SKILL.md", &skill), ("agents.md", &agents)] {
        let section: Vec<&str> = doc
            .lines()
            .skip_while(|l| *l != "## Exit codes")
            .skip(1)
            .take_while(|l| !l.starts_with("## "))
            .collect();
        assert!(!section.is_empty(), "{name}: no exit codes section");
        assert!(
            !section.iter().any(|l| l.starts_with('|')),
            "{name}: a table of its own"
        );
        assert!(
            section.iter().any(|l| l.contains("cli.md#exit-codes")),
            "{name}: no link to cli.md#exit-codes"
        );
    }
    assert!(cli.contains("\n## Exit codes\n"));
    assert!(
        skill.contains("0 better, 1 worse, 3 the same, 5 unclear, 6 the program failed"),
        "the skill's run --verdict codes"
    );
    for doc in [&skill, &agents, &cli, &llms] {
        assert!(!doc.contains("not told"), "5 is `unclear`");
        assert!(
            !doc.contains("the command failed"),
            "6 is \"the program failed\""
        );
    }
}
