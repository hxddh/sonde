//! A setting's fix made in the program's own file: the one line
//! [`crate::engines::locate`] found (`conf/slatedb.toml:4`), its value
//! replaced by the one the fix gives, nothing else in the file touched.
//! Only a file of settings (TOML, YAML, INI, properties, `.env`, SQL, a
//! shell script; not an example's copy), only a line that sets the key
//! ([`crate::engines::sets_key`]) to a plain value of its own, and only
//! where that line is the one place the folder sets it: a key set in two
//! sections, two files, code, a comment, a string, a list or an expression
//! is no edit, its fix advice only; so is a folder too large to be looked
//! through whole ([`crate::engines::each_file`]'s files), where a second
//! place may be among the files not looked at. Nothing of the file is kept:
//! an edit is undone from its two lines, only while the line is still the
//! one written. The file is written whole beside itself and put in its
//! place (its permissions kept): never left half written.

use std::path::{Path, PathBuf};

use crate::engines::{Setting, each_file, example_file, sets_key, sql_file};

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
    if example_file(&name) {
        return false;
    }
    name == ".env"
        || name.starts_with(".env.")
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SETTINGS_FILES.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether a line of `text` sets one of `names`, for each line.
fn setting_lines<'a>(
    text: &'a str,
    names: &'a [&str],
    sql: bool,
) -> impl Iterator<Item = bool> + 'a {
    text.split('\n')
        .map(move |l| names.iter().any(|k| sets_key(l, k, sql).is_some()))
}

/// What `s`'s fix changes in the folder the program ran in (`cwd`): its
/// line at `s.at`, the value after its key replaced. None where that is no
/// exact edit: the line does not set the key, or is not the only place the
/// folder's settings files set it, or the folder has more files than are
/// looked through ([`each_file`]), so that it cannot be told.
pub fn plan(cwd: &Path, s: &Setting) -> Option<Edit> {
    let at = s.at.as_deref()?;
    let (rel, n) = at.rsplit_once(':')?;
    let n: usize = n.parse().ok().filter(|n| *n > 0)?;
    // inside the folder, by a relative path of its own (no root, drive prefix, or `..`)
    let rel_path = Path::new(rel);
    let has_drive = rel.split(['/', '\\']).next().is_some_and(|first| {
        first.len() >= 2 && first.as_bytes()[0].is_ascii_alphabetic() && first.as_bytes()[1] == b':'
    });
    if rel_path.is_absolute()
        || has_drive
        || rel.starts_with(['/', '\\'])
        || rel.split(['/', '\\']).any(|p| p == "..")
        || !rel_path.components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return None;
    }
    let file = cwd.join(rel);
    if !settings_file(&file) || !file.is_file() {
        return None;
    }
    // a link that leads out of the file's folder is not the folder's to
    // change (as `replace` holds it, so what is offered can be written)
    let root = std::fs::canonicalize(file.parent()?).ok()?;
    if !std::fs::canonicalize(&file).ok()?.starts_with(&root) {
        return None;
    }
    let text = std::fs::read_to_string(&file).ok()?;
    let names: Vec<&str> = std::iter::once(s.key.as_str())
        .chain(s.also.iter().copied())
        .collect();
    let sql = sql_file(&file);
    let toml = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
    // the one line of the file that sets it (not one of two sections')
    let mut sets = setting_lines(&text, &names, sql)
        .enumerate()
        .filter(|(_, s)| *s)
        .map(|(i, _)| i + 1);
    if sets.next() != Some(n) || sets.next().is_some() {
        return None;
    }
    // and the one file of the folder that sets it
    let mut elsewhere = false;
    let whole = each_file(cwd, |path, _, other| {
        if !elsewhere && path != file && settings_file(path) {
            elsewhere = setting_lines(other, &names, sql_file(path)).any(|s| s);
        }
    });
    // (a folder not looked through whole may set it in a file not looked at)
    if elsewhere || !whole {
        return None;
    }
    let before = text.split('\n').nth(n - 1)?;
    let before = before.strip_suffix('\r').unwrap_or(before);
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
/// line does not set one of them ([`sets_key`]), sets it to no plain value
/// of its own (a list, a table, a string left open, a variable, an
/// expression), or already sets it.
fn edited(line: &str, names: &[&str], value: &str, toml: bool, sql: bool) -> Option<String> {
    for name in names {
        let Some(v) = sets_key(line, name, sql) else {
            continue;
        };
        // a flag that is there is the flag set: nothing to change
        if name.starts_with("--") && value == "true" {
            return None;
        }
        let tail = &line[v..];
        let (old, quote, len) = match tail.chars().next() {
            None | Some('[' | '{') => return None,
            Some(q @ ('"' | '\'')) => {
                let close = tail[1..].find(q)?;
                (&tail[1..1 + close], Some(q), close + 2)
            }
            _ => {
                let len = tail
                    .find(|c: char| c.is_whitespace() || matches!(c, ';' | '#'))
                    .unwrap_or(tail.len());
                (&tail[..len], None, len)
            }
        };
        if old.is_empty()
            || old.contains(['(', ')', '[', ']', '{', '}', '$', '`', ',', '"', '\'', '\\'])
        {
            return None;
        }
        // nothing after it but a comment or a statement's end
        let rest = tail[len..].trim_start_matches([' ', '\t']);
        if !(rest.is_empty()
            || rest.starts_with('#')
            || rest.starts_with(';')
            || rest.starts_with("//")
            || (sql && rest.starts_with("--")))
        {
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
    None
}

/// The text of `file` with its line `n` (from 1) `from` made `to`, its
/// other lines and their endings as they were; none when that line is no
/// longer `from`.
fn swapped(file: &Path, n: usize, from: &str, to: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut lines: Vec<&str> = text.split('\n').collect();
    let changed = || format!("{}:{n} has changed since: not edited", file.display());
    let line = lines
        .get_mut(n.checked_sub(1).ok_or_else(changed)?)
        .ok_or_else(changed)?;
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

/// Makes `e`: its one line written as planned, the rest of the file as it
/// was. Refused when the line is no longer the one shown. Nothing of the
/// file is copied: `e` itself is what [`undo`] needs.
pub fn apply(e: &Edit) -> Result<(), String> {
    let text = swapped(&e.file, e.line, &e.before, &e.after)?;
    replace(&e.file, &text).map_err(|x| format!("{}: {x}", e.file.display()))
}

/// Undoes `e`: its line back as it was, while it is still the one written.
pub fn undo(e: &Edit) -> Result<(), String> {
    let text = swapped(&e.file, e.line, &e.after, &e.before)?;
    replace(&e.file, &text).map_err(|x| format!("{}: {x}", e.file.display()))
}

/// Writes `text` as `file` whole, the same way an edit is made ([`replace`]):
/// a file there already replaced in one step, a new one made so (`sonde.toml`
/// from a run's History, shown first). Nothing is left half written.
pub fn write_whole(file: &Path, text: &str) -> std::io::Result<()> {
    replace(file, text)
}

/// Puts `text` in `file`'s place: written whole to a file of its own beside
/// it (where a link leads, inside the file's folder: the link stays one),
/// flushed to the disk, given the file's permissions (a new file, the
/// folder's usual), then renamed over it. A link that leads out of the
/// file's folder is refused. A write that fails or is cut short (a full
/// disk, a crash) leaves the file as it was (a new one: not there).
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let folder = file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let (file, permissions) = match std::fs::canonicalize(file) {
        Ok(f) => {
            if !f.starts_with(std::fs::canonicalize(folder)?) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("a link to {}, outside its folder: not written", f.display()),
                ));
            }
            let p = std::fs::metadata(&f)?.permissions();
            (f, Some(p))
        }
        // a new file, in a folder there is
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let dir = file
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let name = file.file_name().ok_or(e)?;
            (std::fs::canonicalize(dir)?.join(name), None)
        }
        Err(e) => return Err(e),
    };
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = file.with_file_name(format!(
        ".{name}.sonde-edit.{}.{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    // Existing files (which may be 0600 `.env` files holding secrets) are
    // created 0600 first so contents are never world-readable before
    // restoring the file's own permissions.
    let mut open = if permissions.is_some() {
        reqlog::private::options()
    } else {
        std::fs::OpenOptions::new()
    };
    let mut f = open.write(true).create_new(true).open(&beside)?;
    let written = (|| {
        f.write_all(text.as_bytes())?;
        if let Some(p) = permissions {
            f.set_permissions(p)?;
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&beside, &file)?;
        // (the rename itself kept: the folder flushed too, where it can be)
        if let Some(dir) = file.parent()
            && let Ok(d) = std::fs::File::open(dir)
        {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written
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

    /// The edit a folder of `files` is given for `key` = `value`, where
    /// [`crate::engines::locate`] finds it: `(place, after)`.
    fn planned(
        files: &[(&str, &str)],
        key: &str,
        also: &[&'static str],
        value: &str,
    ) -> Option<(String, String)> {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let mut s = setting(key, value, also, "");
        s.at = crate::engines::locate(dir.path(), &s);
        plan(dir.path(), &s).map(|e| (e.place, e.after))
    }

    fn some(place: &str, after: &str) -> Option<(String, String)> {
        Some((place.into(), after.into()))
    }

    #[test]
    fn only_the_one_line_that_sets_the_setting_is_edited() {
        let fi = "flush_interval";
        let mp = "manifest_poll_interval";
        // the key in two sections, or nested under two parents: which is meant is not known
        let sections = "[compactor]\nmanifest_poll_interval=\"50ms\"\n[db]\nmanifest_poll_interval=\"100ms\"\n";
        assert_eq!(planned(&[("SlateDb.toml", sections)], mp, &[], "1s"), None);
        let nested = "wal:\n  flush_interval: 5ms\ndb:\n  flush_interval: 100ms\n";
        assert_eq!(planned(&[("slatedb.yaml", nested)], fi, &[], "1s"), None);
        // a longer dotted key is another setting
        assert_eq!(
            planned(
                &[(
                    "app.properties",
                    "wal.flush_interval=5ms\nflush_interval=100ms\n"
                )],
                fi,
                &[],
                "1s"
            ),
            some("app.properties:2", "flush_interval=1s")
        );
        // an example's copy is never the file read, nor edited
        assert_eq!(
            planned(
                &[
                    ("config.example.toml", "flush_interval = \"5ms\"\n"),
                    ("config.toml", "[db]\nflush_interval = \"100ms\"\n"),
                ],
                fi,
                &[],
                "1s"
            ),
            some("config.toml:2", "flush_interval = \"1s\"")
        );
        assert_eq!(
            planned(
                &[("config.toml.sample", "flush_interval = \"5ms\"\n")],
                fi,
                &[],
                "1s"
            ),
            None
        );
        // two files that set it: which is read is not known
        assert_eq!(
            planned(
                &[
                    ("a.toml", "flush_interval = \"5ms\"\n"),
                    ("b.yaml", "flush_interval: 5ms\n"),
                ],
                fi,
                &[],
                "1s"
            ),
            None
        );
        // the key inside a string, an echo, a comment after a value: no edit
        assert_eq!(
            planned(
                &[("run.sh", "echo \"flush_interval: $FI\"\n")],
                fi,
                &[],
                "1s"
            ),
            None
        );
        assert_eq!(
            planned(
                &[("app.toml", "note = \"set flush_interval: 100ms in prod\"\n")],
                fi,
                &[],
                "1s"
            ),
            None
        );
        assert_eq!(
            planned(
                &[(
                    "app.toml",
                    "note = \"set flush_interval: 100ms in prod\"\nflush_interval = \"100ms\"\n"
                )],
                fi,
                &[],
                "1s"
            ),
            some("app.toml:2", "flush_interval = \"1s\"")
        );
        assert_eq!(
            planned(&[("app.yaml", "x: 1 # flush_interval: 2\n")], fi, &[], "1s"),
            None
        );
        // a list, a string left open, a variable, an expression: no value of its own
        for v in ["[1, 2]", "\"100ms", "$FI", "100 * 2", "{ a = 1 }"] {
            assert_eq!(
                planned(
                    &[("app.toml", &format!("flush_interval = {v}\n"))],
                    fi,
                    &[],
                    "1s"
                ),
                None,
                "{v}"
            );
        }
        // what still works
        assert_eq!(
            planned(
                &[("SlateDb.toml", "flush_interval = \"100ms\"  # fast\n")],
                fi,
                &[],
                "1s"
            ),
            some("SlateDb.toml:1", "flush_interval = \"1s\"  # fast")
        );
        assert_eq!(
            planned(
                &[("slatedb.yaml", "path: db\nflush_interval: 100ms\n")],
                fi,
                &[],
                "1s"
            ),
            some("slatedb.yaml:2", "flush_interval: 1s")
        );
        assert_eq!(
            planned(
                &[(".env", "SLATEDB_FLUSH_INTERVAL=100ms\n")],
                fi,
                &["SLATEDB_FLUSH_INTERVAL"],
                "1s"
            ),
            some(".env:1", "SLATEDB_FLUSH_INTERVAL=1s")
        );
        assert_eq!(
            planned(
                &[("trino/catalog/s3.properties", "s3.retry-mode=LEGACY\n")],
                "s3.retry-mode",
                &[],
                "ADAPTIVE"
            ),
            some("trino/catalog/s3.properties:1", "s3.retry-mode=ADAPTIVE")
        );
        assert_eq!(
            planned(
                &[(
                    "settings.sql",
                    "-- enable_http_metadata_cache stays off\nSET enable_http_metadata_cache = false;\n"
                )],
                "enable_http_metadata_cache",
                &[],
                "true"
            ),
            some("settings.sql:2", "SET enable_http_metadata_cache = true;")
        );
        assert_eq!(
            planned(
                &[(
                    "run.sh",
                    "#!/bin/sh\nexport SLATEDB_FLUSH_INTERVAL='100ms'\n./job\n"
                )],
                fi,
                &["SLATEDB_FLUSH_INTERVAL"],
                "1s"
            ),
            some("run.sh:2", "export SLATEDB_FLUSH_INTERVAL='1s'")
        );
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
            e("- flush_interval: 100ms", &fi, "1s", false).as_deref(),
            Some("- flush_interval: 1s")
        );
        assert_eq!(
            e("--numworkers 256", &["--numworkers"], "32", false).as_deref(),
            Some("--numworkers 32")
        );
        assert_eq!(
            e("--numworkers=256", &["numworkers"], "32", false).as_deref(),
            Some("--numworkers=32")
        );
        assert_eq!(
            edited(
                "set enable_http_metadata_cache = false; -- off",
                &["enable_http_metadata_cache"],
                "true",
                false,
                true
            )
            .as_deref(),
            Some("set enable_http_metadata_cache = true; -- off")
        );
        // no edit: set already, a comment, a word inside another, the key not first, code, a flag there already
        assert_eq!(e("flush_interval = \"1s\"", &fi, "1s", true), None);
        assert_eq!(e("# flush_interval = \"100ms\"", &fi, "1s", true), None);
        assert_eq!(e("; flush_interval = 100ms", &fi, "1s", false), None);
        assert_eq!(e("// flush_interval = 100ms", &fi, "1s", false), None);
        assert_eq!(
            edited("-- flush_interval = 100ms", &fi, "1s", false, true),
            None
        );
        assert_eq!(e("wal_flush_interval = 5", &fi, "1s", true), None);
        assert_eq!(e("wal.flush_interval = 5ms", &fi, "1s", true), None);
        assert_eq!(e("wal-flush_interval = 5ms", &fi, "1s", true), None);
        assert_eq!(e("flush_interval_ms = 5", &fi, "1s", true), None);
        assert_eq!(e("x: 1 # flush_interval: 2", &fi, "1s", false), None);
        assert_eq!(
            e(
                "s5cmd --numworkers 256 cp a b",
                &["--numworkers"],
                "32",
                false
            ),
            None
        );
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
                "--s3-no-head-object",
                &["--s3-no-head-object"],
                "true",
                false
            ),
            None
        );
        assert_eq!(e("flush_interval", &fi, "1s", true), None);
    }

    #[test]
    fn an_edit_is_made_as_shown_and_undone_while_it_stands() {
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
        apply(&e).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[db]\r\nflush_interval = \"1s\"\r\nl0 = 8\r\n"
        );
        // nothing of the file kept beside it
        assert_eq!(std::fs::read_dir(&conf).unwrap().count(), 1);
        // made once: the line is no longer the one shown
        assert!(apply(&e).is_err());
        assert_eq!(plan(dir.path(), &s), None);
        undo(&e).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[db]\r\nflush_interval = \"100ms\"\r\nl0 = 8\r\n"
        );
        // a line changed by hand since is not undone over
        apply(&e).unwrap();
        std::fs::write(&file, "[db]\nflush_interval = \"2s\"\n").unwrap();
        assert!(undo(&e).unwrap_err().contains("has changed since"));
        // code, a path out of the folder, a line that is not there or does not set it: no edit
        std::fs::write(&file, "[db]\nflush_interval = \"100ms\"\n").unwrap();
        std::fs::write(dir.path().join("main.rs"), "flush_interval = 100\n").unwrap();
        for at in [
            "main.rs:1",
            "../x.toml:1",
            "conf/slatedb.toml:1",
            "conf/slatedb.toml:9",
            "conf/slatedb.toml",
        ] {
            assert_eq!(
                plan(dir.path(), &setting("flush_interval", "1s", &[], at)),
                None,
                "{at}"
            );
        }
        assert!(plan(dir.path(), &s).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn an_edit_puts_the_whole_file_in_place_its_permissions_and_links_kept() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("conf");
        std::fs::create_dir(&real).unwrap();
        let real = real.as_path();
        let file = real.join("slatedb.toml");
        std::fs::write(&file, "[db]\nflush_interval = \"100ms\"\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        // the folder's own file a link to it
        std::os::unix::fs::symlink(&file, dir.path().join("slatedb.toml")).unwrap();
        // (made by hand: plan finds the file the link leads to as well)
        let e = Edit {
            file: dir.path().join("slatedb.toml"),
            place: "slatedb.toml:2".into(),
            line: 2,
            before: "flush_interval = \"100ms\"".into(),
            after: "flush_interval = \"1s\"".into(),
        };
        apply(&e).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[db]\nflush_interval = \"1s\"\n"
        );
        let link = std::fs::symlink_metadata(dir.path().join("slatedb.toml")).unwrap();
        assert!(link.file_type().is_symlink(), "the link stays a link");
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        // nothing left beside it
        assert_eq!(std::fs::read_dir(real).unwrap().count(), 1);
        undo(&e).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "[db]\nflush_interval = \"100ms\"\n"
        );
    }

    /// 35.0.1 followed a link out of the folder and wrote where it led.
    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_not_written_through() {
        let (dir, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let file = outside.path().join("slatedb.toml");
        let was = "[db]\nflush_interval = \"100ms\"\n";
        std::fs::write(&file, was).unwrap();
        let link = dir.path().join("slatedb.toml");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let s = setting("flush_interval", "1s", &[], "slatedb.toml:2");
        assert_eq!(plan(dir.path(), &s), None);
        // nor an edit made by hand, nor a whole file
        let e = Edit {
            file: link.clone(),
            place: "slatedb.toml:2".into(),
            line: 2,
            before: "flush_interval = \"100ms\"".into(),
            after: "flush_interval = \"1s\"".into(),
        };
        let why = apply(&e).unwrap_err();
        assert!(why.contains("outside its folder"), "{why}");
        assert!(write_whole(&link, "x").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), was);
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn a_folder_too_large_to_look_through_whole_is_no_edit() {
        // the one file that sets it, among more files than are looked at:
        // a second place may be among those not looked at
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.toml"),
            "[db]\nflush_interval = \"100ms\"\n",
        )
        .unwrap();
        let s = setting("flush_interval", "1s", &[], "a.toml:2");
        assert!(plan(dir.path(), &s).is_some());
        let many = dir.path().join("src");
        std::fs::create_dir(&many).unwrap();
        for i in 0..crate::engines::LOCATE_FILES {
            std::fs::write(many.join(format!("m{i:05}.py")), "").unwrap();
        }
        assert_eq!(plan(dir.path(), &s), None);
    }

    #[test]
    fn plan_rejects_drive_and_rooted_paths() {
        let dir = tempfile::tempdir().unwrap();
        for at in [
            "C:/evil.toml:1",
            "c:\\evil.toml:1",
            "/etc/passwd:1",
            "\\share\\a.toml:1",
        ] {
            assert_eq!(
                plan(dir.path(), &setting("flush_interval", "1s", &[], at)),
                None,
                "{at}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn editing_private_env_keeps_0600_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".env");
        std::fs::write(&file, "FLUSH_INTERVAL=100ms\nSECRET=hunter2\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let s = setting("FLUSH_INTERVAL", "1s", &[], ".env:1");
        let e = plan(dir.path(), &s).unwrap();
        apply(&e).unwrap();
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("FLUSH_INTERVAL=1s")
        );
    }
}
