//! The files of a program a case shows: those that sent requests, the script
//! its command names, and the project's own files these take in (52.0: a
//! program of several files was judged by those that sent requests alone).
//! Python's, JavaScript's and Go's imports are followed, and a shell
//! script's calls. Of a program none of whose files is known (Go, a binary),
//! the folder the user named is read. Only source inside that folder is
//! ([`crate::code::text`]): what is installed is not the program's.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use reqlog::Record;

/// The most files looked at, and how deep a folder is.
const MOST: usize = 400;
const DEEP: usize = 12;

/// A file of the program's, and the lines of it that sent requests.
pub(super) type File = (String, BTreeSet<u32>);

/// Folders of a project that hold no source of its own.
const NOT_OURS: &[&str] = &[
    "node_modules",
    "target",
    "vendor",
    "third_party",
    "site-packages",
    "__pycache__",
    "dist",
    "build",
    "venv",
    "env",
];

struct Seen<'a> {
    dir: &'a Path,
    /// Each file by its place on the disk, once.
    known: HashSet<PathBuf>,
    out: Vec<File>,
    next: VecDeque<String>,
}

impl Seen<'_> {
    fn add(&mut self, file: String, lines: BTreeSet<u32>) -> bool {
        if self.out.len() >= MOST {
            return false;
        }
        let at = crate::code::find(self.dir, &file);
        match at.ok().filter(|f| f.inside) {
            Some(f) if self.known.insert(f.path.clone()) => {}
            Some(_) => return true,
            // (one that sent requests is said to be missing)
            None if lines.is_empty() => return false,
            None => {
                self.out.push((file, lines));
                return false;
            }
        }
        self.next.push_back(file.clone());
        self.out.push((file, lines));
        true
    }

    /// The first of these that is a file.
    fn any(&mut self, of: impl IntoIterator<Item = String>) -> bool {
        of.into_iter().any(|f| self.add(f, BTreeSet::new()))
    }

    /// The source files of one folder of `ext`, tests left out.
    fn folder(&mut self, folder: &str, ext: &str) {
        let Ok(all) = std::fs::read_dir(self.dir.join(folder)) else {
            return;
        };
        let mut names: Vec<String> = (all.flatten())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(ext) && !n.ends_with("_test.go"))
            .collect();
        names.sort();
        for n in names {
            self.add(join(folder, &n), BTreeSet::new());
        }
    }
}

/// `file` in `folder` (`..` and `.` taken away), `/` between.
fn join(folder: &str, file: &str) -> String {
    let mut out: Vec<&str> = folder
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    for part in file.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." && out.last().is_some_and(|l| *l != "..") {
            out.pop();
        } else {
            out.push(part);
        }
    }
    let root = if folder.starts_with('/') { "/" } else { "" };
    format!("{root}{}", out.join("/"))
}

fn parent(file: &str) -> &str {
    file.rfind('/').map_or("", |i| &file[..i.max(1)])
}

/// The files, those that sent requests first, by how many they sent, then
/// what they take in, in the order it is met. `named`: the user said the
/// folder is the program's.
pub(super) fn files(
    records: &[Record],
    command: Option<&str>,
    dir: Option<&Path>,
    named: bool,
) -> Vec<File> {
    let sent = super::files(records);
    let Some(dir) = dir else { return sent };
    let mut s = Seen {
        dir,
        known: HashSet::new(),
        out: Vec::new(),
        next: VecDeque::new(),
    };
    for (file, lines) in sent {
        s.add(file, lines);
    }
    started(command.unwrap_or_default(), &mut s);
    while let Some(file) = s.next.pop_front() {
        let Some(text) = crate::code::text(Some(dir), &file) else {
            continue;
        };
        let ext = file.rsplit('.').next().unwrap_or("");
        match ext {
            "py" => python(&file, &text, &mut s),
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "mts" | "cts" => {
                script(&file, &text, &mut s)
            }
            "go" => go(&file, &text, &mut s),
            "sh" | "bash" | "zsh" => {
                for l in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
                    started(l, &mut s);
                }
            }
            _ => {}
        }
    }
    // nothing says which files are the program's: the folder's own
    if named
        && !s
            .out
            .iter()
            .any(|(f, _)| crate::code::text(Some(dir), f).is_some())
    {
        s.out
            .extend(walk(dir).into_iter().map(|f| (f, BTreeSet::new())));
    }
    s.out
}

/// The files a command names: `python app.py`, `python -m jobs.load`,
/// `go run ./cmd/load`, `bash run.sh`.
fn started(command: &str, s: &mut Seen) {
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '|' | '&' | '(' | ')'))
        .filter(|w| !w.is_empty())
        .collect();
    for (i, w) in words.iter().enumerate() {
        let before = i.checked_sub(1).map_or("", |i| words[i]);
        if before == "-m" {
            let path = w.replace('.', "/");
            s.any([format!("{path}.py"), format!("{path}/__main__.py")]);
        } else if before == "run" && i >= 2 && words[i - 2].ends_with("go") && !w.ends_with(".go") {
            s.folder(&join("", w), ".go");
        } else if w.contains('.') && !w.starts_with('-') {
            // (a path on this disk as it is, any other in the folder)
            let file = match w.starts_with('/') {
                true => w.to_string(),
                false => join("", w),
            };
            if crate::code::text(Some(s.dir), &file).is_some() {
                s.add(file, BTreeSet::new());
            }
        }
    }
}

/// Python's `import a.b, c` and `from ..a import b, (c, d)`: the project's
/// own among them.
fn python(file: &str, text: &str, s: &mut Seen) {
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        let (module, names) = if let Some(rest) = line.strip_prefix("from ") {
            let Some((module, names)) = rest.split_once(" import ") else {
                continue;
            };
            let mut names = names.to_string();
            if names.contains('(') {
                while !names.contains(')') {
                    let Some(more) = lines.next() else { break };
                    names.push(' ');
                    names.push_str(more.split('#').next().unwrap_or(""));
                }
            }
            (module.trim().to_string(), names)
        } else if let Some(rest) = line.strip_prefix("import ") {
            (String::new(), rest.to_string())
        } else {
            continue;
        };
        let names = names
            .split('#')
            .next()
            .unwrap_or("")
            .replace(['(', ')'], "");
        let names: Vec<&str> = names
            .split(',')
            .filter_map(|n| n.split_whitespace().next())
            .collect();
        let up = module.len() - module.trim_start_matches('.').len();
        let bare = module.trim_start_matches('.').replace('.', "/");
        // where a module of that name would be
        let mut roots: Vec<String> = Vec::new();
        let mut at = parent(file);
        if up > 0 {
            for _ in 1..up {
                at = parent(at);
            }
            roots.push(at.to_string());
        } else {
            loop {
                roots.push(at.to_string());
                if at.is_empty() || at == "/" || roots.len() > DEEP {
                    break;
                }
                at = parent(at);
            }
            roots.push("src".into());
        }
        let mut find = |module: &str| {
            for r in &roots {
                let at = join(r, module);
                if s.any([format!("{at}.py"), format!("{at}/__init__.py")]) {
                    return true;
                }
            }
            false
        };
        if module.is_empty() {
            for n in names {
                find(&n.replace('.', "/"));
            }
            continue;
        }
        if !bare.is_empty() {
            find(&bare);
        }
        for n in names.iter().filter(|n| **n != "*") {
            find(&join(&bare, n));
        }
    }
}

/// JavaScript's and TypeScript's `from "./x"`, `import "./x"`,
/// `require("./x")`: those of a path.
fn script(file: &str, text: &str, s: &mut Seen) {
    const EXT: &[&str] = &[
        "", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".mts", ".cts",
    ];
    for line in text.lines() {
        if !["from", "import", "require"]
            .iter()
            .any(|w| line.contains(w))
        {
            continue;
        }
        for named in line.split(['"', '\'', '`']).skip(1).step_by(2) {
            if !named.starts_with("./") && !named.starts_with("../") {
                continue;
            }
            let at = join(parent(file), named);
            // (TypeScript names `x.ts` as `x.js`)
            let bare = at.strip_suffix(".js").unwrap_or(&at).to_string();
            let of = (EXT.iter().map(|e| format!("{at}{e}")))
                .chain(EXT.iter().skip(1).map(|e| format!("{bare}{e}")))
                .chain(EXT.iter().skip(1).map(|e| format!("{at}/index{e}")));
            let of: Vec<String> = of.collect();
            s.any(of);
        }
    }
}

/// A Go file's own package, and those of its module it imports.
fn go(file: &str, text: &str, s: &mut Seen) {
    s.folder(parent(file), ".go");
    let module = std::fs::read_to_string(s.dir.join("go.mod")).unwrap_or_default();
    let module = (module.lines()).find_map(|l| l.trim().strip_prefix("module "));
    let Some(module) = module.map(str::trim).filter(|m| !m.is_empty()) else {
        return;
    };
    for named in text.split('"').skip(1).step_by(2) {
        if let Some(rest) = named.strip_prefix(module).filter(|r| r.starts_with('/')) {
            s.folder(&join("", rest), ".go");
        }
    }
}

/// The source files of a folder: those that speak of S3 first, tests last.
fn walk(dir: &Path) -> Vec<String> {
    let mut found: Vec<(u8, String)> = Vec::new();
    let mut folders = vec![(String::new(), 0)];
    while let Some((at, deep)) = folders.pop() {
        let Ok(all) = std::fs::read_dir(dir.join(&at)) else {
            continue;
        };
        for e in all.flatten() {
            let Ok(name) = e.file_name().into_string() else {
                continue;
            };
            let Ok(kind) = e.file_type() else { continue };
            let path = join(&at, &name);
            if kind.is_dir() {
                if !name.starts_with('.') && !NOT_OURS.contains(&name.as_str()) && deep < DEEP {
                    folders.push((path, deep + 1));
                }
                continue;
            }
            if !kind.is_file() || found.len() >= MOST * 5 {
                continue;
            }
            let Some(text) = crate::code::text(Some(dir), &path) else {
                continue;
            };
            let text = text.to_ascii_lowercase();
            let test = path.contains("test");
            let rank = match (test, text.contains("s3") || text.contains("bucket")) {
                (false, true) => 0,
                (false, false) => 1,
                _ => 2,
            };
            found.push((rank, path));
        }
    }
    found.sort();
    found.into_iter().map(|(_, f)| f).take(MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(of: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (f, text) in of {
            let at = dir.path().join(f);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        dir
    }

    fn sent(from: &str) -> Record {
        let mut r = Record::default();
        (r.lists_mut().request_headers).push(reqlog::Header::new("x-sonde-caller", from));
        r
    }

    fn of(dir: &Path, records: &[Record], command: &str, named: bool) -> Vec<String> {
        let all = files(records, Some(command), Some(dir), named);
        all.into_iter().map(|(f, _)| f).collect()
    }

    #[test]
    fn what_a_python_program_takes_in_is_its_too() {
        let d = project(&[
            (
                "app.py",
                "import os\nimport boto3\nfrom etl import (\n  load,  # one\n  plan,\n)\nimport settings as s\n",
            ),
            ("settings.py", "X = 1\n"),
            ("etl/__init__.py", ""),
            (
                "etl/load.py",
                "from ..helpers import x\nfrom .store import put\nfrom . import names\n",
            ),
            ("etl/plan.py", "import etl.store\n"),
            ("etl/store.py", "def put(): pass\n"),
            ("etl/names.py", ""),
            ("unused.py", "import boto3\n"),
            ("boto3.txt", ""),
        ]);
        let got = of(
            d.path(),
            &[sent("etl/store.py:1 put")],
            "python app.py",
            false,
        );
        // the one that sent requests, the one that was started, what they take in
        assert_eq!(&got[..2], ["etl/store.py", "app.py"]);
        let mut rest = got[2..].to_vec();
        rest.sort();
        assert_eq!(
            rest,
            [
                "etl/__init__.py",
                "etl/load.py",
                "etl/names.py",
                "etl/plan.py",
                "settings.py"
            ]
        );
        // a module, by its name
        let got = of(d.path(), &[], "python -m etl.plan", false);
        assert_eq!(got[0], "etl/plan.py");
        // a file that sent requests and is not here is said to be missing
        assert_eq!(of(d.path(), &[sent("gone.py:3 f")], "", false), ["gone.py"]);
    }

    #[test]
    fn javascripts_paths_and_a_shell_scripts_calls_are_followed() {
        let d = project(&[
            (
                "run.sh",
                "#!/bin/sh\n# python old.py\nset -e\npython3 jobs/a.py && node web/b.mjs\n",
            ),
            ("old.py", ""),
            ("jobs/a.py", "import b\n"),
            ("jobs/b.py", ""),
            (
                "web/b.mjs",
                "import { x } from \"./lib/x.js\";\nconst y = require('../y');\nimport z from \"left-pad\";\n",
            ),
            ("web/lib/x.ts", ""),
            ("y/index.js", ""),
        ]);
        assert_eq!(
            of(d.path(), &[], "bash run.sh", false),
            [
                "run.sh",
                "jobs/a.py",
                "web/b.mjs",
                "jobs/b.py",
                "web/lib/x.ts",
                "y/index.js"
            ]
        );
    }

    #[test]
    fn a_go_programs_packages_and_a_folder_the_user_named() {
        let d = project(&[
            ("go.mod", "module acme.io/load\n\ngo 1.24\n"),
            (
                "cmd/load/main.go",
                "package main\nimport (\n \"fmt\"\n \"acme.io/load/store\"\n)\n",
            ),
            (
                "store/s3.go",
                "package store\nimport \"github.com/aws/aws-sdk-go-v2/service/s3\"\n",
            ),
            ("store/s3_test.go", "package store\n"),
            ("other/o.go", "package other\n"),
            ("vendor/x/x.go", "package x // s3\n"),
        ]);
        assert_eq!(
            of(d.path(), &[], "go run ./cmd/load", false),
            ["cmd/load/main.go", "store/s3.go"]
        );
        // a binary names none: nothing is guessed, unless its folder is named
        assert!(of(d.path(), &[], "./load", false).is_empty());
        assert_eq!(
            of(d.path(), &[], "./load", true),
            [
                "store/s3.go",
                "cmd/load/main.go",
                "other/o.go",
                "store/s3_test.go"
            ]
        );
        // nothing outside the folder
        let out = d.path().join("cmd");
        assert!(of(&out, &[], "bash ../store/s3.go", false).is_empty());
    }
}
