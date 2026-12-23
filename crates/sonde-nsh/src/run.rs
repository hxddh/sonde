//! Running a program in a pseudo-terminal (POSIX ptys, Windows ConPTY),
//! its output read on a thread and handed over as bytes.

use std::io::{Read, Write};

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::{mpsc, oneshot};

/// The running program: its terminal's input, size and life.
pub struct Running {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    /// The program's process id: in its terminal it leads a run, and
    /// so a process group, of its own.
    pid: Option<u32>,
    /// Which program this is, of those the app has started.
    serial: u64,
    /// Interrupted already (Stop pressed once): the next stop ends it.
    pub interrupted: bool,
}

static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Running {
    pub fn write(&mut self, data: &[u8]) -> bool {
        self.writer
            .write_all(data)
            .and_then(|_| self.writer.flush())
            .is_ok()
    }

    pub fn resize(&self, cols: u16, rows: u16) -> bool {
        self.master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .is_ok()
    }

    /// Which program this is, of those the app has started.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// The process id of its shell.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Interrupts the program as Ctrl-C in its own terminal does, and as
    /// `sonde run` does when it is interrupted: SIGINT to its whole group,
    /// so its handlers, `finally` and `atexit` run and what they send is
    /// recorded. Windows: Ctrl-C typed into its pseudo-console, which
    /// sends it to every process attached. Whether it was sent.
    pub fn interrupt(&mut self) -> bool {
        self.interrupted = true;
        #[cfg(unix)]
        {
            use rustix::process::{Pid, Signal, kill_process_group};
            self.pid
                .and_then(|p| Pid::from_raw(p as i32))
                .is_some_and(|p| kill_process_group(p, Signal::INT).is_ok())
        }
        #[cfg(not(unix))]
        {
            self.write(b"\x03")
        }
    }

    /// Ends the program and every process it started in its group (a
    /// supervisor's children, a shell's pipeline): not its first process
    /// alone. SIGKILL: what a trial's stop, a second Stop and Quit send.
    pub fn kill(&mut self) -> bool {
        let group = self.pid.is_some_and(kill_group);
        let killed = self.killer.kill();
        // portable-pty 0.9.0's WinChildKiller::kill gives Err when
        // TerminateProcess succeeds and Ok when it fails (its
        // src/win/mod.rs:70-79 reads the result the wrong way round): on
        // Windows it says nothing, and the kill is sent (the tree ended
        // by kill_group first)
        cfg!(windows) || killed.is_ok() || group
    }
}

/// Kills the process group `pid` leads. Whether the signal was sent.
#[cfg(unix)]
fn kill_group(pid: u32) -> bool {
    use rustix::process::{Pid, Signal, kill_process_group};
    Pid::from_raw(pid as i32).is_some_and(|p| kill_process_group(p, Signal::KILL).is_ok())
}

/// Ends the process `pid` and every process it started: Windows has no
/// group to signal (cmd.exe's program, and what that started).
#[cfg(windows)]
fn kill_group(pid: u32) -> bool {
    sonde_core::process::end_tree(pid)
}

#[cfg(not(any(unix, windows)))]
fn kill_group(_pid: u32) -> bool {
    false
}

type Spawned = (
    mpsc::Receiver<Vec<u8>>,
    oneshot::Receiver<Option<i32>>,
    Running,
);

/// The folder a program runs in: the one asked for, else the home folder.
pub fn folder(cwd: Option<&str>) -> Option<std::path::PathBuf> {
    cwd.filter(|d| !d.trim().is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(Into::into))
        .or_else(|| std::env::var_os("USERPROFILE").map(Into::into))
        .or_else(|| std::env::current_dir().ok())
}

/// Starts `command` through the platform's shell in a new terminal of
/// `cols`×`rows`, with `set` added to and `unset` removed from the
/// environment. Output arrives on the channel, which closes when the
/// program and every process holding its terminal are gone; the exit code
/// on the oneshot.
pub fn spawn(
    command: &str,
    cwd: Option<&str>,
    set: &[(String, String)],
    unset: &[String],
    cols: u16,
    rows: u16,
) -> anyhow::Result<Spawned> {
    let pair = native_pty_system().openpty(PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    })?;
    let mut cmd = if cfg!(windows) {
        let mut c = CommandBuilder::new("cmd.exe");
        c.args(["/C", command]);
        c
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut c = CommandBuilder::new(shell);
        c.args(["-c", command]);
        c
    };
    if let Some(d) = folder(cwd) {
        cmd.cwd(d);
    }
    for k in unset {
        cmd.env_remove(k);
    }
    for (k, v) in set {
        cmd.env(k, v);
    }
    cmd.env("TERM", "xterm-256color");
    // line-buffered output, so lines arrive when they are printed
    cmd.env("PYTHONUNBUFFERED", "1");
    // the app ended, killed even, ends its program too, as `sonde run`'s
    // (40.0: left running): its terminal's group, which it leads. Windows:
    // its pseudo-console closes with the app, and with it its programs
    let mut guard = sonde_core::process::ProgramGuard::ready();
    let mut child = pair.slave.spawn_command(cmd)?;
    let pid = child.process_id();
    guard.watch(pid, true, None);
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader()?;
    let writer = pair.master.take_writer()?;
    let killer = child.clone_killer();
    // (a program that prints faster than it is shown waits, as at a terminal:
    // 4 MiB at most is held)
    let (out_tx, out_rx) = mpsc::channel(256);
    std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let (exit_tx, exit_rx) = oneshot::channel();
    std::thread::spawn(move || {
        let code = exit_of(&mut *child);
        guard.release();
        let _ = exit_tx.send(code);
    });
    Ok((
        out_rx,
        exit_rx,
        Running {
            writer,
            master: pair.master,
            killer,
            pid,
            serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
            interrupted: false,
        },
    ))
}

/// The program's exit code as a shell gives it, and as `sonde run` keeps
/// it: its own, or 128 and the signal that ended it (130 interrupted, 137
/// killed, 139 a crash). portable-pty says 1 for any signal; on POSIX its
/// child is the standard library's, which knows the signal.
fn exit_of(child: &mut dyn portable_pty::Child) -> Option<i32> {
    #[cfg(unix)]
    if let Some(c) = child.as_any_mut().downcast_mut::<std::process::Child>() {
        use std::os::unix::process::ExitStatusExt;
        return c.wait().ok().map(|s| {
            s.signal()
                .map_or_else(|| s.code().unwrap_or(1), |n| 128 + n)
        });
    }
    child.wait().ok().map(|s| s.exit_code() as i32)
}

/// Decodes UTF-8 arriving in pieces: a character split across two reads
/// waits for its end.
#[derive(Default)]
pub struct Utf8Stream {
    pending: Vec<u8>,
}

impl Utf8Stream {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(s) => {
                    out.push_str(s);
                    self.pending.clear();
                    return out;
                }
                Err(e) => {
                    let good = e.valid_up_to();
                    out.push_str(std::str::from_utf8(&self.pending[..good]).expect("valid prefix"));
                    match e.error_len() {
                        // an incomplete character at the end: keep it for the next read
                        None => {
                            self.pending.drain(..good);
                            return out;
                        }
                        Some(bad) => {
                            out.push('\u{fffd}');
                            self.pending.drain(..good + bad);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_across_reads() {
        let mut d = Utf8Stream::default();
        let s = "héllo 世界".as_bytes();
        let mut out = String::new();
        for b in s.chunks(1) {
            out.push_str(&d.push(b));
        }
        assert_eq!(out, "héllo 世界");
        assert_eq!(d.push(&[0xff, b'a']), "\u{fffd}a");
    }

    // a POSIX shell's words; on Windows the pseudo-console's output does not
    // end with the program (FINDINGS 16), which `Runs::run` handles
    #[cfg(unix)]
    #[tokio::test]
    async fn runs_in_a_terminal_with_the_environment() {
        let (mut rx, exit, _r) = spawn(
            "printf \"$SONDE_T [$UNSET_ME]\"; test -t 1 && echo ' tty'",
            Some("/"),
            &[("SONDE_T".into(), "set".into())],
            &["UNSET_ME".into()],
            80,
            24,
        )
        .unwrap();
        let mut out = String::new();
        let mut d = Utf8Stream::default();
        while let Some(b) = rx.recv().await {
            out.push_str(&d.push(&b));
        }
        assert!(out.contains("set [] tty"), "{out:?}");
        assert_eq!(exit.await.unwrap(), Some(0));
    }

    /// Ended by a signal: 128 and its number, as a shell and `sonde run`
    /// say it (portable-pty: 1).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_ended_by_a_signal_exits_with_128_and_its_number() {
        for (signal, code) in [("TERM", 143), ("KILL", 137), ("INT", 130)] {
            let (mut rx, exit, _r) =
                spawn(&format!("kill -{signal} $$"), None, &[], &[], 80, 24).unwrap();
            while rx.recv().await.is_some() {}
            assert_eq!(exit.await.unwrap(), Some(code), "{signal}");
        }
        let (mut rx, exit, _r) = spawn("exit 3", None, &[], &[], 80, 24).unwrap();
        while rx.recv().await.is_some() {}
        assert_eq!(exit.await.unwrap(), Some(3));
    }

    /// Stop's first press is Ctrl-C's: the program's handler runs (and
    /// what it does is recorded); one that ignores it is killed after.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_interrupt_lets_the_program_clean_up() {
        let dir = tempfile::tempdir().unwrap();
        let done = dir.path().join("cleaned");
        let command = format!(
            "trap 'echo cleaned > {}; exit 7' INT; echo ready; while :; do sleep 0.05; done",
            done.display()
        );
        let (mut rx, exit, mut running) = spawn(&command, None, &[], &[], 80, 24).unwrap();
        let mut out = String::new();
        while !out.contains("ready") {
            out.push_str(&String::from_utf8_lossy(&rx.recv().await.unwrap()));
        }
        assert!(running.interrupt());
        assert!(running.interrupted);
        while rx.recv().await.is_some() {}
        assert_eq!(exit.await.unwrap(), Some(7), "its handler ran");
        assert!(done.is_file());
    }
}

#[cfg(all(test, unix))]
mod group {
    #[tokio::test]
    async fn killing_a_program_ends_what_it_started_too() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        // a supervisor: its child outlives it unless the group goes
        let command = format!("sleep 300 & echo $! > {}; wait", pidfile.display());
        let (_out, exit, mut running) = super::spawn(&command, None, &[], &[], 80, 24).unwrap();
        for _ in 0..200 {
            if std::fs::read_to_string(&pidfile).is_ok_and(|p| !p.trim().is_empty()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let child = std::fs::read_to_string(&pidfile).unwrap();
        let alive = || {
            std::process::Command::new("kill")
                .args(["-0", child.trim()])
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        assert!(alive());
        assert!(running.kill());
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), exit).await;
        for _ in 0..200 {
            if !alive() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(!alive(), "the program's own process went with it");
    }
}

/// The app killed (no handler, no quit) ends the program its Run started
/// (40.0: left running). Linux: the program ignores the hangup its
/// terminal's end sends, and the guard ends it, as `sonde run`'s does.
/// Windows: no guard; its pseudo-console closes with the app and ends what
/// is attached to it (D-677: no Job Object, the workspace has no `unsafe`).
#[cfg(all(test, any(target_os = "linux", windows)))]
mod guarded {
    const RECORDER: &str = "SONDE_TEST_RECORDER";

    /// A program that would outlive its terminal but for its end: it
    /// writes its process id to `pid` in its folder.
    #[cfg(target_os = "linux")]
    const PROGRAM: &str = "trap '' HUP INT; sleep 300 & echo $! > pid; wait";
    #[cfg(windows)]
    const PROGRAM: &str = "powershell -NoProfile -NonInteractive -Command Set-Content -Path pid -Value $PID; Start-Sleep -Seconds 300";

    /// The process `pid` is gone (Linux: a zombie of a dead parent is).
    #[cfg(target_os = "linux")]
    fn gone(pid: u32) -> bool {
        !std::path::Path::new(&format!("/proc/{pid}")).exists()
            || std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|s| s.contains(") Z "))
    }

    #[cfg(windows)]
    fn gone(pid: u32) -> bool {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .expect("tasklist");
        !String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    }

    #[tokio::test]
    async fn a_program_ends_with_the_app_killed() {
        // the app: starts the program in the folder given, then waits to
        // be killed
        if let Ok(dir) = std::env::var(RECORDER) {
            let (mut out, _exit, mut running) =
                super::spawn(PROGRAM, Some(dir.as_str()), &[], &[], 80, 24).unwrap();
            // answers where the cursor is, as the app's Run does: Windows'
            // pseudo-console asks before its program runs, and waits
            let mut seen = Vec::new();
            while let Some(b) = out.recv().await {
                seen.extend_from_slice(&b);
                if seen.windows(4).any(|w| w == b"\x1b[6n") {
                    seen.clear();
                    running.write(b"\x1b[1;1R");
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        let mut app = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "run::guarded::a_program_ends_with_the_app_killed",
                "--nocapture",
            ])
            .env(RECORDER, dir.path())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let waited = std::time::Instant::now();
        let pid = loop {
            // (PowerShell's Set-Content may write a byte-order mark)
            if let Some(p) = std::fs::read_to_string(&pidfile).ok().and_then(|p| {
                p.trim_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u32>()
                    .ok()
            }) {
                break p;
            }
            assert!(waited.elapsed().as_secs() < 60, "the program never started");
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        assert!(!gone(pid), "the program runs");
        app.kill().unwrap();
        app.wait().unwrap();
        let waited = std::time::Instant::now();
        while !gone(pid) {
            assert!(
                waited.elapsed().as_secs() < 15,
                "the program outlived the app"
            );
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
