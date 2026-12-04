//! A setting's fix made in the program's own file: the one line
//! [`crate::engines::locate`] found (`conf/slatedb.toml:4`), its value
//! replaced by the one the fix gives, nothing else in the file touched.
//! Only a file of settings (TOML, YAML, INI, properties, `.env`, SQL, a
//! shell script), and only a line that sets the key to a value of its own:
//! code, a comment, or a value already the fix's is no edit. The file as it
//! was is kept first, and the edit undone only while the line is still the
//! one written.

use std::path::{Path, PathBuf};

use crate::engines::Setting;

/// An edit of one line, planned: shown before it is made, made only as shown.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    /// The file, as it is on this machine.
    pub file: PathBuf,
    /// Where, as the fix names it (`conf/slatedb.toml:4`).
    pub place: String,
    /// The line's number, from 1.
    pub line: usize,
    pub before: String,
    pub after: String,
}

/// The files a person sets things in, by extension, and a `.env` by name.
const SETTINGS_FILES: &[&str] = &[
    "toml",
    "ini",
    "conf",
    "cfg",
    "properties",
    "env",
    "yaml",
    "yml",
    "sql",
    "sh",
];

fn settings_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    name == ".env"
        || name.starts_with(".env.")
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SETTINGS_FILES.contains(&e.to_ascii_lowercase().as_str()))
}

/// What `s`'s fix changes in the folder the program ran in (`cwd`): its
/// line at `s.at`, the value after its key replaced. None where that is no
/// exact edit.
pub fn plan(cwd: &Path, s: &Setting) -> Option<Edit> {
    let at = s.at.as_deref()?;
    let (rel, n) = at.rsplit_once(':')?;
    let n: usize = n.parse().ok().filter(|n| *n > 0)?;
    // inside the folder, by a path of its own
    if Path::new(rel).is_absolute() || rel.split(['/', '\\']).any(|p| p == "..") {
        return None;
    }
    let file = cwd.join(rel);
    if !settings_file(&file) || !file.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&file).ok()?;
    let before = text.split('\n').nth(n - 1)?;
    let before = before.strip_suffix('\r').unwrap_or(before);
    let names: Vec<&str> = std::iter::once(s.key.as_str())
        .chain(s.also.iter().copied())
        .collect();
    let sql = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("sql"));
    let toml = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
    let after = edited(before, &names, &s.value, toml, sql)?;
    Some(Edit {
        file,
        place: at.to_string(),
        line: n,
        before: before.to_string(),
        after,
    })
}

/// `line` with the value after one of `names` made `value`; none where the
/// line is a comment, sets none of them to a value, or already sets it.
fn edited(line: &str, names: &[&str], value: &str, toml: bool, sql: bool) -> Option<String> {
    let t = line.trim_start();
    if t.starts_with('#')
        || t.starts_with("//")
        || t.starts_with(';')
        || (sql && t.starts_with("--"))
    {
        return None;
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for name in names {
        for (i, _) in line.match_indices(name) {
            let end = i + name.len();
            let before = line[..i].chars().next_back();
            let after = line[end..].chars().next();
            if before.is_some_and(word) || after.is_some_and(word) {
                continue;
            }
            // a flag that is there is the flag set: nothing to change
            if name.starts_with("--") && value == "true" {
                return None;
            }
            // its separator: `=` or `:`, else (a flag's) a space
            let rest = &line[end..];
            let gap = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            let mut v = end + gap;
            match line[v..].chars().next() {
                Some('=') | Some(':') => {
                    v += 1;
                    v += line[v..].len() - line[v..].trim_start_matches([' ', '\t']).len();
                }
                Some(_) if name.starts_with("--") && gap > 0 => {}
                _ => continue,
            }
            let tail = &line[v..];
            let (old, quote, len) = match tail.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let close = tail[1..].find(q)?;
                    (&tail[1..1 + close], Some(q), close + 2)
                }
                _ => {
                    let len = tail
                        .find(|c: char| c.is_whitespace() || matches!(c, ';' | ',' | '#' | ')'))
                        .unwrap_or(tail.len());
                    (&tail[..len], None, len)
                }
            };
            if old.is_empty() || old.contains('(') {
                return None;
            }
            if old.eq_ignore_ascii_case(value) {
                return None;
            }
            let bare = value == "true" || value == "false" || value.parse::<f64>().is_ok();
            let new = match quote {
                Some(q) => format!("{q}{value}{q}"),
                None if toml && !bare => format!("\"{value}\""),
                None => value.to_string(),
            };
            return Some(format!("{}{new}{}", &line[..v], &line[v + len..]));
        }
    }
    None
}

/// The text of `file` with its line `n` (from 1) `from` made `to`, its
/// other lines and their endings as they were; none when that line is no
/// longer `from`.
fn swapped(file: &Path, n: usize, from: &str, to: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut lines: Vec<&str> = text.split('\n').collect();
    let changed = || format!("{}:{n} has changed since: not edited", file.display());
    let line = lines.get_mut(n - 1).ok_or_else(changed)?;
    let cr = line.ends_with('\r');
    if line.strip_suffix('\r').unwrap_or(line) != from {
        return Err(changed());
    }
    let new = if cr {
        format!("{to}\r")
    } else {
        to.to_string()
    };
    *line = &new;
    Ok(lines.join("\n"))
}

/// Makes `e`: the file as it was copied under `backups` first (its path
/// returned), then its one line written as planned. Refused when the line
/// is no longer the one shown.
pub fn apply(e: &Edit, backups: &Path) -> Result<PathBuf, String> {
    let text = swapped(&e.file, e.line, &e.before, &e.after)?;
    std::fs::create_dir_all(backups).map_err(|x| format!("{}: {x}", backups.display()))?;
    let name = e
        .file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3f");
    let backup = backups.join(format!("{stamp}-{name}"));
    std::fs::copy(&e.file, &backup).map_err(|x| format!("{}: {x}", backup.display()))?;
    std::fs::write(&e.file, text).map_err(|x| format!("{}: {x}", e.file.display()))?;
    Ok(backup)
}

/// Undoes `e`: its line back as it was, while it is still the one written.
pub fn undo(e: &Edit) -> Result<(), String> {
    let text = swapped(&e.file, e.line, &e.after, &e.before)?;
    std::fs::write(&e.file, text).map_err(|x| format!("{}: {x}", e.file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(key: &str, value: &str, also: &[&'static str], at: &str) -> Setting {
        Setting {
            engine: "SlateDB Db".into(),
            key: key.into(),
            value: value.into(),
            at: Some(at.into()),
            also: also.to_vec(),
        }
    }

    #[test]
    fn a_line_that_sets_the_key_has_its_value_and_nothing_else_changed() {
        let e = |line: &str, names: &[&str], value: &str, toml: bool| {
            edited(line, names, value, toml, false)
        };
        let fi = ["flush_interval"];
        assert_eq!(
            e("flush_interval = \"100ms\"  # fast", &fi, "1s", true).as_deref(),
            Some("flush_interval = \"1s\"  # fast")
        );
        // a TOML string where the value was a bare word
        assert_eq!(
            e("flush_interval = 100", &fi, "1s", true).as_deref(),
            Some("flush_interval = \"1s\"")
        );
        assert_eq!(
            e("  flush_interval: 100ms", &fi, "1s", false).as_deref(),
            Some("  flush_interval: 1s")
        );
        assert_eq!(
            e(
                "s3.retry-mode=LEGACY",
                &["s3.retry-mode"],
                "ADAPTIVE",
                false
            )
            .as_deref(),
            Some("s3.retry-mode=ADAPTIVE")
        );
        assert_eq!(
            edited(
                "SET enable_http_metadata_cache = false;",
                &["enable_http_metadata_cache"],
                "true",
                false,
                true
            )
            .as_deref(),
            Some("SET enable_http_metadata_cache = true;")
        );
        assert_eq!(
            e(
                "s5cmd --numworkers 256 cp a b",
                &["--numworkers"],
                "32",
                false
            )
            .as_deref(),
            Some("s5cmd --numworkers 32 cp a b")
        );
        assert_eq!(
            e(
                "export SLATEDB_FLUSH_INTERVAL='100ms'",
                &["flush_interval", "SLATEDB_FLUSH_INTERVAL"],
                "1s",
                false
            )
            .as_deref(),
            Some("export SLATEDB_FLUSH_INTERVAL='1s'")
        );
        // no edit: set already, a comment, a word inside another, code, a flag there already
        assert_eq!(e("flush_interval = \"1s\"", &fi, "1s", true), None);
        assert_eq!(e("# flush_interval = \"100ms\"", &fi, "1s", true), None);
        assert_eq!(e("wal_flush_interval = 5", &fi, "1s", true), None);
        assert_eq!(
            e(
                "flush_interval: Duration::from_millis(100),",
                &fi,
                "1s",
                false
            ),
            None
        );
        assert_eq!(
            e(
                "rclone copy a b --s3-no-head-object",
                &["--s3-no-head-object"],
                "true",
                false
            ),
            None
        );
        assert_eq!(e("flush_interval", &fi, "1s", true), None);
    }

    #[test]
    fn an_edit_is_made_as_shown_kept_first_and_undone_while_it_stands() {
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("conf");
        std::fs::create_dir(&conf).unwrap();
        let file = conf.join("slatedb.toml");
        std::fs::write(&file, "[db]\r\nflush_interval = \"100ms\"\r\nl0 = 8\r\n").unwrap();
        let s = setting("flush_interval", "1s", &[], "conf/slatedb.toml:2");
        let e = plan(dir.path(), &s).unwrap();
        assert_eq!(
            (e.line, e.before.as_str(), e.after.as_str()),
            (2, "flush_interval = \"100ms\"", "flush_interval = \"1s\"")
        );
        let backups = dir.path().join("backups");
        let kept = apply(&e, &backups).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[db]\r\nflush_interval = \"1s\"\r\nl0 = 8\r\n"
        );
        assert!(std::fs::read_to_string(&kept).unwrap().contains("100ms"));
        // made once: the line is no longer the one shown
        assert!(apply(&e, &backups).is_err());
        assert_eq!(plan(dir.path(), &s), None);
        undo(&e).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[db]\r\nflush_interval = \"100ms\"\r\nl0 = 8\r\n"
        );
        // a line changed by hand since is not undone over
        apply(&e, &backups).unwrap();
        std::fs::write(&file, "[db]\nflush_interval = \"2s\"\n").unwrap();
        assert!(undo(&e).unwrap_err().contains("has changed since"));
        // code, a path out of the folder, a line that is not there: no edit
        std::fs::write(dir.path().join("main.rs"), "flush_interval = 100\n").unwrap();
        for at in [
            "main.rs:1",
            "../x.toml:1",
            "conf/slatedb.toml:9",
            "conf/slatedb.toml",
        ] {
            assert_eq!(
                plan(dir.path(), &setting("flush_interval", "1s", &[], at)),
                None,
                "{at}"
            );
        }
    }
}
