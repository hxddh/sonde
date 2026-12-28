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

/// Why a program asked something gave no answer.
#[derive(Debug)]
pub enum Unanswered {
    Start(std::io::Error),
    /// How it ended, and the last it said on stderr (where it was kept).
    Failed(std::process::ExitStatus, String),
    Late,
    Stopped,
}

/// The most of an answer that is read.
const ANSWER: u64 = 8 << 20;

/// Starts `argv`, writes `input` to it, and gives what it printed. Past
/// `limit`, or once `stop` is set, it is ended with all it started, as it is
/// when the process asking ends first. `heard`: its stderr is kept for
/// [`Unanswered::Failed`], not passed on.
pub fn ask(
    argv: &[String],
    input: String,
    limit: std::time::Duration,
    stop: &std::sync::atomic::AtomicBool,
    heard: bool,
) -> Result<String, Unanswered> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    let (program, args) = argv.split_first().ok_or_else(|| {
        Unanswered::Start(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "no command",
        ))
    })?;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(match heard {
            true => Stdio::piped(),
            false => Stdio::inherit(),
        });
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    if heard {
        // (no console window from the app)
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    }
    let mut guard = ProgramGuard::ready();
    let mut child = cmd.spawn().map_err(Unanswered::Start)?;
    let pid = child.id();
    guard.watch(Some(pid), true, None);
    // written beside the reading: one that answers before it has read all
    // of it is not waited for with its pipe full
    if let Some(mut to) = child.stdin.take() {
        std::thread::spawn(move || to.write_all(input.as_bytes()));
    }
    fn read(from: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<Vec<u8>> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut all = Vec::new();
            if let Some(mut from) = from {
                let _ = from.by_ref().take(ANSWER).read_to_end(&mut all);
                let _ = tx.send(all);
                // (the rest read and let go: it may end by itself)
                let _ = std::io::copy(&mut from, &mut std::io::sink());
            }
        });
        rx
    }
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let began = std::time::Instant::now();
    let mut end = |child: &mut std::process::Child, why| {
        #[cfg(windows)]
        end_tree(pid);
        // (its group, by the guard)
        drop(std::mem::replace(&mut guard, ProgramGuard(None)));
        let _ = child.kill();
        let _ = child.wait();
        Err(why)
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {}
            Err(e) => return end(&mut child, Unanswered::Start(e)),
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return end(&mut child, Unanswered::Stopped);
        }
        if began.elapsed() >= limit {
            return end(&mut child, Unanswered::Late);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    // (another it started may hold the pipe open past its end)
    let last = |rx: std::sync::mpsc::Receiver<Vec<u8>>| {
        let all = rx.recv_timeout(std::time::Duration::from_secs(2));
        String::from_utf8_lossy(&all.unwrap_or_default()).into_owned()
    };
    let text = last(out);
    let said = if heard { last(err) } else { String::new() };
    guard.release();
    if status.success() {
        return Ok(text);
    }
    let tail = said.trim_end().lines().rev().take(5).collect::<Vec<_>>();
    let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
    Err(Unanswered::Failed(status, tail))
}

#[cfg(all(test, unix))]
mod tests {
    use super::{ProgramGuard, Unanswered, ask};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    fn sh(script: &str) -> Vec<String> {
        ["sh", "-c", script].map(String::from).to_vec()
    }

    #[test]
    fn a_program_asked_answers_or_is_ended_with_all_it_started() {
        let go = AtomicBool::new(false);
        let long = Duration::from_secs(20);
        // (more than a pipe holds, both ways)
        let big = "x".repeat(1 << 20);
        let back = ask(&sh("cat"), big.clone(), long, &go, true).unwrap();
        assert_eq!(back.len(), big.len());
        // one that never reads what it is given
        assert_eq!(ask(&sh("echo hi"), big, long, &go, true).unwrap(), "hi\n");
        let failed = ask(
            &sh("echo no key >&2; exit 3"),
            String::new(),
            long,
            &go,
            true,
        );
        let Err(Unanswered::Failed(s, said)) = failed else {
            panic!("{failed:?}")
        };
        assert_eq!((s.code(), said.as_str()), (Some(3), "no key"));
        let none = ask(&["no-such-agent".into()], String::new(), long, &go, true);
        assert!(matches!(none, Err(Unanswered::Start(_))));
        let dir = tempfile::tempdir().unwrap();
        let pid = dir.path().join("pid");
        let hang = sh(&format!("sleep 60 & echo $! > {}; wait", pid.display()));
        let began = Instant::now();
        let late = ask(&hang, String::new(), Duration::from_millis(400), &go, true);
        assert!(matches!(late, Err(Unanswered::Late)), "{late:?}");
        assert!(began.elapsed() < Duration::from_secs(10));
        let child: u32 = std::fs::read_to_string(&pid)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let gone = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(25));
            !alive(child)
                || std::fs::read_to_string(format!("/proc/{child}/stat"))
                    .is_ok_and(|s| s.contains(") Z "))
        });
        assert!(gone, "what it started was left running");
        let stopped = ask(&hang, String::new(), long, &AtomicBool::new(true), true);
        assert!(matches!(stopped, Err(Unanswered::Stopped)));
    }

    fn alive(pid: u32) -> bool {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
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
        // (the test's own child: a zombie until waited for, and `kill -0`
        // finds a zombie on macOS, which has no /proc to tell it by)
        let ended = (0..200).any(|_| {
            if kept.try_wait().is_ok_and(|s| s.is_some()) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
            false
        });
        assert!(ended, "the program outlived its starter");
    }
}
