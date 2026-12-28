//! `sonde share`: a run as one HTML file anyone opens in a browser — the
//! app's own views (findings, operations, output lined up, requests, the
//! Time pane, and a comparison with another run first), with nothing to
//! install and nothing to serve.

use std::path::PathBuf;
use std::sync::Arc;

use clap::Args;
use sonde_core::Sonde;

#[derive(Args)]
pub struct ShareArgs {
    /// The run (default: as `show` takes it). Two: the run before and the run
    /// after, compared; the run before as `sonde check --baseline` takes
    /// one (a run, `auto` for the program's baseline, or an https URL).
    #[arg(num_args = 0..=2, value_name = "[BEFORE] RUN")]
    files: Vec<PathBuf>,
    /// The file to write (default: `<run>.html` here).
    #[arg(long, short = 'o')]
    out: Option<PathBuf>,
    /// Write over the file if it is there (else it is refused).
    #[arg(long)]
    force: bool,
    /// Replace bucket and key names with tokens and drop headers, bodies, URLs,
    /// the program's output and arguments: safe to send outside.
    #[arg(long)]
    redact: bool,
    /// Gone in 39.0: the run before is the first of two.
    #[arg(long, num_args = 0..=1, default_missing_value = "", hide = true)]
    baseline: Option<String>,
}

/// The run a page is compared with: the first of two (a run, `auto` or
/// a URL).
async fn baseline_of(
    s: &Arc<Sonde>,
    a: &ShareArgs,
    file: &std::path::Path,
) -> anyhow::Result<Option<(PathBuf, Option<tempfile::TempPath>)>> {
    let asked = match a.files.as_slice() {
        [before, _] => before.to_string_lossy(),
        _ => return Ok(None),
    };
    if asked.starts_with("https://") || asked.starts_with("http://") {
        let t = super::check::fetch_baseline(&asked).await?;
        return Ok(Some((t.to_path_buf(), Some(t))));
    }
    if asked != "auto" {
        return Ok(Some((super::runs::resolve(s, &a.files[0]), None)));
    }
    let dir = s.paths().runs();
    let key = sonde_analysis::run::read_header(file)
        .as_ref()
        .and_then(sonde_analysis::program::key_of);
    let found = key.and_then(|k| {
        sonde_analysis::program::baselines(&dir)
            .get(&k)
            .map(|n| dir.join(n))
            .filter(|p| p.is_file())
    });
    if found.is_none() {
        eprintln!("no baseline yet for this run's program: the page shows the run alone");
    }
    Ok(found.map(|p| (p, None)))
}

/// How the page names the run it is compared with: as `check` names a run
/// (its file and when it was recorded); redacted, when only. A file's name
/// is its user's words, and `--redact` is for a page sent outside.
fn compared_name(
    file: &std::path::Path,
    header: &sonde_analysis::run::RunHeader,
    redact: bool,
) -> String {
    let named = super::check::run_line(file, Some(header));
    if !redact {
        return named;
    }
    match named.split_once(" · ") {
        Some((_, recorded)) => format!("{} · {recorded}", sonde_analysis::report::ANOTHER_RUN),
        None => sonde_analysis::report::ANOTHER_RUN.to_string(),
    }
}

/// The page, written beside where it goes: with the permissions a file the
/// user asks for gets (docs/security.md), the umask's for a new file, the
/// file's own for one written over (`--force`), not a temporary file's 0600.
fn page_file(
    out: &std::path::Path,
    parent: &std::path::Path,
) -> std::io::Result<tempfile::NamedTempFile> {
    let mut b = tempfile::Builder::new();
    b.prefix(".sonde-share-").suffix(".part");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // made with 0666, as File::create makes a file: the umask takes its share
        b.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let part = b.tempfile_in(parent)?;
    if let Ok(was) = std::fs::metadata(out) {
        part.as_file().set_permissions(was.permissions())?;
    }
    Ok(part)
}

/// A run's endpoint URL as a page may show it: a run recorded before 35.1
/// kept the password of its authority (`https://me:pw@host`).
fn scrub_url(header: &mut sonde_analysis::run::RunHeader) {
    header.url = reqlog::redact::redact_url(&header.url);
}

pub async fn run(s: &Arc<Sonde>, a: &ShareArgs) -> anyhow::Result<i32> {
    if let Some(b) = &a.baseline {
        let b = if b.is_empty() { "BEFORE" } else { b };
        return Err(super::usage_hint(
            format!(
                "--baseline is gone (39.0): the run before is the first of two, `sonde share {b} RUN`"
            ),
            format!("`sonde share {b} RUN`"),
        ));
    }
    let file = match a.files.last() {
        Some(f) => super::runs::resolve(s, f),
        None => super::record::which_run(s, super::record::project_name().as_deref())?.0,
    };
    if !file.exists() {
        return Err(super::runs::no_such_run(s, &file));
    }
    // the page: -o, else the run's name here; a file that is there is not written over unasked
    let out = a.out.clone().unwrap_or_else(|| {
        let stem = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "run".into());
        let stem = stem
            .strip_suffix(".gz")
            .unwrap_or(&stem)
            .strip_suffix(".sonde")
            .unwrap_or(&stem)
            .to_string();
        PathBuf::from(format!("{stem}.html"))
    });
    super::record::refuse_existing(&out, a.force)?;
    // redacting changes every record, so all are read in full; otherwise
    // the run is read for what it amounts to, and each request is
    // written from the file as its turn comes
    let keep = if a.redact {
        sonde_analysis::run::Keep::All
    } else {
        // (with the program's output: the page shows its lines)
        sonde_analysis::run::Keep::AnalysisAndLogs
    };
    let mut run = super::runs::read(&file, keep)?;
    scrub_url(&mut run.header);
    // priced before redaction hides the endpoint
    let prices = super::record::request_prices_for(s, &run.header.endpoint);
    let full = (!a.redact).then_some(file.as_path());
    let base = baseline_of(s, a, &file).await?;
    let compare = match &base {
        None => {
            if a.redact {
                sonde_analysis::report::redact(&mut run);
            }
            None
        }
        Some((path, _)) => {
            let mut before = super::runs::read(path, keep)?;
            scrub_url(&mut before.header);
            let name = compared_name(path, &before.header, a.redact);
            if a.redact {
                // both together: their names become the same tokens
                sonde_analysis::report::redact_all(&mut [&mut before, &mut run]);
            }
            let run_of = |x: &sonde_analysis::run::RunFile| {
                sonde_analysis::profile::Run::analysed(&x.header, &x.records, &x.vitals, &prices)
            };
            let change = sonde_analysis::profile::compare_runs(&run_of(&before), &run_of(&run))
                .of_programs(
                    sonde_analysis::program::key_of(&before.header).as_deref(),
                    sonde_analysis::program::key_of(&run.header).as_deref(),
                );
            let signals = |x: &sonde_analysis::run::RunFile| {
                sonde_analysis::signals::of_run(&x.records, &prices, &x.header)
            };
            let profile = |x: &sonde_analysis::run::RunFile| {
                sonde_analysis::profile::profile(&x.records, &prices)
            };
            let compared = sonde_analysis::share::Compared {
                name,
                change,
                signals: [signals(&before), signals(&run)],
                profiles: [profile(&before), profile(&run)],
            };
            drop(before);
            Some(compared)
        }
    };
    // written whole beside it, then put in its place: a page that could not be made leaves nothing
    let parent = out
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut part = page_file(&out, parent)?;
    // (an agent's words name what they are of: none beside tokens)
    let review = (!a.redact)
        .then(|| sonde_analysis::review::load(&file))
        .flatten();
    sonde_analysis::share::write_page(
        &run,
        full,
        &prices,
        compare.as_ref(),
        review.as_ref(),
        part.as_file_mut(),
    )?;
    part.persist(&out).map_err(|e| e.error)?;
    eprintln!(
        "Wrote {} — one file: open it in a browser, or send it as you would the run",
        out.display()
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 35.0.1 wrote the page 0600, as the temporary file it was made as.
    #[cfg(unix)]
    #[test]
    fn a_page_has_the_permissions_of_a_file_made_here() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let plain = t.path().join("plain");
        std::fs::File::create(&plain).unwrap();
        let out = t.path().join("page.html");
        let part = page_file(&out, t.path()).unwrap();
        part.persist(&out).unwrap();
        assert_eq!(mode(&out), mode(&plain));
        // a file written over keeps its own
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o640)).unwrap();
        page_file(&out, t.path()).unwrap().persist(&out).unwrap();
        assert_eq!(mode(&out), 0o640);
    }

    #[test]
    fn a_page_names_no_password_of_the_store() {
        let mut h = sonde_analysis::run::RunHeader::new("adhoc", "https://s3", "r", None);
        // as a run before 35.1 kept it
        h.url = "https://me:hunter2@s3.example.com/".into();
        scrub_url(&mut h);
        assert_eq!(h.url, "https://me@s3.example.com/");
    }

    /// 33.0's review: a redacted comparison still named the baseline's file.
    #[test]
    fn a_redacted_page_does_not_name_the_file_it_is_compared_with() {
        let file = std::path::Path::new("/home/alice/acme-payroll/acct-123456789012.sonde");
        let header = sonde_analysis::run::RunHeader::new("prod", "https://s3", "r", None);
        let shown = compared_name(file, &header, false);
        assert!(
            shown.starts_with("run acct-123456789012.sonde · recorded "),
            "{shown}"
        );
        let redacted = compared_name(file, &header, true);
        assert!(
            redacted.starts_with("another run · recorded 2"),
            "{redacted}"
        );
        for name in ["123456789012", "acct", "alice", "acme", "sonde"] {
            assert!(!redacted.contains(name), "{name} in {redacted}");
        }
    }
}
