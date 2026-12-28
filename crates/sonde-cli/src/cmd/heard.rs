//! What a recorded program prints, passed on as it comes and kept in its
//! run. The program finds what it would without sonde: a pipe where sonde
//! was given a pipe or a file, a terminal where it was given one (a
//! pseudo-terminal of its own for output alone: the keyboard, and Ctrl-C,
//! stay the real one's). Windows' console is left to the program, and its
//! output there is not kept.

use std::io::{IsTerminal, Read, Write};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use sonde_analysis::logs::Keeper;
use sonde_analysis::run::RunWriter;

/// How long what is left to read is waited for once the program ended:
/// another it started may hold its output open.
const LAST: std::time::Duration = std::time::Duration::from_millis(300);

pub(super) struct Heard {
    keeper: Arc<Mutex<Option<Keeper>>>,
    over: Vec<Receiver<()>>,
    #[cfg(unix)]
    terminals: Vec<Terminal>,
}

/// One end to read, and the file it is passed on to.
struct Way {
    from: Box<dyn Read + Send>,
    to: std::fs::File,
}

impl Heard {
    /// Gives `child` its output to print to, and passes it on.
    pub(super) fn begin(child: &mut tokio::process::Command, writer: Arc<RunWriter>) -> Heard {
        let mut out = Heard {
            keeper: Arc::new(Mutex::new(None)),
            over: Vec::new(),
            #[cfg(unix)]
            terminals: Vec::new(),
        };
        let ways = out.ways(child);
        *out.keeper.lock().expect("keeper") = Some(Keeper::new(writer, ways.len().max(1)));
        for (i, mut way) in ways.into_iter().enumerate() {
            let keeper = out.keeper.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            out.over.push(rx);
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 64 << 10];
                loop {
                    let n = match way.from.read(&mut buf) {
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        // (a pseudo-terminal's end is an error on Linux)
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    if let Some(k) = keeper.lock().expect("keeper").as_mut() {
                        k.hears(i, &buf[..n]);
                    }
                    // nobody reads it any more (`sonde run … | head`): nor
                    // does this, and the program finds its pipe closed
                    if way.to.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = tx.send(());
            });
        }
        out
    }

    /// Whatever the program's terminal is wide now, its own is told.
    pub(super) fn resized(&self) {
        #[cfg(unix)]
        for t in &self.terminals {
            t.resized();
        }
    }

    /// The program ended: the last of it read and kept.
    pub(super) fn end(mut self) {
        #[cfg(unix)]
        for t in &mut self.terminals {
            t.program = None;
        }
        let until = std::time::Instant::now() + LAST;
        for o in std::mem::take(&mut self.over) {
            let _ = o.recv_timeout(until.saturating_duration_since(std::time::Instant::now()));
        }
        if let Some(mut k) = self.keeper.lock().expect("keeper").take() {
            k.end();
        }
    }

    #[cfg(unix)]
    fn ways(&mut self, child: &mut tokio::process::Command) -> Vec<Way> {
        use std::os::fd::AsFd;
        let (stdout, stderr) = (std::io::stdout(), std::io::stderr());
        // one file for both (`2>&1`, a terminal): one pipe, so that what is
        // printed to one after the other stays in that order
        let id = |fd: std::os::fd::BorrowedFd| {
            (rustix::fs::fstat(fd).ok()).map(|s| (s.st_dev, s.st_ino, s.st_rdev))
        };
        let (a, b) = (id(stdout.as_fd()), id(stderr.as_fd()));
        let one = a.is_some() && a == b;
        let mut ways = Vec::new();
        if let Some((stdio, way)) = self.way(stdout.as_fd(), stdout.is_terminal()) {
            if one && let Ok(same) = stdio.try_clone() {
                child.stderr(same);
            }
            child.stdout(stdio);
            ways.push(way);
        }
        if !one && let Some((stdio, way)) = self.way(stderr.as_fd(), stderr.is_terminal()) {
            child.stderr(stdio);
            ways.push(way);
        }
        ways
    }

    /// None where it cannot be made: the program is left what sonde has.
    #[cfg(unix)]
    fn way(
        &mut self,
        to: std::os::fd::BorrowedFd,
        terminal: bool,
    ) -> Option<(std::os::fd::OwnedFd, Way)> {
        let file = std::fs::File::from(to.try_clone_to_owned().ok()?);
        if terminal {
            let (t, program, from) = Terminal::like(to).ok()?;
            self.terminals.push(t);
            let from = Box::new(std::fs::File::from(from));
            return Some((program, Way { from, to: file }));
        }
        let (from, program) = std::io::pipe().ok()?;
        let from = Box::new(from);
        Some((program.into(), Way { from, to: file }))
    }

    #[cfg(windows)]
    fn ways(&mut self, child: &mut tokio::process::Command) -> Vec<Way> {
        use std::os::windows::io::AsHandle;
        let mut ways = Vec::new();
        let (stdout, stderr) = (std::io::stdout(), std::io::stderr());
        let way = |to: std::os::windows::io::BorrowedHandle| {
            let to = std::fs::File::from(to.try_clone_to_owned().ok()?);
            let (from, program) = std::io::pipe().ok()?;
            let from: Box<dyn Read + Send> = Box::new(from);
            Some((program, Way { from, to }))
        };
        if !stdout.is_terminal()
            && let Some((program, w)) = way(stdout.as_handle())
        {
            child.stdout(program);
            ways.push(w);
        }
        if !stderr.is_terminal()
            && let Some((program, w)) = way(stderr.as_handle())
        {
            child.stderr(program);
            ways.push(w);
        }
        ways
    }

    #[cfg(not(any(unix, windows)))]
    fn ways(&mut self, _child: &mut tokio::process::Command) -> Vec<Way> {
        Vec::new()
    }
}

/// A terminal for a program's output, as wide as the one it stands for.
#[cfg(unix)]
struct Terminal {
    real: std::os::fd::OwnedFd,
    own: std::os::fd::OwnedFd,
    /// The program's end, held till it has ended: closed by all, macOS lets
    /// go what was not read.
    program: Option<std::os::fd::OwnedFd>,
}

#[cfg(unix)]
impl Terminal {
    /// It, the end the program prints to, and the end that is read.
    fn like(
        real: std::os::fd::BorrowedFd,
    ) -> std::io::Result<(Terminal, std::os::fd::OwnedFd, std::os::fd::OwnedFd)> {
        use rustix::fs::{Mode, OFlags};
        use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
        use rustix::termios::{OptionalActions, OutputModes, tcgetattr, tcsetattr};
        let own = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
        rustix::io::fcntl_setfd(&own, rustix::io::FdFlags::CLOEXEC)?;
        grantpt(&own)?;
        unlockpt(&own)?;
        let name = ptsname(&own, Vec::new())?;
        let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
        let program = rustix::fs::open(name.as_c_str(), flags, Mode::empty())?;
        // (its line ends are the real terminal's to make, once)
        let mut how = tcgetattr(&program)?;
        how.output_modes.remove(OutputModes::OPOST);
        tcsetattr(&program, OptionalActions::Now, &how)?;
        let t = Terminal {
            real: real.try_clone_to_owned()?,
            own: own.try_clone()?,
            program: Some(program.try_clone()?),
        };
        t.resized();
        Ok((t, program, own))
    }

    fn resized(&self) {
        use rustix::termios::{tcgetwinsize, tcsetwinsize};
        if let Ok(size) = tcgetwinsize(&self.real) {
            let _ = tcsetwinsize(&self.own, size);
        }
    }
}
