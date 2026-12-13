//! The command a run was recorded with, as it was typed, kept only on the
//! machine that recorded it. A run's file keeps its command with every
//! value that may be a secret hidden ([`crate::program::scrub_command`]):
//! the file travels (CI uploads it, `share` sends it). What runs the program
//! again (`show`'s `verify`, the app's Run again, a trial) needs it as typed,
//! or it would run `…` for an argument: that is kept beside the runs
//! folder's index, in `.commands.jsonl` (0600), by the run's header, never
//! in the file (D-586).
//!
//! A run from elsewhere has only its file's command: run again as it is
//! when nothing in it is hidden, and not at all when something is
//! ([`to_run`]).

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::run::RunHeader;

/// The file in a runs folder that keeps the commands as typed: hidden, its
/// user's alone.
pub const FILE: &str = ".commands.jsonl";

/// What [`crate::program::scrub_command`] puts in a value's place.
pub const HIDDEN: char = '…';

/// Why a run's program cannot be run again: its command came from
/// elsewhere with values hidden.
pub const HIDDEN_WHY: &str = "its command was recorded on another machine with values hidden (…): run it again there, or as you typed it";

#[derive(Serialize, Deserialize)]
struct Line {
    run: String,
    command: String,
    /// Where the run's file was written as it was recorded (37.0.1): a
    /// recording still going (`-o`'s `.out.sonde.<pid>.<ns>.recording`,
    /// listed only once it ends) or a trial's run in its run's `trials/`
    /// folder is no run of the folder's, and is still there. None in a
    /// line written before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
}

/// What a run is known by here: its header's start, command, folder and
/// endpoint, none of which change once it is written (a copy of the file
/// moved or renamed is still the run).
fn key(h: &RunHeader) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    let created = h
        .created
        .to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
    for part in [
        created.as_str(),
        h.command.as_deref().unwrap_or_default(),
        h.cwd.as_deref().unwrap_or_default(),
        h.endpoint.as_str(),
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    hex::encode(hasher.finalize())
}

/// Keeps `typed`, the command the run of `header` was recorded with, in the
/// runs folder `runs`, when its file keeps it otherwise (a value hidden), or
/// it has a `…` of its own (`--label "batch…1"`: nothing hidden, but its file
/// reads as if something were; 37.0: such a run could never run again).
/// `file` is where the run is being written, wherever that is.
pub fn keep(runs: &Path, header: &RunHeader, typed: &str, file: &Path) -> std::io::Result<()> {
    if header.command.as_deref() == Some(typed) && !hides(typed) {
        return Ok(());
    }
    std::fs::create_dir_all(runs)?;
    let mut line = serde_json::to_vec(&Line {
        run: key(header),
        command: typed.to_string(),
        file: Some(
            std::path::absolute(file)
                .unwrap_or_else(|_| file.to_path_buf())
                .to_string_lossy()
                .into_owned(),
        ),
    })?;
    line.push(b'\n');
    // one write of a whole line, appended: two writers never interleave one
    reqlog::private::options()
        .create(true)
        .append(true)
        .open(runs.join(FILE))?
        .write_all(&line)
}

/// The command the run of `header` was typed as, when it was recorded
/// into `runs` on this machine and its file hides some of it.
pub fn typed(runs: &Path, header: &RunHeader) -> Option<String> {
    let bytes = std::fs::read(runs.join(FILE)).ok()?;
    let key = key(header);
    // (the last line about it holds)
    bytes
        .split(|b| *b == b'\n')
        .rev()
        .filter_map(|l| serde_json::from_slice::<Line>(l).ok())
        .find(|l| l.run == key)
        .map(|l| l.command)
}

/// Lets go of the commands kept of runs that are no longer there: each line
/// whose run is not one of the folder's (or of those written elsewhere and
/// listed with it), and whose file is not where it was written either. A
/// secret typed in a command is not kept past its run; 37.0 let go of one
/// still being recorded with `-o`, and of a trial's run (neither is listed).
pub fn compact(runs: &Path) -> std::io::Result<()> {
    let file = runs.join(FILE);
    let Ok(bytes) = std::fs::read(&file) else {
        return Ok(());
    };
    let live: std::collections::HashSet<String> = std::fs::read_dir(runs)?
        .flatten()
        .map(|e| e.path())
        .chain(crate::index::elsewhere(runs))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("sonde"))
        .filter_map(|p| crate::run::read_header(&p))
        .map(|h| key(&h))
        .collect();
    let lines: Vec<&[u8]> = bytes
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .collect();
    let kept: Vec<&[u8]> = lines
        .iter()
        .copied()
        .filter(|l| {
            serde_json::from_slice::<Line>(l)
                .is_ok_and(|l| live.contains(&l.run) || l.file.as_deref().is_some_and(still_there))
        })
        .collect();
    if kept.len() == lines.len() {
        return Ok(());
    }
    // written whole beside it, then put in its place: a reader never sees
    // half of it (a line appended meanwhile is lost: its run is new, and
    // its file keeps the command hidden; a run again from it is refused)
    let mut out = Vec::new();
    for l in kept {
        out.extend_from_slice(l);
        out.push(b'\n');
    }
    let tmp = runs.join(format!("{FILE}.{}", std::process::id()));
    reqlog::private::options()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)?
        .write_all(&out)?;
    std::fs::rename(&tmp, &file)
}

/// Whether a run written to `file` may still be there: the file is, or, a
/// recording under a name of its own (`.out.sonde.<pid>.<ns>.recording`),
/// the file it is put at once it ends is (between the two, it is listed
/// with the folder's runs a moment later).
fn still_there(file: &str) -> bool {
    let file = Path::new(file);
    if file.exists() {
        return true;
    }
    file.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix('.')?.strip_suffix(".recording"))
        .and_then(|n| {
            // (the name, then the recording's pid and start)
            let mut parts = n.rsplitn(3, '.');
            let (_, _, name) = (parts.next()?, parts.next()?, parts.next()?);
            Some(file.with_file_name(name))
        })
        .is_some_and(|target| target.exists())
}

/// Whether a run's command has a value hidden in it.
pub fn hides(command: &str) -> bool {
    command.contains(HIDDEN)
}

/// The command that runs the program of `header` again: as it was typed,
/// when this machine recorded it into `runs`; else the file's own, when
/// nothing in it is hidden. None for a run of no command; an error
/// ([`HIDDEN_WHY`]) for one whose command is hidden in part and not known here.
pub fn to_run(runs: &Path, header: &RunHeader) -> Result<Option<String>, &'static str> {
    let Some(command) = header.command.as_deref() else {
        return Ok(None);
    };
    if let Some(t) = typed(runs, header) {
        return Ok(Some(t));
    }
    if hides(command) {
        return Err(HIDDEN_WHY);
    }
    Ok(Some(command.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_run_as_typed_here_and_never_with_a_hidden_value() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        let typed_as = "AWS_PROFILE=dev python etl.py --partition-key dt out/{trial}";
        let mut h = RunHeader::new(
            "ep",
            "http://s3",
            "",
            Some(crate::program::scrub_command(typed_as)),
        );
        h = h.ran_in(dir.path());
        let kept = h.command.clone().unwrap();
        assert!(hides(&kept), "{kept}");
        // recorded elsewhere: not run at all, said why
        assert_eq!(to_run(&runs, &h), Err(HIDDEN_WHY));
        // recorded here: as typed
        keep(&runs, &h, typed_as, &runs.join("r.sonde")).unwrap();
        assert_eq!(to_run(&runs, &h), Ok(Some(typed_as.to_string())));
        // the file of the run read back is the same run
        let back: RunHeader = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(typed(&runs, &back).as_deref(), Some(typed_as));
        // another run of the same command is not this one
        let mut other = h.clone();
        other.created += chrono::Duration::nanoseconds(1);
        assert_eq!(to_run(&runs, &other), Err(HIDDEN_WHY));
        // the user's alone
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(runs.join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // a command with nothing hidden runs as its file keeps it, and
        // nothing is kept of it
        let plain = RunHeader::new("ep", "http://s3", "", Some("python etl.py".into()));
        keep(&runs, &plain, "python etl.py", &runs.join("p.sonde")).unwrap();
        assert_eq!(typed(&runs, &plain), None);
        assert_eq!(to_run(&runs, &plain), Ok(Some("python etl.py".into())));
        let none = RunHeader::new("ep", "http://s3", "", None);
        assert_eq!(to_run(&runs, &none), Ok(None));
    }

    /// 37.0: a command with a `…` of its own (nothing hidden) could never
    /// run again; and a deleted run's typed command, a secret perhaps, was
    /// kept for good.
    #[test]
    fn a_literal_ellipsis_runs_again_and_a_deleted_runs_command_goes() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        let typed_as = "python etl.py --label batch…1";
        let h = RunHeader::new("ep", "http://s3", "", Some(typed_as.into()));
        assert_eq!(crate::program::scrub_command(typed_as), typed_as);
        keep(&runs, &h, typed_as, &runs.join("r.sonde")).unwrap();
        assert_eq!(to_run(&runs, &h), Ok(Some(typed_as.to_string())));
        // two runs, one of them deleted: its line goes, the other's stays
        let mut gone = RunHeader::new("ep", "http://s3", "", Some("A=… python x.py".into()));
        gone.created += chrono::Duration::seconds(1);
        keep(
            &runs,
            &gone,
            "A=secret python x.py",
            &runs.join("gone.sonde"),
        )
        .unwrap();
        let w = crate::run::RunWriter::create(&runs.join("r.sonde"), &h).unwrap();
        w.flush().unwrap();
        drop(w);
        compact(&runs).unwrap();
        assert_eq!(to_run(&runs, &h), Ok(Some(typed_as.to_string())));
        assert_eq!(typed(&runs, &gone), None);
        let text = std::fs::read_to_string(runs.join(FILE)).unwrap();
        assert!(!text.contains("secret"), "{text}");
    }

    /// 37.0.1: `sonde runs` (or a run deleted in the app) let go of the
    /// command of a run still being recorded with `-o` (listed only once it
    /// ends) and of a trial's run (in its run's `trials/` folder): run
    /// again, either ran `…`. Only a run whose file is gone lets go of it.
    #[test]
    fn a_recording_still_going_and_a_trials_run_keep_their_command() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        let out = dir.path().join("out");
        let trials = dir.path().join("elsewhere/trials");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(&trials).unwrap();
        let header = |n: i64, typed: &str| {
            let mut h = RunHeader::new(
                "ep",
                "http://s3",
                "",
                Some(crate::program::scrub_command(typed)),
            );
            h.created += chrono::Duration::seconds(n);
            h
        };
        let write = |path: &Path, h: &RunHeader| {
            let w = crate::run::RunWriter::create(path, h).unwrap();
            w.flush().unwrap();
        };
        let (rec_typed, trial_typed) = ("A=s1 python r.py", "A=s2 python t.py");
        let (rec, trial) = (header(1, rec_typed), header(2, trial_typed));
        let recording = out.join(".r.sonde.4242.17.recording");
        let trial_file = trials.join("t.sonde");
        write(&recording, &rec);
        write(&trial_file, &trial);
        keep(&runs, &rec, rec_typed, &recording).unwrap();
        keep(&runs, &trial, trial_typed, &trial_file).unwrap();
        compact(&runs).unwrap();
        assert_eq!(typed(&runs, &rec).as_deref(), Some(rec_typed));
        assert_eq!(typed(&runs, &trial).as_deref(), Some(trial_typed));
        // put in its place as it ends, a moment before it is listed
        std::fs::rename(&recording, out.join("r.sonde")).unwrap();
        compact(&runs).unwrap();
        assert_eq!(typed(&runs, &rec).as_deref(), Some(rec_typed));
        // deleted: each goes
        std::fs::remove_file(out.join("r.sonde")).unwrap();
        std::fs::remove_file(&trial_file).unwrap();
        compact(&runs).unwrap();
        assert_eq!(typed(&runs, &rec), None);
        assert_eq!(typed(&runs, &trial), None);
    }
}
