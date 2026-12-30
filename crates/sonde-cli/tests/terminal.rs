//! What a person at a terminal sees: every command run in one of its own
//! (a pty), and nothing of what it writes there an escape sequence spelt
//! out. The other tests read a pipe, where sonde writes no colour: `show`'s
//! bar was `\e[33m█\e[0m` sixty times over, for eight versions (53.0).
#![cfg(unix)]

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

/// What `args` prints in a terminal of `columns`, and its exit code.
fn seen(dir: &Path, columns: u16, args: &[&str]) -> (String, Option<i32>) {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&ours).unwrap();
    unlockpt(&ours).unwrap();
    let name = ptsname(&ours, Vec::new()).unwrap();
    let theirs = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    let size = rustix::termios::Winsize {
        ws_row: 40,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    rustix::termios::tcsetwinsize(&theirs, size).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_sonde"));
    command
        .args(args)
        .current_dir(dir)
        .env("SONDE_CONFIG_DIR", dir.join("config"))
        .env("SONDE_DATA_DIR", dir.join("data"))
        .env("AWS_CONFIG_FILE", dir.join("aws-config"))
        .env("AWS_SHARED_CREDENTIALS_FILE", dir.join("aws-credentials"))
        .env("AWS_EC2_METADATA_DISABLED", "true")
        .env("TERM", "xterm-256color")
        .env_remove("NO_COLOR")
        .stdin(Stdio::null())
        .stdout(theirs.try_clone().unwrap())
        .stderr(theirs);
    for k in ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_PROFILE"] {
        command.env_remove(k);
    }
    let mut child = command.spawn().unwrap();
    // (the command holds the terminal's other side: gone, it ends when the child does)
    drop(command);
    let mut ours = std::fs::File::from(ours);
    let mut out = Vec::new();
    let mut buf = [0u8; 65536];
    // (an ended terminal is an error on Linux, an end elsewhere)
    while let Ok(n) = ours.read(&mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let code = child.wait().unwrap().code();
    (String::from_utf8_lossy(&out).into_owned(), code)
}

/// Writes and reads one after another, signed (sonde refuses what is not),
/// and time of its own; the standard library alone.
const PROGRAM: &str = r#"
import hashlib, hmac, os, time, urllib.error, urllib.request
at = os.environ["AWS_ENDPOINT_URL_S3"]
key, secret = os.environ["AWS_ACCESS_KEY_ID"], os.environ["AWS_SECRET_ACCESS_KEY"]
region = os.environ.get("AWS_REGION", "us-east-1")
def ask(method, path, body=b""):
    now = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime())
    host, digest = at.split("//")[1], hashlib.sha256(body).hexdigest()
    names = "host;x-amz-content-sha256;x-amz-date"
    asked = f"{method}\n{path}\n\nhost:{host}\nx-amz-content-sha256:{digest}\nx-amz-date:{now}\n\n{names}\n{digest}"
    scope = f"{now[:8]}/{region}/s3/aws4_request"
    k = ("AWS4" + secret).encode()
    for part in (now[:8], region, "s3", "aws4_request"):
        k = hmac.new(k, part.encode(), hashlib.sha256).digest()
    text = f"AWS4-HMAC-SHA256\n{now}\n{scope}\n{hashlib.sha256(asked.encode()).hexdigest()}"
    signature = hmac.new(k, text.encode(), hashlib.sha256).hexdigest()
    headers = {
        "x-amz-date": now,
        "x-amz-content-sha256": digest,
        "Authorization": f"AWS4-HMAC-SHA256 Credential={key}/{scope}, SignedHeaders={names}, Signature={signature}",
    }
    request = urllib.request.Request(at + path, data=body or None, method=method, headers=headers)
    try:
        return urllib.request.urlopen(request).read()
    except urllib.error.HTTPError as e:
        return e.code
def work():
    for i in range(16):
        ask("PUT", f"/demo-bucket/terminal/{i}.txt", b"x" * 100)
        ask("GET", f"/demo-bucket/terminal/{i}.txt")
        time.sleep(0.02)
    ask("GET", "/demo-bucket/terminal/none.txt")
work()
"#;

#[test]
fn nothing_a_terminal_is_shown_is_an_escape_spelt_out() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    std::fs::write(d.join("job.py"), PROGRAM).unwrap();
    let run = [
        "run", "-e", "demo", "-o", "a.sonde", "--", "python3", "job.py",
    ];
    let (first, code) = seen(d, 100, &run);
    assert_eq!(code, Some(0), "{first}");
    let (_, code) = seen(
        d,
        100,
        &[
            "run", "-e", "demo", "-o", "b.sonde", "--", "python3", "job.py",
        ],
    );
    assert_eq!(code, Some(0));
    let mut said = vec![("run".to_string(), first)];
    let mut commands: Vec<Vec<&str>> = vec![
        vec!["show", "a.sonde"],
        vec!["show", "a.sonde", "--all"],
        vec!["show", "a.sonde", "--requests"],
        vec!["show", "a.sonde", "--errors"],
        vec!["show", "b.sonde", "--since", "a.sonde"],
        vec!["check", "b.sonde", "--baseline", "a.sonde"],
        vec!["runs"],
        vec!["runs", "trend"],
        vec!["run", "-e", "demo", "--live", "--", "python3", "job.py"],
        vec![
            "run", "-e", "demo", "--trial", "errors", "--", "python3", "job.py",
        ],
        vec!["replay", "a.sonde", "-e", "demo"],
        vec!["endpoints"],
        vec!["endpoints", "test", "demo"],
        vec!["review", "a.sonde", "--case"],
        vec!["run", "--help"],
        vec!["no-such-command"],
    ];
    const BY: [&str; 19] = [
        "path",
        "state",
        "critical",
        "retry",
        "data",
        "order",
        "publish",
        "history",
        "origin",
        "failure",
        "overwrite",
        "premise",
        "arrival",
        "listing",
        "lineage",
        "kind",
        "prefix",
        "size",
        "caller",
    ];
    commands.extend(BY.iter().map(|by| vec!["show", "a.sonde", "--by", by]));
    for columns in [100, 60] {
        for c in &commands {
            said.push((
                format!("{} ({columns})", c.join(" ")),
                seen(d, columns, c).0,
            ));
        }
    }
    for (what, text) in &said {
        for spelt in ["\\e[", "\\x1b", "\\u{1b}", "\\r"] {
            let line = text.lines().find(|l| l.contains(spelt)).unwrap_or("");
            assert!(!text.contains(spelt), "{what} spells out an escape: {line}");
        }
        assert!(
            !text.trim().is_empty() || what.contains("--errors"),
            "{what} says nothing"
        );
        // no colour is left on: what comes after it is the shell's
        if let Some(last) = text
            .rfind("\u{1b}[")
            .filter(|i| !text[*i..].starts_with("\u{1b}[2K"))
        {
            assert!(
                text[last..].starts_with("\u{1b}[0m"),
                "{what} leaves a colour on"
            );
        }
    }
    // and the bar is there, in its colours
    let whole = &said
        .iter()
        .find(|(w, _)| w == "show a.sonde (100)")
        .unwrap()
        .1;
    assert!(whole.matches("█\u{1b}[0m").count() > 50, "{whole}");
}
