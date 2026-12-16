//! Ending a program sonde started with every process it started, on
//! Windows, where there is no process group to signal.

/// Ends the process `pid` and every process it started (`taskkill /T /F`,
/// from the system's own folder, not one `PATH` names first). Whether
/// taskkill said it did.
#[cfg(windows)]
pub fn end_tree(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    // (no console window of its own flashed up from the app)
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let taskkill = std::env::var_os("SystemRoot")
        .map(|root| {
            std::path::PathBuf::from(root)
                .join("System32")
                .join("taskkill.exe")
        })
        .unwrap_or_else(|| "taskkill.exe".into());
    std::process::Command::new(taskkill)
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}

/// A process of its own that ends a program when the process that started
/// it ends first, whatever ended that (SIGKILL has no handler): it waits on
/// a pipe from its starter, and the pipe's end with no word on it first is
/// the starter's end. Told the program ended ([`ProgramGuard::release`]),
/// it ends with nothing done. `sonde run`'s and the app's Run alike (40.0).
/// Holds nothing when it could not be started (said nowhere: the run goes
/// on).
pub struct ProgramGuard(Option<std::process::Child>);

impl ProgramGuard {
    /// Made before the program starts, so that only a starter killed
    /// between the program's start and [`ProgramGuard::watch`] (no wait
    /// between them) leaves it unwatched; told which by `watch`.
    /// POSIX: a shell's `read` waits, and a `kill` ends it. Windows: started
    /// by `watch`.
    pub fn ready() -> Self {
        #[cfg(unix)]
        {
            // (`kill -9 -PGID`: dash's kill takes no `--`)
            let mut c = std::process::Command::new("/bin/sh");
            c.arg("-c")
                .arg("read -r t || exit 0; read -r _ || kill -9 $t 2>/dev/null");
            Self::spawn(c)
        }
        #[cfg(not(unix))]
        ProgramGuard(None)
    }

    /// Watches the program `pid` (the process group it leads, `group`).
    /// Windows: the program `windows` names, run as `<it> guard PID` (the
    /// CLI's own, `sonde guard`, which ends the program's tree); none with
    /// none (the app's program ends with its pseudo-console).
    pub fn watch(&mut self, pid: Option<u32>, group: bool, windows: Option<std::path::PathBuf>) {
        let Some(pid) = pid else {
            // nothing to watch: told nothing, it ends
            self.end();
            return;
        };
        #[cfg(unix)]
        {
            use std::io::Write;
            let _ = windows;
            let target = if group {
                format!("-{pid}")
            } else {
                pid.to_string()
            };
            if let Some(to) = self.0.as_mut().and_then(|c| c.stdin.as_mut()) {
                let _ = writeln!(to, "{target}");
            }
        }
        #[cfg(windows)]
        if let Some(via) = windows {
            let mut c = std::process::Command::new(via);
            c.arg("guard").arg(pid.to_string());
            if group {
                c.arg("--group");
            }
            *self = Self::spawn(c);
        }
        #[cfg(not(any(unix, windows)))]
        let _ = (pid, group, windows);
    }

    fn spawn(mut cmd: std::process::Command) -> Self {
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        // not in the program's group: it outlives what it ends; nor in its
        // starter's: Ctrl-C at the terminal ended it, and a program that
        // ignores Ctrl-C then outlived a sonde killed after (39.0)
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(
            &mut cmd,
            0x0000_0200 | 0x0800_0000, // CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW
        );
        ProgramGuard(cmd.spawn().ok())
    }

    /// The program ended: the guard is told, and ends with nothing done
    /// (waited for: a few milliseconds).
    pub fn release(mut self) {
        use std::io::Write;
        if let Some(to) = self.0.as_mut().and_then(|c| c.stdin.as_mut()) {
            let _ = to.write_all(b"x\n");
        }
        self.end();
    }

    /// Its pipe closed, and waited for: told nothing yet, it ends with
    /// nothing done; told a program, it ends it first. Waited for, or it
    /// stays a zombie for its starter's life.
    fn end(&mut self) {
        if let Some(mut c) = self.0.take() {
            drop(c.stdin.take());
            let _ = c.wait();
        }
    }
}

/// Dropped (an error before the program was watched, or after it was and
/// before it ended): it ends as its starter's end would make it.
impl Drop for ProgramGuard {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::ProgramGuard;

    fn alive(pid: u32) -> bool {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    fn gone(pid: u32) -> bool {
        (0..200).any(|_| {
            let zombie = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|s| s.contains(") Z "));
            if !alive(pid) || zombie {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
            false
        })
    }

    #[test]
    fn a_guard_told_no_program_ends_nothing() {
        // its starter gone before the program was named
        drop(ProgramGuard::ready());
        let mut guard = ProgramGuard::ready();
        guard.watch(None, true, None);
        guard.release();
    }

    #[test]
    fn a_guard_dropped_before_it_watched_is_waited_for() {
        // (40's review: an error before `watch` left a zombie `sh`)
        let guard = ProgramGuard::ready();
        let pid = guard.0.as_ref().expect("a guard on unix").id();
        drop(guard);
        assert!(!alive(pid), "the guard was left unwaited");
    }

    #[test]
    fn a_released_guard_ends_nothing_and_a_dropped_one_ends_the_program() {
        use std::os::unix::process::CommandExt;
        let mut kept = std::process::Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let mut guard = ProgramGuard::ready();
        guard.watch(Some(kept.id()), true, None);
        guard.release();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(alive(kept.id()), "released: left alone");
        // its starter gone (the pipe closed with no word on it): ended,
        // the whole group
        let mut guard = ProgramGuard::ready();
        guard.watch(Some(kept.id()), true, None);
        drop(guard);
        assert!(gone(kept.id()), "the program outlived its starter");
        let _ = kept.wait();
    }
}
