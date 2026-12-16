//! `sonde`: headless diagnosis for scripts and CI.
//!
//! Exit codes (also in docs/cli.md):
//!
//! | code | meaning |
//! |---|---|
//! | 0 | done, nothing to report |
//! | 1 | a probe failed (a guarantee broke), or the check found a problem |
//! | 2 | probes behaved differently from AWS (no failure), a replay answered differently |
//! | 3 | `run --verdict`: the same as the program's run before (0 better, 1 worse) |
//! | 4 | findings worth attention (stale uploads, a missing lifecycle rule) |
//! | 5 | `run --verdict`: not told against the program's run before |
//! | 6 | `run --verdict`: no verdict, the program failed (its status is `run.exitCode`) |
//! | 64 | usage error |
//! | 65 | a run (or another file given to read) is not what it should be |
//! | 70 | the operation failed (connection, credentials, permissions) |
//! | 77 | refused by sonde before anything was changed (an endpoint it protects, a `--yes` with no dry run to confirm or whose bucket changed since) |

// std's, but a closed pipe ends the output, not the command: `sonde check |
// head` keeps check's exit code ([`output::Stdout`]); and a key's control
// characters are written out, never sent ([`sonde_fmt::terminal`])
macro_rules! println {
    () => {
        $crate::output::print_out(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::output::print_out(format_args!($($arg)*), true)
    };
}

macro_rules! print {
    ($($arg:tt)*) => {
        $crate::output::print_out(format_args!($($arg)*), false)
    };
}

// and what goes to stderr: neither writes a control character sonde did not
// put there itself ([`sonde_fmt::terminal`])
macro_rules! eprintln {
    () => {
        $crate::output::print_err(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::output::print_err(format_args!($($arg)*), true)
    };
}

macro_rules! eprint {
    ($($arg:tt)*) => {
        $crate::output::print_err(format_args!($($arg)*), false)
    };
}

mod cmd;
mod output;

use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

#[derive(Parser)]
// (bin_name: "Usage: sonde", not the file's name, "sonde.exe" on Windows)
#[command(name = "sonde", bin_name = "sonde", version, about = "See what your software does to S3: its requests recorded, read as operations, replayed elsewhere", long_about = None)]
pub struct Cli {
    // (the variables are read by sonde_core's Paths, not by clap: an option
    // clap takes from the environment is "used", and its usage line for a
    // missing argument would name it as required)
    /// Configuration directory (default: $SONDE_CONFIG_DIR or the platform's).
    #[arg(long, global = true, help_heading = "Global options")]
    config_dir: Option<std::path::PathBuf>,
    /// Data directory: runs, scans, audit log (default: $SONDE_DATA_DIR or the platform's).
    #[arg(long, global = true, help_heading = "Global options")]
    data_dir: Option<std::path::PathBuf>,
    /// Use an endpoint not in the configuration: its URL (credentials from the AWS default chain).
    #[arg(long, global = true, help_heading = "Global options")]
    url: Option<String>,
    /// Region for --url and `endpoints add` (default: an AWS URL's, else
    /// AWS_REGION or AWS_DEFAULT_REGION, else us-east-1).
    #[arg(long, global = true, help_heading = "Global options")]
    pub region: Option<String>,
    /// Path-style addressing for --url.
    #[arg(long, global = true, help_heading = "Global options")]
    pub path_style: bool,
    /// A PEM CA bundle for --url.
    #[arg(long, global = true, help_heading = "Global options")]
    pub ca_file: Option<std::path::PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a command with its S3 requests recorded: sonde run -- <command>.
    Run(cmd::record::RunArgs),
    /// Production traffic as a run: an S3 server access log, CloudTrail events, a HAR or an OpenTelemetry trace, a file or s3://.
    Import(cmd::runs::ImportArgs),
    /// The recorded runs, newest first; prune old ones.
    Runs(cmd::runs::RunsArgs),
    /// Print a recorded run: its operations, findings and figures.
    Show(cmd::record::ShowArgs),
    /// A run against a budget or a baseline run: exit 1 when it is over (for CI).
    Check(cmd::record::CheckArgs),
    /// A run as one HTML file anyone opens in a browser.
    Share(cmd::share::ShareArgs),
    /// A run's requests sent again to another endpoint, and the answers compared.
    Replay(cmd::replay::ReplayArgs),
    /// A bucket's size and why, and its incomplete uploads.
    Bucket(cmd::bucket::BucketArgs),
    /// Configured endpoints.
    Endpoints(cmd::endpoints::EndpointArgs),
    /// The tour's job in FILE, played against AWS_ENDPOINT_URL (what the app's demo runs).
    #[command(hide = true)]
    DemoJob {
        /// The job's file (`export.py`, as the tour writes it).
        file: std::path::PathBuf,
    },
    /// Ends the program PID when the sonde that ran it ends first (`run`'s own).
    #[command(hide = true)]
    Guard {
        pid: u32,
        /// PID leads a process group: the whole group is ended.
        #[arg(long)]
        group: bool,
    },
}

/// `sonde completions <shell>` and `sonde man <dir>`: what a release
/// archive carries (docs/cli.md). Commands of their own, outside [`Cli`]: no
/// help, completion or page lists them.
#[derive(Parser)]
#[command(name = "sonde", bin_name = "sonde")]
enum Generate {
    /// A shell's completions, to standard output.
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
    /// The manual pages, sonde.1 and one per command, written to a folder.
    Man { dir: std::path::PathBuf },
}

fn generate() -> ExitCode {
    let what = match Generate::try_parse() {
        Ok(w) => w,
        Err(e) => {
            let _ = e.print();
            return ExitCode::from(if e.use_stderr() { 64 } else { 0 });
        }
    };
    match what {
        Generate::Completions { shell } => {
            clap_complete::generate(shell, &mut Cli::command(), "sonde", &mut std::io::stdout());
            ExitCode::SUCCESS
        }
        Generate::Man { dir } => {
            let made = std::fs::create_dir_all(&dir)
                .and_then(|()| clap_mangen::generate_to(Cli::command(), &dir));
            match made {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("sonde: {}: {e}", dir.display());
                    ExitCode::from(70)
                }
            }
        }
    }
}

/// The commands as `sonde --help` lists them: by what they are for, not in
/// one list of eleven.
const GROUPS: &[(&str, &[&str])] = &[
    ("Record", &["run", "import", "replay"]),
    ("Read a run", &["runs", "show", "check", "share"]),
    ("Buckets", &["bucket", "endpoints"]),
];

/// The top-level command with its help grouped. Each line is the command's
/// own (its doc comment), so the two cannot drift; a command no group names
/// is listed under the last.
fn grouped(cmd: clap::Command) -> clap::Command {
    let about = |c: &clap::Command| c.get_about().map(|a| a.to_string()).unwrap_or_default();
    let mut named: Vec<(String, String)> = cmd
        .get_subcommands()
        .filter(|c| !c.is_hide_set())
        .map(|c| (c.get_name().to_string(), about(c)))
        .collect();
    let width = named.iter().map(|(n, _)| n.len()).max().unwrap_or(0).max(4);
    let mut help = String::from("{about-with-newline}\n{usage-heading} {usage}\n");
    for (i, (heading, names)) in GROUPS.iter().enumerate() {
        let mut lines: Vec<(String, String)> = names
            .iter()
            .filter_map(|n| {
                let at = named.iter().position(|(name, _)| name == n)?;
                Some(named.remove(at))
            })
            .collect();
        if i + 1 == GROUPS.len() {
            lines.append(&mut named);
            lines.push((
                "help".into(),
                "Print this message or the help of a command: sonde help run".into(),
            ));
        }
        help.push_str(&format!("\n{heading}:\n"));
        for (name, about) in lines {
            help.push_str(&format!("  {name:<width$}  {about}\n"));
        }
    }
    help.push_str(
        "\nFor coding agents: sonde run --demo -o r.sonde -- <command>, then sonde show r.sonde -f json;\nmake every member's fix of diagnoses[0] at its at[], then run its verify\n(the fields and exit codes: https://github.com/hxddh/sonde/blob/main/docs/agents.md)\n",
    );
    help.push_str("\nOptions:\n{options}");
    scoped(cmd.help_template(help))
}

/// The commands that only read what is on this machine: a run's file,
/// the configuration. The options that say which store to talk to are not
/// theirs.
const READS_FILES: &[&str] = &["runs", "show", "check", "share"];

/// The options of the endpoint, which a command that reads
/// files has no use for: left out of its help (they are still taken, as
/// every global option is).
const OF_THE_STORE: &[&str] = &["url", "region", "path_style", "ca_file"];

/// The command tree with each command's help showing the global options
/// it can use.
fn scoped(mut cmd: clap::Command) -> clap::Command {
    // a command that has an option of its own under a global one's id keeps
    // its own: the same option, hidden
    let hidden: Vec<clap::Arg> = cmd
        .get_arguments()
        .filter(|a| OF_THE_STORE.contains(&a.get_id().as_str()))
        .map(|a| a.clone().hide(true))
        .collect();
    for name in READS_FILES {
        cmd = cmd.mut_subcommand(name, |sub| sub.args(hidden.clone()));
    }
    cmd
}

/// What `sonde` alone prints: the tour, a real run, and where to read more.
const START: &str = "\
sonde run --demo               a finding, its line of code and its fix, then the fix measured
sonde run -- <your command>    your program's S3 requests (AWS credentials, or an endpoint: sonde endpoints add)
sonde help                     every command; docs: https://github.com/hxddh/sonde/tree/main/docs
";

fn main() -> ExitCode {
    // `sonde … | head`: a closed pipe ends the output quietly. What sonde
    // writes goes through output::Stdout and runs on to its exit code; a
    // library's own print that meets one ends here, as a process a pipe
    // closed on does (141: 128 + SIGPIPE), never as a success
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or("");
        if msg.contains("Broken pipe") {
            std::process::exit(141);
        }
        previous(info);
    }));
    // `sonde` alone: where to start
    if std::env::args_os().len() == 1 {
        print!("{START}");
        return ExitCode::SUCCESS;
    }
    if matches!(
        std::env::args().nth(1).as_deref(),
        Some("completions" | "man")
    ) {
        return generate();
    }
    // a mistake in the command is a usage error (64), as docs/cli.md says; help and --version are not
    let parsed = grouped(Cli::command())
        .try_get_matches()
        .and_then(|m| Cli::from_arg_matches(&m));
    // asked for JSON: its errors are JSON on stdout too (36.0)
    let json = cmd::asks_json(&std::env::args().collect::<Vec<_>>());
    let cli = match parsed {
        Ok(c) => c,
        Err(e) => {
            let _ = e.print();
            if !e.use_stderr() {
                return ExitCode::SUCCESS;
            }
            if json {
                let text = e.render().to_string();
                let message = text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim_start_matches("error: ")
                    .to_string();
                output::print_json(&cmd::Coded::new("bad-flag", message, None).json());
            }
            return ExitCode::from(64);
        }
    };
    // (no runtime, no data directory: a pipe waited on)
    if let Command::Guard { pid, group } = &cli.command {
        return ExitCode::from(cmd::run::guard(*pid, *group) as u8);
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let code = rt.block_on(async {
        let sonde = match cmd::open(&cli) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("sonde: {e}");
                if json {
                    output::print_json(&cmd::Coded::new("usage", e, None).json());
                }
                return 64;
            }
        };
        let code = match &cli.command {
            Command::Run(a) => cmd::record::run(&sonde, &cli, a).await,
            Command::Runs(a) => cmd::runs::run(&sonde, a).await,
            Command::Import(a) => cmd::runs::import(&sonde, a).await,
            Command::Show(a) => cmd::record::show(&sonde, a).await,
            Command::Share(a) => cmd::share::run(&sonde, a).await,
            Command::Replay(a) => cmd::replay::run(&sonde, a).await,
            Command::Check(a) => cmd::record::check(&sonde, a).await,
            Command::Bucket(a) => cmd::bucket::run(&sonde, &cli, a).await,
            Command::Endpoints(a) => cmd::endpoints::run(&sonde, &cli, a).await,
            Command::DemoJob { file } => cmd::demo::job(file).await,
            Command::Guard { .. } => Ok(0),
        };
        let e = match code {
            Ok(c) => return c,
            Err(e) => e,
        };
        // the same, as JSON on stdout, when JSON was asked for and nothing
        // was written there yet (a document cut short is not followed by
        // another: stderr and the exit code say it)
        let refused = e
            .downcast_ref::<s3raw::S3Error>()
            .is_some_and(|s3| s3.kind == s3raw::ErrorKind::Refused);
        let (coded, exit) = cmd::Coded::of(&e, refused);
        if json && !output::wrote_any() {
            output::print_json(&coded.json());
        }
        match e {
            // a mistake in the command or in sonde.toml: 64, as the docs say
            e if exit == 64 || exit == 65 => {
                eprintln!("sonde: {e:#}");
                exit
            }
            e => {
                eprintln!("sonde: {}", cmd::said(&format!("{e:#}")));
                if let Some(s3) = e.downcast_ref::<s3raw::S3Error>() {
                    if let Some(id) = s3.record_id
                        && let Some(r) = sonde.log().get(id)
                    {
                        eprintln!(
                            "  {} {} → {}",
                            r.method,
                            r.rare().url,
                            r.status
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| "no response".into())
                        );
                    }
                    if s3.kind == s3raw::ErrorKind::Refused {
                        77
                    } else {
                        70
                    }
                } else {
                    70
                }
            }
        }
    });
    // an exit status past what a process can return (Windows' are 32-bit)
    // still says it failed: 1, not its low byte (256 would read as 0)
    ExitCode::from(match code {
        0..=255 => code as u8,
        _ => 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_in_one_group_of_the_help() {
        let cmd = Cli::command();
        let grouped: Vec<&str> = GROUPS.iter().flat_map(|(_, n)| n.iter().copied()).collect();
        for c in cmd.get_subcommands().filter(|c| !c.is_hide_set()) {
            assert_eq!(
                grouped.iter().filter(|n| **n == c.get_name()).count(),
                1,
                "{} is in no group, or in two",
                c.get_name()
            );
        }
        // and no group names a command that is gone
        for name in &grouped {
            assert!(
                cmd.get_subcommands().any(|c| c.get_name() == *name),
                "{name} is no command"
            );
        }
    }
}
