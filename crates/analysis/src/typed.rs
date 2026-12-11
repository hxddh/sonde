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
/// runs folder `runs`, when its file keeps it otherwise (a value hidden).
pub fn keep(runs: &Path, header: &RunHeader, typed: &str) -> std::io::Result<()> {
    if header.command.as_deref() == Some(typed) {
        return Ok(());
    }
    std::fs::create_dir_all(runs)?;
    let mut line = serde_json::to_vec(&Line {
        run: key(header),
        command: typed.to_string(),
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
        keep(&runs, &h, typed_as).unwrap();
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
        keep(&runs, &plain, "python etl.py").unwrap();
        assert_eq!(typed(&runs, &plain), None);
        assert_eq!(to_run(&runs, &plain), Ok(Some("python etl.py".into())));
        let none = RunHeader::new("ep", "http://s3", "", None);
        assert_eq!(to_run(&runs, &none), Ok(None));
    }
}
