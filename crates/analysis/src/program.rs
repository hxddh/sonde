//! A program over its runs: the runs of one command, each reduced to the
//! figures that move when the program changes (requests, waiting, cost,
//! errors, findings), and a run checked against a budget or a baseline run:
//! what `sonde check` gates CI on, and what the app's history shows.

use serde::{Deserialize, Serialize};

use crate::episode::Observation;
use crate::profile::Profile;
use reqlog::Record;

/// The program a run ran, as runs of it are grouped: what its command
/// runs ([`short_name`]: `etl` for `python3 etl.py 5`), whatever its
/// arguments; a log source's imports are its own (`logs of s3://b/logs/`,
/// [`LOGS_OF`]). A replay, a file imported once or a recording without a
/// command has none.
pub fn program_key(command: Option<&str>) -> Option<String> {
    let c = command?.trim();
    if c.is_empty() || c.starts_with("replay of ") || c.starts_with("imported from ") {
        return None;
    }
    if c.starts_with(LOGS_OF) {
        return Some(c.to_string());
    }
    short_name(c)
}

/// Whether a run is an import (a log's, a trace's), by its command.
pub fn is_import(command: Option<&str>) -> bool {
    command.is_some_and(|c| c.starts_with("imported from ") || c.starts_with(LOGS_OF))
}

/// How many sent an import's requests, when they are several (a log's roles,
/// a trace's services): its span is no one program's time, so nothing is
/// said to limit it, to be waited for or to be saved of it (56.0).
pub fn several(header: &crate::run::RunHeader, records: &[reqlog::Record]) -> Option<usize> {
    is_import(header.command.as_deref())
        .then(|| {
            let who = records.iter().filter_map(sonde_proxy::callers::caller);
            who.collect::<std::collections::HashSet<_>>().len()
        })
        .filter(|n| *n > 1)
}

/// The command of a log source's imports, before its place: their runs make
/// a history and `sonde check` holds them to a baseline like any program's.
pub const LOGS_OF: &str = "logs of ";

/// What changed between two runs' commands: the words that differ, after
/// the option they follow, `--limit 200 → 20`. Runs of one program may
/// differ so; less of a finding then is a smaller workload, not a fix. A
/// trial's place (`{trial}`, `$SONDE_TRIAL`) is no change. None when the
/// words are the same, or either is not known. Secrets are hidden.
pub fn command_change(a: Option<&str>, b: Option<&str>) -> Option<String> {
    let (a, b) = (a?, b?);
    let words = |c: &str| -> Vec<String> {
        let c = shell_inner(c);
        scrub_words(shell_words(&c), 0)
            .iter()
            .map(|w| without_trial(&unquote(w)))
            .flat_map(|w| w.split_whitespace().map(String::from).collect::<Vec<_>>())
            .collect()
    };
    let (wa, wb) = (words(a), words(b));
    if wa == wb {
        return None;
    }
    let same = wa.iter().zip(&wb).take_while(|(x, y)| x == y).count();
    let tail = wa[same..]
        .iter()
        .rev()
        .zip(wb[same..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let part = |w: &[String]| -> String {
        let t = w.join(" ");
        if t.is_empty() {
            "—".into()
        } else if t.chars().count() > 40 {
            format!("{}…", t.chars().take(39).collect::<String>())
        } else {
            t
        }
    };
    let option = same
        .checked_sub(1)
        .map(|i| &wa[i])
        .filter(|w| w.starts_with('-'))
        .map_or(String::new(), |w| format!("{w} "));
    Some(format!(
        "{option}{} → {}",
        part(&wa[same..wa.len() - tail]),
        part(&wb[same..wb.len() - tail])
    ))
}

/// The command a shell is given to run, `X` of `sh -c X` and `bash -c X`
/// (a single argument to `-c`, nothing after it): the same command as `X`
/// typed alone (the Action runs its `run` as `bash -c`). Any other
/// command as it is.
fn shell_inner(command: &str) -> std::borrow::Cow<'_, str> {
    let words = shell_words(command);
    match &words[..] {
        [shell, c, inner]
            if c == "-c"
                && matches!(
                    unquote(shell).rsplit(['/', '\\']).next(),
                    Some("sh" | "bash")
                ) =>
        {
            unquote(inner).into()
        }
        _ => command.into(),
    }
}

/// A word without the trial's place in it (`{trial}`, `$SONDE_TRIAL`,
/// `${SONDE_TRIAL}`, `%SONDE_TRIAL%`) and the one separator before it:
/// `s3://b/etl-{trial}/` is `s3://b/etl/`.
fn without_trial(word: &str) -> String {
    let mut w = word.to_string();
    for place in ["{trial}", "${SONDE_TRIAL}", "$SONDE_TRIAL", "%SONDE_TRIAL%"] {
        while let Some(at) = w.find(place) {
            let from = w[..at]
                .char_indices()
                .next_back()
                .filter(|(_, c)| "-_./=:".contains(*c))
                .map_or(at, |(i, _)| i);
            w.replace_range(from..at + place.len(), "");
        }
    }
    w
}

/// The program a run belongs to: the name it was given, else what its
/// command runs ([`program_key`]).
pub fn key_of(header: &crate::run::RunHeader) -> Option<String> {
    // (a replay or an import of a named run is still none)
    program_key(header.command.as_deref())?;
    match header.name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => Some(name.to_string()),
        _ => program_key(header.command.as_deref()),
    }
}

/// A shell word that sets a variable for the command: `NAME=value`.
fn is_assignment(word: &str) -> bool {
    match word.split_once('=') {
        Some((name, _)) => {
            !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !name.starts_with(|c: char| c.is_ascii_digit())
        }
        None => false,
    }
}

/// A command's shell words as typed, quotes kept (`TOKEN="ab cd"` is one
/// word), and `;`, `&&`, `||`, `|`, `&` as words of their own.
fn shell_words(command: &str) -> Vec<String> {
    shell_spans(command).into_iter().map(|(_, w)| w).collect()
}

/// [`shell_words`], each with where it is in `command` (its bytes): what
/// [`scrub_command`] puts a hidden word back in, the rest as typed.
fn shell_spans(command: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut chars = command.char_indices().peekable();
    // where the word being read starts
    let mut from = 0;
    let flush = |word: &mut String,
                 words: &mut Vec<(std::ops::Range<usize>, String)>,
                 from: usize,
                 to: usize| {
        if !word.is_empty() {
            words.push((from..to, std::mem::take(word)));
        }
    };
    while let Some((at, c)) = chars.next() {
        if word.is_empty() {
            from = at;
        }
        match quote {
            Some(q) => {
                word.push(c);
                if c == '\\' && q == '"' {
                    if let Some((_, n)) = chars.next() {
                        word.push(n);
                    }
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    word.push(c);
                }
                // an escape only before what it escapes: `C:\Python\x.exe`
                // is a Windows path, not escapes
                '\\' if chars
                    .peek()
                    .is_some_and(|(_, n)| n.is_whitespace() || "\\'\";|&$`".contains(*n)) =>
                {
                    word.push(c);
                    if let Some((_, n)) = chars.next() {
                        word.push(n);
                    }
                }
                ';' | '|' | '&' => {
                    flush(&mut word, &mut words, from, at);
                    let mut op = c.to_string();
                    if chars.peek().map(|(_, n)| *n) == Some(c) && c != ';' {
                        op.push(chars.next().unwrap().1);
                    }
                    words.push((at..at + op.len(), op));
                }
                c if c.is_whitespace() => flush(&mut word, &mut words, from, at),
                c => word.push(c),
            },
        }
    }
    flush(&mut word, &mut words, from, command.len());
    words
}

fn is_separator(word: &str) -> bool {
    matches!(word, ";" | "&&" | "||" | "|" | "&")
}

/// The word without its quotes and escapes.
fn unquote(word: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        // an escape only before what it escapes (a Windows path keeps its backslashes)
        let escapes = chars
            .peek()
            .is_some_and(|n| n.is_whitespace() || "\\'\";|&$`".contains(*n));
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '\\') | (Some('"'), '\\') if escapes => out.extend(chars.next()),
            (_, c) => out.push(c),
        }
    }
    out
}

/// Commands that set the stage for the program rather than being it.
const STAGE: &[&str] = &[
    "cd", "sleep", "echo", "export", "set", "source", ".", "true", "time", "nice", "exec",
    "printf", "wait", "nohup", "exit",
];

/// The program a command runs, by name (`python` for
/// `AWS_SECRET_ACCESS_KEY=… /usr/bin/python etl.py`): past the variables it
/// sets, `env` and its options, never one of their values. Of a compound
/// command (`cd etl && python load.py`), the first that is not a step
/// setting the stage.
pub fn program_name(command: &str) -> Option<String> {
    let words = shell_words(command);
    let mut first = None;
    for part in words.split(|w| is_separator(w)) {
        let mut it = part.iter().peekable();
        let mut name = None;
        while let Some(w) = it.next() {
            if is_assignment(w) {
                continue;
            }
            if w == "env" {
                // env's own options; -u and -C take a value
                while let Some(o) = it.peek() {
                    if is_assignment(o) {
                        it.next();
                    } else if o.starts_with('-') {
                        let takes = matches!(o.as_str(), "-u" | "-C" | "--unset" | "--chdir");
                        it.next();
                        if takes {
                            it.next();
                        }
                    } else {
                        break;
                    }
                }
                continue;
            }
            // its file's name, a path written with either separator
            name = unquote(w)
                .rsplit(['/', '\\'])
                .next()
                .map(String::from)
                .filter(|f| !f.is_empty());
            break;
        }
        let Some(name) = name else { continue };
        if !STAGE.contains(&name.as_str()) {
            return Some(name);
        }
        first.get_or_insert(name);
    }
    first
}

/// What a command runs, by a short name: the script an interpreter runs
/// (`etl` of `python etl.py --day 2`, `pytest` of `python -m pytest`), the
/// command a shell is given (`aws` of `sh -c 'aws s3 cp …'`), the image a
/// container runs (`aws-cli` of `docker run amazon/aws-cli s3 ls`), else the
/// program itself (`load` of `./load --all`). Letters, digits, `-` and `_`:
/// a program without a name of its own goes by it ([`program_key`]), and its
/// run files are named by it.
pub fn short_name(command: &str) -> Option<String> {
    const INTERPRETERS: &[&str] = &[
        "python", "python3", "py", "node", "ruby", "java", "deno", "bun", "perl", "php", "uv",
        "poetry", "npx", "dotnet",
    ];
    const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash"];
    let program = program_name(command)?;
    let stem = |f: &str| {
        let name = f.rsplit(['/', '\\']).next().unwrap_or(f);
        name.split('.').next().unwrap_or(name).to_string()
    };
    // a Windows program by its file's name: `python.exe`, `npx.cmd`
    let bare = [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|x| {
            let at = program.len().checked_sub(x.len())?;
            (program.is_char_boundary(at) && program[at..].eq_ignore_ascii_case(x))
                .then(|| &program[..at])
        })
        .unwrap_or(&program);
    let base = bare.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    // the words after the program's own, to the end of its part
    let words: Vec<String> = shell_words(command).iter().map(|w| unquote(w)).collect();
    let after: Vec<&str> = words
        .iter()
        .skip_while(|w| w.rsplit(['/', '\\']).next() != Some(program.as_str()))
        .skip(1)
        .take_while(|w| !is_separator(w))
        .map(String::as_str)
        .collect();
    // (a shell that only sets the stage, `sh -c 'exit 3'`, is the shell)
    if SHELLS.contains(&base)
        && let Some(at) = after.iter().position(|w| *w == "-c")
        && let Some(inner) = after.get(at + 1)
        && program_name(inner).is_some_and(|p| !STAGE.contains(&p.as_str()))
    {
        return short_name(inner);
    }
    if matches!(base, "docker" | "podman")
        && let Some(image) = sonde_proxy::container::image(&after)
    {
        // `registry/amazon/aws-cli:2.40` is `aws-cli`
        let last = image.rsplit('/').next().unwrap_or(image);
        return safe_name(last.split([':', '@']).next().unwrap_or(last));
    }
    let mut name = stem(&program);
    if INTERPRETERS.contains(&base) || INTERPRETERS.contains(&bare) || SHELLS.contains(&base) {
        // what it runs: a module (-m), the first word after it that is a
        // file, not an option; code given inline (-c, -e) has no name of its own
        let mut it = after.iter();
        while let Some(w) = it.next() {
            match *w {
                "-m" => {
                    if let Some(m) = it.next() {
                        name = m.to_string();
                    }
                    break;
                }
                "-c" | "-e" | "--eval" => break,
                w if !w.starts_with('-') && w.contains('.') && !w.contains('=') => {
                    name = stem(w);
                    break;
                }
                _ => {}
            }
        }
    }
    safe_name(&name)
}

/// A name with letters, digits, `-` and `_` only (each other character a
/// `-`, none at either end): none when nothing is left.
fn safe_name(name: &str) -> Option<String> {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_matches('-').to_string();
    (!name.is_empty()).then_some(name)
}

/// What a run's file is named by, after its time: the program's
/// name (`--name`, `[program] name`), else its command's short name
/// ([`short_name`]: `etl` of `python3 etl.py`, not `python3`).
pub fn file_stem(name: Option<&str>, command: Option<&str>) -> Option<String> {
    name.and_then(safe_name)
        .or_else(|| command.and_then(short_name))
}

/// The command with the value of every variable it sets hidden
/// (`AWS_SECRET_ACCESS_KEY=…`), quoted values whole: what may leave the machine.
pub fn scrub_command(command: &str) -> String {
    scrub_at(command.trim(), 0)
}

/// How deep a quoted command in a quoted command is read as one: past it,
/// a word is a word (`sh -c "bash -c '…'"` is two; a hundred nested quotes
/// read each in the one around it took seconds, a fuzz find in 34.6.0).
const NESTED_MOST: u8 = 3;

fn scrub_at(command: &str, depth: u8) -> String {
    let spans = shell_spans(command);
    let words: Vec<String> = spans.iter().map(|(_, w)| w.clone()).collect();
    let said = scrub_words(words, depth);
    // what it hides put in place of its words, the rest as typed (38.0 joined
    // the words with spaces: `echo x >&2` was stored as `echo x > & 2`, which
    // no shell runs)
    let mut out = String::new();
    let mut at = 0;
    for ((span, word), said) in spans.iter().zip(&said) {
        if said != word {
            out.push_str(&command[at..span.start]);
            out.push_str(said);
            at = span.end;
        }
    }
    out.push_str(&command[at..]);
    out
}

/// Words with any secret in them hidden ([`scrub_word`]), and the word after
/// an option that names a secret (`--token …`).
fn scrub_words(words: Vec<String>, depth: u8) -> Vec<String> {
    let mut after_secret = false;
    // the word after a shell's `-c` (`-c`, `-lc`, `-ce`) is a command of its
    // own; another program's `-c` takes an argument like any option
    let mut after_c = false;
    let mut shell = false;
    let mut shell_arg = false;
    // the word after `-H`/`--header` and `-u`/`--user` (curl's)
    let (mut after_header, mut after_user) = (false, false);
    words
        .into_iter()
        .map(|w| {
            let command = std::mem::take(&mut after_c);
            // a shell's script quoted whole is read as a command; one in
            // pieces of quotes, or not quoted (`-lc '--pass''word=x'`,
            // `-c --user=me:x`), first as the word it makes
            let script = command && quoted_whole(&w).is_some();
            let hide = std::mem::take(&mut after_secret)
                && !w.starts_with('-')
                && ![";", "|", "||", "&", "&&"].contains(&w.as_str());
            if hide {
                return "…".to_string();
            }
            let header = std::mem::take(&mut after_header);
            let user = std::mem::take(&mut after_user);
            if (header || user)
                && let Some(v) = hidden_value(&unquoted(&w), header)
            {
                // a header whose value is the next word (`-H x-api-key: …`)
                if header && no_value(&unquoted(&w)) {
                    after_secret = true;
                    return w;
                }
                return quoted_as(&w, &v);
            }
            // (an option quoted is the option: `'-H' 'Authorization: …'`)
            let plain = unquoted(&w);
            after_header = ["-H", "--header"].contains(&plain.as_str());
            after_user = ["-u", "--user"].contains(&plain.as_str());
            if !script {
                // `--header=…`, and the value given with its option:
                // `-H'Authorization: …'`, `-uuser:…`
                for (option, header) in [
                    ("--header=", true),
                    ("--user=", false),
                    ("-H", true),
                    ("-u", false),
                ] {
                    if let Some(v) = plain
                        .strip_prefix(option)
                        .and_then(|v| hidden_value(v, header))
                    {
                        if header && no_value(&plain[option.len()..]) {
                            (after_secret, after_header, after_user) = (true, false, false);
                            return w;
                        }
                        return quoted_as(&w, &format!("{option}{v}"));
                    }
                }
            }
            // an option that names a secret, its value the next word:
            // `--token abc`, `--password= abc`
            after_secret = (!w.contains('=') && names_secret(&plain))
                || plain
                    .strip_suffix('=')
                    .is_some_and(|n| !n.contains('=') && names_secret(n));
            let flags = w.len() >= 2
                && w.starts_with('-')
                && !w.starts_with("--")
                && w[1..].chars().all(|c| c.is_ascii_alphabetic());
            after_c = shell && flags && w.contains('c');
            if is_separator(&w) {
                (shell, shell_arg) = (false, false);
            } else if std::mem::take(&mut shell_arg) {
                // a shell option's argument (`-o pipefail`): still the shell's
            } else if shell
                && ["-o", "+o", "-O", "+O", "--rcfile", "--init-file"].contains(&w.as_str())
            {
                shell_arg = true;
            } else if !w.starts_with('-') && !command && !is_assignment(&w) {
                // the program a word goes to: the last word not an option
                // (`'/bin/bash'` is bash)
                let base = plain.rsplit(['/', '\\']).next().unwrap_or(&plain);
                shell = ["sh", "bash", "zsh", "dash", "ksh"].contains(&base);
            }
            let said = scrub_word(&w, script, depth);
            // a script in pieces of quotes that hides nothing as a word:
            // read as the shell reads it (`-c 'cd x && 'TOKEN=a' ./y'`)
            if command
                && !script
                && said == w
                && depth < NESTED_MOST
                && w.contains(['\'', '"', '\\'])
            {
                let inner = unquoted(&w);
                let scrubbed = scrub_at(&inner, depth + 1);
                if scrubbed != inner {
                    return quoted_as(&w, &scrubbed);
                }
            }
            said
        })
        .collect()
}

/// Whether a header's word ends at its name (`x-api-key:`): its value is
/// the next word.
fn no_value(plain: &str) -> bool {
    plain
        .split_once(':')
        .is_some_and(|(_, v)| v.trim().is_empty())
}

/// Whether a shell runs something to make this value: a value that is a
/// command or process substitution (`$(…)`, backticks, `<(…)`), in double
/// quotes or none. Such a value is code, not a secret, and is shown (as the
/// app's `runsCode`); text before one (`SECRET$(whoami)`) is not, nor one in
/// single quotes, where the shell runs nothing.
fn runs_code(value: &str) -> bool {
    let v = value.strip_prefix('"').unwrap_or(value);
    ["$(", "`", "<(", ">("].iter().any(|c| v.starts_with(c))
}

/// The quote a word is quoted whole in, and what is in it: one pair from
/// its first character to its last (`'a b'`, `"a \"b\""`), not pieces that
/// start and end with one (`'--pass''word=x'`).
fn quoted_whole(w: &str) -> Option<(char, &str)> {
    let q = w.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let mut chars = w.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        if c == '\\' && q == '"' {
            chars.next();
        } else if c == q {
            return (i + 1 == w.len()).then(|| (q, &w[1..i]));
        }
    }
    None
}

/// A shell word as the program receives it: its quotes taken away and
/// its escapes made (`'--password='secret` is `--password=secret`).
fn unquoted(w: &str) -> String {
    let mut out = String::with_capacity(w.len());
    let mut quote: Option<char> = None;
    let mut chars = w.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '\\') | (Some('"'), '\\') => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            (_, c) => out.push(c),
        }
    }
    out
}

/// A header's value (`-H 'Authorization: …'`) or a user's password
/// (`-u me:…`) hidden: none when it holds no secret. A header holds one
/// where [`reqlog::redact::redact_header`] hides its value, or where its
/// name names one as an option's would (`X-Api-Key`, `X-Auth-Token`).
fn hidden_value(plain: &str, header: bool) -> Option<String> {
    let (name, rest) = plain.split_once(':')?;
    if !header {
        // `user:password`, not a flag's own value (`-url=http://…`,
        // `-u1000:1000`, a user and group)
        let digits = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit());
        let user = !name.contains(['=', '/']) && !rest.starts_with("//");
        return (user && !(digits(name) && digits(rest))).then(|| format!("{name}:…"));
    }
    let n = name.trim();
    (reqlog::redact::redact_header(n, "x") != "x" || names_secret(&format!("-{n}")))
        .then(|| format!("{n}: …"))
}

/// `value` written as `w` was: in its quotes, or in single ones when it has
/// a space and `w` was not quoted whole.
fn quoted_as(w: &str, value: &str) -> String {
    if let Some((q, _)) = quoted_whole(w) {
        return format!("{q}{value}{q}");
    }
    if value.contains(char::is_whitespace) {
        format!("'{value}'")
    } else {
        value.to_string()
    }
}

/// A word's URLs with their presigned parameters hidden as a run's record
/// hides them ([`reqlog::redact::redact_query_value`]: the signature and a
/// session's token, the key id shortened): `?X-Amz-Signature=…`.
fn scrub_presigned(w: &str) -> String {
    if !w.contains("://") {
        return w.to_string();
    }
    let b = w.as_bytes();
    let mut out = String::with_capacity(w.len());
    let (mut i, mut copied) = (0, 0);
    while i < b.len() {
        if !matches!(b[i], b'?' | b'&') {
            i += 1;
            continue;
        }
        let start = i + 1;
        let name_end = start
            + b[start..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                .count();
        if name_end == start || b.get(name_end) != Some(&b'=') {
            i = start;
            continue;
        }
        let value_end = name_end
            + 1
            + b[name_end + 1..]
                .iter()
                .take_while(|c| {
                    !matches!(c, b'&' | b'#' | b'\'' | b'"') && !c.is_ascii_whitespace()
                })
                .count();
        let (name, value) = (&w[start..name_end], &w[name_end + 1..value_end]);
        let red = reqlog::redact::redact_query_value(name, value);
        if red != value {
            out.push_str(&w[copied..=name_end]);
            out.push_str(&red.replace(reqlog::redact::MASK, "…"));
            copied = value_end;
        }
        i = value_end;
    }
    out.push_str(&w[copied..]);
    out
}

/// An option (`--api-key`, `-password`) whose name says it holds a secret.
/// A bare `--key` is an object's key (`aws s3api get-object --key …`): kept.
fn names_secret(option: &str) -> bool {
    let lower = option.to_ascii_lowercase();
    let name = lower.trim_start_matches('-');
    option.starts_with('-')
        && (["secret", "password", "passwd", "token", "credential"]
            .iter()
            .any(|s| name.contains(s))
            || (name.ends_with("key") && name != "key"))
}

/// A word with any secret in it hidden: a variable's value, an option that
/// names a secret (`--password=…`), a URL's password (`https://me:…@host`),
/// and these inside a quoted command (`sh -c 'KEY=… python x.py'`). Any
/// other quoted word is one argument, its value to the closing quote
/// (`'--password=my secret'`, as a run's command quotes an argument with a
/// space in it, is `'--password=…'`).
fn scrub_word(w: &str, command: bool, depth: u8) -> String {
    if let Some((name, value)) = w.split_once('=')
        && (is_assignment(w) || names_secret(name))
        && !runs_code(value)
    {
        return format!("{name}=…");
    }
    if let Some((q, inner)) = quoted_whole(w) {
        'whole: {
            if !command
                && let Some((name, value)) = inner.split_once('=')
                && (is_assignment(inner) || names_secret(name))
                && (q == '\'' || !runs_code(value))
            {
                return format!("{q}{name}=…{q}");
            }
            // (one word quoted is no command, a URL's `&` its query's; but
            // a shell's script is one, spaces or none: `sh -c 'TOKEN=a;./x'`)
            if depth >= NESTED_MOST || (!command && !inner.contains(char::is_whitespace)) {
                break 'whole;
            }
            // a command in double quotes is read as the shell reads it, its
            // escaped quotes quotes (`sh -c "etl --password=\"my secret\""`)
            let inner = if q == '"' {
                inner
                    .replace("\\\\", "\u{0}")
                    .replace("\\\"", "\"")
                    .replace('\u{0}', "\\")
            } else {
                inner.to_string()
            };
            let scrubbed = scrub_at(&inner, depth + 1);
            if scrubbed != inner {
                let scrubbed = if q == '"' {
                    scrubbed.replace('\\', "\\\\").replace('"', "\\\"")
                } else {
                    scrubbed
                };
                // (its URLs read whole too: `'https://me:pw@h/a b?X-Amz-Signature=…'`)
                return scrub_presigned(&scrub_userinfo(&format!("{q}{scrubbed}{q}")));
            }
        }
    }
    // a word quoted in pieces is the word they make (`'--password='secret`,
    // `'--password=my '"secret"`): its name read so, its value hidden whole
    if !command && w.contains(['\'', '"', '\\']) {
        let plain = unquoted(w);
        // (a value that is a command, quoted, is shown; text before one is not)
        if let Some((name, value)) = plain.split_once('=')
            && (is_assignment(&plain) || names_secret(name))
            && !["$(", "`", "<(", ">("].iter().any(|c| value.starts_with(c))
        {
            return format!("{name}=…");
        }
        // a URL's secrets in the word the pieces make
        // (`'https://h/k?X-Amz-Signature='abc`)
        if quoted_whole(w).is_none() {
            let scrubbed = scrub_presigned(&scrub_userinfo(&plain));
            if scrubbed != plain {
                return quoted_as(w, &scrubbed);
            }
        }
    }
    scrub_presigned(&scrub_userinfo(w))
}

/// `scheme://user:password@host` with the password hidden.
fn scrub_userinfo(w: &str) -> String {
    let mut out = String::with_capacity(w.len());
    let mut rest = w;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        // the user's part runs to the last `@` before a path, a query or a
        // fragment (a password may hold `;`, `,`, a space or an `@`); the
        // host past it to a `,`, `;` or space, where a second URL in the
        // same word starts (`a://u:p@h1,b://…`)
        let path_at = tail.find(['/', '?', '#']).unwrap_or(tail.len());
        let info_end = tail[..path_at].rfind('@').map_or(0, |at| at + 1);
        let host_end = info_end
            + tail[info_end..path_at]
                .find([',', ';', ' '])
                .unwrap_or(path_at - info_end);
        let authority = &tail[..host_end];
        match authority.rsplit_once('@') {
            Some((info, host)) if info.contains(':') => {
                let user = info.split_once(':').map_or(info, |(u, _)| u);
                out.push_str(&format!("{user}:…@{host}"));
            }
            _ => out.push_str(authority),
        }
        rest = &tail[host_end..];
    }
    out.push_str(rest);
    out
}

/// A program's command as a CI step runs it (`sonde check --init`, the
/// app's Copy CI step): what may be written in a file that is committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiCommand {
    /// The step's `run`: the command with the variables it set to a secret
    /// taken out, and any other secret hidden (`…`).
    pub run: String,
    /// The variables taken out: the step's `env`, each from the
    /// repository's secret of its name.
    pub secrets: Vec<String>,
    /// Whether `run` holds a secret hidden (`…`): one to replace with a
    /// secret before the step runs.
    pub hidden: bool,
}

/// `command` as a CI step runs it ([`CiCommand`]): a variable it sets
/// first is read from the repository's secrets unless it is a setting
/// ([`plain_setting`]) or its value a number or a yes or no, and holds no
/// URL's password or signature. Any other secret is hidden as
/// [`scrub_command`] hides it.
pub fn ci_command(command: &str) -> CiCommand {
    ci_words(command, true)
}

/// [`ci_command`]; `scrubbed`: a `…` in it is a value hidden (a run's file
/// since 36.0), not the command's own.
fn ci_words(command: &str, hidden_marks: bool) -> CiCommand {
    let command = command.trim();
    let words = shell_words(command);
    let leading = words.iter().take_while(|w| is_assignment(w)).count();
    let (mut kept, mut secrets) = (Vec::<String>::new(), Vec::<String>::new());
    let mut rest = command;
    // (variables set for a command that follows: `A=1; ./x` sets none for it)
    if words.get(leading).is_some_and(|w| !is_separator(w)) {
        for w in &words[..leading] {
            // a word is kept as it was typed: the rest starts with it
            let Some(after) = rest.strip_prefix(w.as_str()) else {
                break;
            };
            let (name, value) = w.split_once('=').unwrap_or((w, ""));
            let plain = unquoted(value);
            // a value made by a command is not one; one known to be plain
            // stays; any other may be (`DB_PASS`, a webhook's URL, a
            // connection string): read from the repository's secrets
            // (a value hidden already, `…`, of a command from elsewhere: the
            // repository's secret, whatever its name; never written as `…`)
            let secret = (hidden_marks && plain.contains('…'))
                || (!runs_code(value)
                    && (names_secret(&format!("-{name}"))
                        || scrub_presigned(&scrub_userinfo(&plain)) != plain
                        || !(plain_setting(name) || plain_value(&plain))));
            if !secret {
                kept.push(w.clone());
            } else if !secrets.iter().any(|s| s == name) {
                secrets.push(name.to_string());
            }
            rest = after.trim_start();
        }
    }
    let scrubbed = scrub_command(rest);
    // (a run recorded since 36.0 keeps its command scrubbed: what it hid
    // is `…` already)
    let hidden =
        scrubbed != rest || (hidden_marks && shell_words(rest).iter().any(|w| w.contains('…')));
    let mut run = kept.join(" ");
    if !run.is_empty() && !rest.is_empty() {
        run.push(' ');
    }
    run.push_str(if hidden { &scrubbed } else { rest });
    CiCommand {
        run,
        secrets,
        hidden,
    }
}

/// The CI step's command of the run of `header` ([`ci_command`]): as it was
/// typed, when this machine recorded it into `runs` ([`crate::typed`]: a
/// setting such as `ROWS=1000` stays as it is); else its file's, hidden in
/// part (from elsewhere: each variable hidden, `…`, is read from the
/// repository's secrets). 37.0: always the file's, so `ROWS=1000` was made a
/// secret, and `AWS_PROFILE=…` was written as such.
pub fn ci_command_of(runs: &std::path::Path, header: &crate::run::RunHeader) -> CiCommand {
    match crate::typed::typed(runs, header) {
        Some(typed) => ci_words(&typed, false),
        None => ci_command(header.command.as_deref().unwrap_or("<your command>")),
    }
}

/// A variable whose value is a setting, not a secret: a region, a
/// profile, an endpoint, a bucket, a level of logging, a runtime's own.
fn plain_setting(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "AWS_REGION",
        "AWS_DEFAULT_REGION",
        "AWS_PROFILE",
        "LOG_LEVEL",
        "RUST_LOG",
        "RUST_BACKTRACE",
        "PYTHONPATH",
        "PYTHONUNBUFFERED",
        "NODE_ENV",
        "NODE_OPTIONS",
        "JAVA_OPTS",
        "TZ",
        "LANG",
        "PATH",
        "HOME",
        "DEBUG",
        "CI",
    ];
    const ENDS: &[&str] = &[
        "_REGION",
        "_ENDPOINT",
        "_ENDPOINT_URL",
        "_BUCKET",
        "_PREFIX",
        "_LEVEL",
    ];
    let n = name.to_ascii_uppercase();
    NAMES.contains(&n.as_str()) || ENDS.iter().any(|e| n.ends_with(e)) || n.starts_with("LC_")
}

/// A value no secret is: a number, a yes or no.
fn plain_value(value: &str) -> bool {
    let v = value.to_ascii_lowercase();
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        || ["true", "false", "yes", "no", "on", "off"].contains(&v.as_str())
}

/// The GitHub Action's step that records and checks a program (`uses` the
/// action, `hxddh/sonde@v34`), its lines from `- uses:`: `run` and
/// `run-args` written as YAML's double-quoted strings, on one line
/// whatever they hold, and an `env` of the secrets taken out of `run`.
pub fn ci_step(uses: &str, ci: &CiCommand, run_args: Option<&str>) -> Vec<String> {
    let mut step = vec![
        format!("- uses: {uses}"),
        "  with:".to_string(),
        // (a `${{` the command holds is written as GitHub's literal one)
        format!(
            "    run: {}",
            yaml_quoted(&ci.run.replace("${{", "${{ '${{' }}"))
        ),
    ];
    if let Some(r) = run_args {
        step.push(format!("    run-args: {}", yaml_quoted(r)));
    }
    if !ci.secrets.is_empty() {
        step.push("  env:".into());
        step.extend(
            ci.secrets
                .iter()
                .map(|s| format!("    {s}: ${{{{ secrets.{s} }}}}")),
        );
    }
    step
}

/// `text` as a YAML double-quoted string: JSON's string, which YAML reads
/// as one, with what YAML does not print escaped too.
fn yaml_quoted(text: &str) -> String {
    serde_json::to_string(text)
        .unwrap_or_default()
        .chars()
        .map(|c| match c as u32 {
            0x7f..=0x84 | 0x86..=0x9f | 0xfffe | 0xffff => format!("\\u{:04x}", c as u32),
            _ => c.to_string(),
        })
        .collect()
}

/// A command line [`shell_join`] made, as its words again: what runs it
/// with no shell (`verifyArgv`, 39.0).
pub fn shell_argv(command: &str) -> Vec<String> {
    if cfg!(windows) {
        return windows_argv(command);
    }
    shell_words(command).iter().map(|w| unquote(w)).collect()
}

/// [`shell_argv`] as Windows splits a line: a backslash is itself unless a
/// double quote follows, so that `"\\?\C:\a b"` keeps both it begins with
/// (50.0: one was taken for an escape, and `review --prove` ran nothing).
fn windows_argv(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (_, '\\') if quote != Some('\'') => {
                let mut n = 1;
                while chars.next_if_eq(&'\\').is_some() {
                    n += 1;
                }
                let before_quote = chars.peek() == Some(&'"');
                let said = if before_quote { n / 2 } else { n };
                let word = word.get_or_insert_default();
                word.extend(std::iter::repeat_n('\\', said));
                if before_quote && n % 2 == 1 {
                    word.extend(chars.next());
                }
            }
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// An argument in double quotes as [`windows_argv`] reads it: the
/// backslashes before a quote, the closing one's too, are doubled.
fn windows_quoted(arg: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '"' {
            out.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
    out
}

/// A command as one line a shell runs as it was given: each argument quoted
/// when it needs to be (how `sonde run -- prog "my file.py"` is kept).
pub fn shell_join(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            let plain = !a.is_empty()
                && a.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
            if plain {
                a.clone()
            } else if cfg!(windows) {
                windows_quoted(a)
            } else {
                format!("'{}'", a.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The runs of the program `key` that the runs folder `dir` lists (its own
/// and those written elsewhere with `-o`), up to and with the run at `upto`
/// (made at `created`): oldest first, 30 at most, `upto` last wherever its
/// file is. The runs a program's history is reckoned over, by `check` and the
/// app alike.
pub fn runs_upto(
    dir: &std::path::Path,
    key: &str,
    upto: &std::path::Path,
    created: chrono::DateTime<chrono::Utc>,
) -> Vec<std::path::PathBuf> {
    let at = upto.canonicalize().ok();
    let listed = crate::index::runs(dir)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    let mut found: Vec<(chrono::DateTime<chrono::Utc>, std::path::PathBuf)> =
        crate::run::read_headers(listed)
            .into_iter()
            .filter_map(|(p, h)| {
                (key_of(&h).as_deref() == Some(key)
                    && h.created <= created
                    && p.canonicalize().ok() != at)
                    .then_some((h.created, p))
            })
            .collect();
    found.sort();
    let from = found.len().saturating_sub(29);
    let mut runs: Vec<_> = found.drain(from..).map(|(_, p)| p).collect();
    runs.push(upto.to_path_buf());
    runs
}

/// Each program's baseline run, by its file name, as the folder's index
/// keeps it ([`crate::index`]).
pub fn baselines(dir: &std::path::Path) -> std::collections::BTreeMap<String, String> {
    crate::index::of(dir).folder.baselines.clone()
}

/// Makes `run` (a file name in `dir`) the baseline of `program`; none: no baseline.
pub fn set_baseline(
    dir: &std::path::Path,
    program: &str,
    run: Option<&str>,
) -> std::io::Result<()> {
    crate::index::update(dir, |_| {
        (
            vec![(
                program.to_string(),
                crate::index::Change::Baseline(run.map(String::from)),
            )],
            (),
        )
    })
}

/// A run, by the figures that move when the program changes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPoint {
    pub path: String,
    pub created: String,
    pub requests: usize,
    pub waiting_ms: f64,
    pub wall_ms: f64,
    pub cost: f64,
    pub currency: String,
    /// Bytes read out of the store: what `max-transfer` holds a run to.
    #[serde(default)]
    pub bytes_out: u64,
    /// Requests that failed after their retries (a miss is no failure, and
    /// an attempt retried until it succeeded is none): what `max-errors`
    /// holds a run to ([`crate::signals::gave_up`]).
    pub errors: usize,
    /// Times a request was sent again after a failure
    /// ([`crate::signals::retries`]), and the requests the store throttled
    /// (503 SlowDown, 429): what a run that passed went through to pass.
    #[serde(default)]
    pub retries: u64,
    #[serde(default)]
    pub throttled: usize,
    pub warnings: usize,
    pub findings: usize,
    /// How long 95% of its requests took at most (0 when unknown).
    pub p95_ms: f64,
    /// The first request the recording policy refused: sonde's answer,
    /// why a program that failed did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// How it did its work ([`crate::trend`]): what its operations took,
    /// its own time with no request in flight, the requests that read what
    /// it had read before (44.0; none in figures of one run held to a budget).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<crate::trend::OperationPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "is_none_again")]
    pub again_requests: usize,
    /// From its program's start to its exit, and what that went to: its
    /// parts add up to it (46.0; none where sonde did not run it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<StatePoint>,
    /// The time its retries cost it ([`crate::retried`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_ms: Option<f64>,
}

/// The time a run spent in one state ([`crate::whole::State`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatePoint {
    pub state: String,
    pub ms: f64,
}

fn is_none_again(n: &usize) -> bool {
    *n == 0
}

pub fn run_point(
    path: &str,
    created: &str,
    records: &[Record],
    profile: &Profile,
    findings: &[Observation],
) -> RunPoint {
    RunPoint {
        path: path.into(),
        created: created.into(),
        requests: records.len(),
        waiting_ms: profile.waiting_ms,
        wall_ms: profile.wall_ms,
        p95_ms: profile.p95_ms,
        cost: profile.cost.amount,
        currency: profile.cost.currency.clone(),
        bytes_out: profile.cost.transfer.bytes,
        errors: crate::signals::gave_up(records)
            .into_iter()
            .filter(|&g| g)
            .count(),
        retries: crate::signals::retries(records),
        throttled: records
            .iter()
            .filter(|r| crate::profile::throttled(r))
            .count(),
        warnings: findings.iter().filter(|o| o.level == "warn").count(),
        findings: findings.len(),
        refused: records
            .iter()
            .find(|r| sonde_proxy::refused_by_policy(r))
            .and_then(|r| r.rare().error_body.clone()),
        ..Default::default()
    }
}

/// The figures a budget holds a run to, kept as its requests arrive: a
/// proxy left running holds eight bytes a request (its latency, for the
/// p95) and the stretches of time with a request in flight, not the records.
/// The same figures as [`run_point`] of the same records, but for a
/// failure's retry, which is known here as it arrives: the next request of
/// the failure's name once it was answered, within a minute (without the
/// rule that tells a program's poll from an SDK's retries, nor the SDK's
/// attempt numbers: what a budget holds a run to while it runs; the run's
/// own figures, reckoned when it ends, are [`run_point`]'s).
#[derive(Debug, Clone)]
pub struct RunFigures {
    prices: crate::profile::RequestPrices,
    requests: usize,
    errors: usize,
    retries: u64,
    throttled: usize,
    /// Failures a retry is owed for, by the request's name: when each was
    /// answered (µs). Counted in `errors` until their retry comes.
    owed: std::collections::HashMap<String, i64>,
    cost: f64,
    bytes_out: u64,
    latencies: Vec<f64>,
    /// Disjoint stretches with a request in flight, start to end, in µs;
    /// with each, its requests' own times added up and what of them was at
    /// the store ([`crate::signals::took_ms`]).
    busy: std::collections::BTreeMap<i64, (i64, f64, f64)>,
    /// The first request's start and the last one's end.
    span: Option<(i64, i64)>,
}

impl RunFigures {
    pub fn new(prices: crate::profile::RequestPrices) -> RunFigures {
        RunFigures {
            prices,
            requests: 0,
            errors: 0,
            retries: 0,
            throttled: 0,
            owed: Default::default(),
            cost: 0.0,
            bytes_out: 0,
            latencies: Vec::new(),
            busy: Default::default(),
            span: None,
        }
    }

    pub fn requests(&self) -> usize {
        self.requests
    }

    pub fn add(&mut self, r: &Record) {
        self.requests += 1;
        let mut start = r.time.timestamp_micros();
        let mut end = start + r.latency_us();
        // a failure retried is a request that went on: no longer one that failed
        let name = crate::signals::request_name(r);
        if let Some(&told) = self.owed.get(&name)
            && start >= told
        {
            self.owed.remove(&name);
            if start - told <= crate::signals::RETRY_WINDOW_US {
                self.errors -= 1;
                self.retries += 1;
            }
        }
        if crate::profile::throttled(r) {
            self.throttled += 1;
        }
        if crate::summary::is_failure(r) {
            self.errors += 1;
            if crate::episode::retryable(r) {
                self.owed.insert(name, end);
            }
        }
        self.cost += crate::profile::price(r, &self.prices);
        if crate::profile::billed(r) {
            self.bytes_out += crate::profile::out_bytes(r);
        }
        self.latencies.push(crate::signals::took_ms(r));
        self.span = Some(match self.span {
            Some((s, e)) => (s.min(start), e.max(end)),
            None => (start, end),
        });
        // no time in flight adds none (a log without latencies stays empty)
        if end <= start {
            return;
        }
        // the stretches it touches become one with it
        let mut whole = crate::signals::whole_ms(r);
        let mut stored = crate::signals::took_ms(r);
        while let Some((&s, &(e, w, t))) = self.busy.range(..=end).next_back()
            && e >= start
        {
            self.busy.remove(&s);
            (start, end) = (start.min(s), end.max(e));
            (whole, stored) = (whole + w, stored + t);
        }
        self.busy.insert(start, (end, whole, stored));
    }

    /// The run so far, as a point (no path, no findings: a budget's limits
    /// are on the figures).
    pub fn point(&self) -> RunPoint {
        let mut sorted = self.latencies.clone();
        sorted.sort_by(f64::total_cmp);
        // (of requests at once some of which waited for the program, about: the
        // run's own figure splits each moment among them)
        let waiting_us: f64 = (self.busy.iter())
            .map(|(s, (e, whole, stored))| match stored < whole {
                true => (e - s) as f64 * stored / whole,
                false => (e - s) as f64,
            })
            .sum();
        let wall_us = self.span.map_or(0, |(s, e)| (e - s).max(1));
        RunPoint {
            path: String::new(),
            created: String::new(),
            requests: self.requests,
            waiting_ms: waiting_us / 1000.0,
            wall_ms: wall_us as f64 / 1000.0,
            p95_ms: crate::profile::percentile(&sorted, 0.95),
            cost: self.cost,
            currency: self.prices.currency.clone(),
            bytes_out: self.bytes_out,
            errors: self.errors,
            retries: self.retries,
            throttled: self.throttled,
            warnings: 0,
            findings: 0,
            ..Default::default()
        }
    }
}

/// What a run may use: limits of its own, and how much more than its
/// baseline (a share: 0.1 is 10%).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub max_requests: Option<usize>,
    pub max_waiting_ms: Option<f64>,
    pub max_errors: Option<usize>,
    /// Bytes read out of the store, at most.
    pub max_transfer: Option<u64>,
    /// Against the baseline: requests, waiting and cost may grow this much.
    /// A baseline also holds the run to no warning it did not have.
    pub tolerance: Option<f64>,
    /// The findings the project knows, each with its count (`[check.findings]`,
    /// as `check --init` writes them): a finding of another identity, or
    /// one whose count rose, fails the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<std::collections::BTreeMap<String, usize>>,
    /// The run's times are not meaningful (the built-in demo store's), or
    /// its baseline's (or an imported log's, to the second): no row holds
    /// its waiting, to a budget or to a
    /// baseline ([`Budget::timed_by`]).
    #[serde(skip)]
    pub untimed: bool,
    /// The run itself is on the built-in demo store: a finding made of its
    /// times alone is not held either ([`by_time_alone`]). A real run's is,
    /// though its baseline be a demo run.
    #[serde(skip)]
    pub demo_run: bool,
}

impl Budget {
    /// What of a run's times is held, by where it and its baseline ran:
    /// the built-in demo store's times are not meaningful (`run --demo`
    /// says so). `check` and the app's History hold a run the same way.
    pub fn timed_by(
        mut self,
        run: &crate::run::RunHeader,
        base: Option<&crate::run::RunHeader>,
    ) -> Self {
        self.demo_run = crate::summary::indicative(run);
        // (a log timed to the second: `show` says its waiting is not known)
        let unknown = |h: &crate::run::RunHeader| h.whole_seconds || crate::summary::indicative(h);
        self.untimed = unknown(run) || base.is_some_and(unknown);
        self
    }
}

/// A check's rows as they are said: a run held both to the findings it
/// knows (`[check.findings]`) and to its baseline's warnings is said once,
/// on the findings' row, which fails when either does. JSON keeps both.
pub fn rows_said(verdicts: &[Verdict]) -> Vec<Verdict> {
    let warnings = verdicts.iter().find(|v| v.what == "warnings");
    let findings = verdicts.iter().any(|v| v.what == "findings");
    verdicts
        .iter()
        .filter(|v| !(findings && v.what == "warnings"))
        .map(|v| match warnings {
            Some(w) if findings && v.what == "findings" => Verdict {
                value: v.value.max(w.value),
                ok: v.ok && w.ok,
                ..v.clone()
            },
            _ => v.clone(),
        })
        .collect()
}

/// A finding made of a run's times alone: requests one after another that
/// at once would have taken less (`obs.serial`), a client's pool too small
/// (`obs.pool`, 38.0). Not held of a run whose
/// times are not meaningful ([`Budget::demo_run`]).
pub fn by_time_alone(o: &Observation) -> bool {
    kind_of_time_alone(&o.kind)
}

/// [`by_time_alone`] of an identity (or a kind) as `[check.findings]`
/// names it.
pub fn kind_of_time_alone(identity: &str) -> bool {
    // a pool too small (38.0): the client at its most comes and goes with
    // the store's answers
    matches!(crate::profile::kind_of(identity), "obs.serial" | "obs.pool")
}

/// One line of a check.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    /// `requests`, `waiting`, `cost`, `transfer` (bytes out), `errors`,
    /// `p95`, `warnings` or `findings` (new or grown).
    pub what: &'static str,
    pub value: f64,
    pub limit: f64,
    /// Where the limit comes from: `budget` or `baseline`.
    pub against: &'static str,
    /// The baseline's own figure, for a row held to the baseline: the
    /// limit is that with the tolerance (and a little slack) on top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<f64>,
    pub ok: bool,
    /// A timing past its limit, but not clearly ([`clear_timing_limit`]):
    /// not failed, said so (38.0: one run's timing failed a check of the
    /// same code).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unclear: bool,
}

impl Verdict {
    /// The row's name as it reads: `warnings` counts those the baseline did
    /// not have, and a run with an old warning is not a run with none.
    pub fn label(&self) -> &'static str {
        match self.what {
            "warnings" => "new warnings",
            "findings" => "new or grown findings",
            what => what,
        }
    }

    /// By how much a failed row is over what it is held to: `+23%`, or the
    /// count itself where that is none at all. A budget's row is over its
    /// limit; a baseline's row is over the baseline (a run 90% over its
    /// baseline is `+90%`, not the 73% it is past baseline-and-tolerance).
    /// None for a row that passed.
    pub fn over(&self) -> Option<String> {
        if self.ok {
            return None;
        }
        let of = self.base.unwrap_or(self.limit);
        if of <= 0.0 {
            return Some(format!("+{:.0}", self.value - of.max(0.0)));
        }
        let pct = (self.value - of) / of * 100.0;
        Some(if pct < 1.0 {
            "+<1%".to_string()
        } else {
            format!("+{pct:.0}%")
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub passed: bool,
    /// The run recorded no request: nothing reached sonde (the program's
    /// client went elsewhere). It fails, whatever it is held to.
    pub empty: bool,
    pub verdicts: Vec<Verdict>,
    /// Warnings the baseline did not have, as they read.
    pub new_warnings: Vec<String>,
    /// Findings the project does not know (`[check.findings]`), or knows
    /// with a smaller count: what fails the `findings` row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Gated>,
    /// Findings the project knows (`[check.findings]`) that the run has
    /// no more of, or less ([`loose`]): what `[check.findings]` may be
    /// tightened to, each with its count in the run (0: gone).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose: Vec<Gated>,
    /// Findings of the run's timing alone near their threshold
    /// ([`near_gated`]) the project does not know, or knows with less: a
    /// run of the same code may not have them. Said, not failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub near: Vec<Gated>,
    /// Findings of the run the project keeps on purpose (`expect`), each
    /// with why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expected: Vec<Expected>,
}

/// A finding of the run the project does not know, or knows with less of
/// it ([`Budget::known`]).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gated {
    pub identity: String,
    pub text: String,
    /// Its count in the run ([`crate::fixloop::count_of`]).
    pub count: usize,
    /// Its count as the project knows it: none for a new one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known: Option<usize>,
}

/// The run's findings `known` does not name (by identity, an entry made
/// by older rules read by these), or names with a smaller count: judged
/// as a budget is, by counts alone ([`known_moved`]: exact under a hundred,
/// past a hundredth from there), never by a share of the run (one of time
/// alone, past a fifth more). One kept on purpose (`expect`) is none.
/// A count known to a project (`[check.findings]`) against a run's: a
/// budget the project wrote, held as written, not a run before it whose
/// counts vary by chance ([`crate::fixloop::count_moved`] judges those).
/// Exact under a hundred (12 then 13 grew); from there, a hundredth of the
/// known count, rounded down, is as much (10,000 then 10,003): a count that
/// large moves by a retry or a page with no change to the program.
pub fn known_moved(known: usize, now: usize) -> std::cmp::Ordering {
    let room = if known < 100 { 0 } else { known / 100 };
    if now.abs_diff(known) <= room {
        std::cmp::Ordering::Equal
    } else {
        now.cmp(&known)
    }
}

pub fn gated(
    findings: &[Observation],
    known: &std::collections::BTreeMap<String, usize>,
) -> Vec<Gated> {
    findings
        .iter()
        .filter(|o| o.expected.is_none() && !near(o))
        .filter_map(|o| {
            let identity = crate::profile::finding_identity(o);
            let count = crate::fixloop::count_of(o);
            let was = known
                .iter()
                .find(|(k, _)| entry_names(k, &identity))
                .map(|(_, n)| *n);
            // requests one after another, or throttled: their count moves
            // with the timing, so it grew only past a fifth more (as the
            // fix loop)
            let grew = |n: usize| match crate::fixloop::varying_count(o) {
                Some(_) => count * 4 > n * 5,
                None => known_moved(n, count).is_gt(),
            };
            was.is_none_or(grew).then(|| Gated {
                identity,
                text: o.text.clone(),
                count,
                known: was,
            })
        })
        .collect()
}

/// A finding of the run's timing alone near the threshold it is found at
/// ([`Observation::near_threshold`]): one run has it and the next of the
/// same code may not. `check` fails no run for it, nor says it loose
/// (38.0: a check of the same code failed one run in two).
pub fn near(o: &Observation) -> bool {
    o.near_threshold && by_time_alone(o)
}

/// The run's findings near their threshold (of its timing alone: [`near`])
/// `known` does not name, or names with less: what [`gated`] would hold
/// were they past it. Said, not failed.
pub fn near_gated(
    findings: &[Observation],
    known: &std::collections::BTreeMap<String, usize>,
) -> Vec<Gated> {
    let near_ones: Vec<Observation> = findings
        .iter()
        .filter(|o| near(o))
        .map(|o| Observation {
            near_threshold: false,
            ..o.clone()
        })
        .collect();
    gated(&near_ones, known)
}

/// The findings `known` names that the run has none of now, or less of
/// (one whose count varies run to run, a fifth less: [`gated`]): each with
/// its count in the run, 0 for one gone. `[check.findings]` may be
/// tightened to them: what was fixed then fails the check if it comes back.
pub fn loose(
    findings: &[Observation],
    known: &std::collections::BTreeMap<String, usize>,
) -> Vec<Gated> {
    known
        .iter()
        .filter_map(|(k, &n)| {
            let k = k.trim();
            let o = findings
                .iter()
                .find(|o| entry_names(k, &crate::profile::finding_identity(o)));
            // one of the run's timing alone is there or not by its timing:
            // gone from one run is not gone (38.0)
            if kind_of_time_alone(k) {
                return None;
            }
            let count = o.map_or(0, crate::fixloop::count_of);
            let fewer = match o.and_then(crate::fixloop::varying_count) {
                Some(_) => count * 5 < n * 4,
                None => known_moved(n, count).is_lt(),
            };
            (fewer && o.is_none_or(|o| o.expected.is_none())).then(|| Gated {
                identity: k.to_string(),
                text: o.map(|o| o.text.clone()).unwrap_or_default(),
                count,
                known: Some(n),
            })
        })
        .collect()
}

/// Gives each of `loose` gone from the run (no text of its own) the text
/// its program keeps it with (`kept`, [`crate::fixloop::Program::findings`]):
/// as it last read.
pub fn kept_texts(
    loose: &mut [Gated],
    kept: &std::collections::BTreeMap<String, crate::fixloop::Tracked>,
) {
    for g in loose.iter_mut().filter(|g| g.text.is_empty()) {
        let by = kept
            .get(&g.identity)
            .or_else(|| kept.get(&crate::profile::by_rules(&g.identity)))
            .or_else(|| {
                kept.iter()
                    .find(|(k, _)| crate::profile::same_finding(k, &g.identity))
                    .map(|(_, t)| t)
            });
        if let Some(t) = by {
            g.text = t.text.clone();
        }
    }
}

/// The known findings that are gone or fewer ([`loose`]), in a line:
/// `2 known findings are gone or fewer: tighten [check.findings] to
/// "obs.hot|b/k" = 0, …` (an entry of 0 is one to remove). None for none.
pub fn loose_line(loose: &[Gated]) -> Option<String> {
    if loose.is_empty() {
        return None;
    }
    let to: Vec<String> = loose
        .iter()
        .map(|g| match g.count {
            0 => format!("remove {:?}", g.identity),
            n => format!("{:?} = {n}", g.identity),
        })
        .collect();
    Some(format!(
        "{} known finding{} {} gone or fewer: tighten [check.findings] ({})",
        loose.len(),
        if loose.len() == 1 { "" } else { "s" },
        if loose.len() == 1 { "is" } else { "are" },
        to.join(", ")
    ))
}

/// The findings near their threshold `[check.findings]` does not know
/// ([`Check::near`]), said once: not failed, and why.
pub fn near_line(near: &[Gated]) -> Option<String> {
    if near.is_empty() {
        return None;
    }
    let ids: Vec<String> = near.iter().map(|g| format!("{:?}", g.identity)).collect();
    Some(format!(
        "{} finding{} of the run's timing alone near {} threshold, not failed: a run of the same code may not have {} ({})",
        near.len(),
        if near.len() == 1 { "" } else { "s" },
        if near.len() == 1 { "its" } else { "their" },
        if near.len() == 1 { "it" } else { "them" },
        ids.join(", ")
    ))
}

/// The kinds of finding that are a fault in what the program does, not
/// in what it costs (a read written back loses a write made between):
/// never known to `[check.findings]` by `check --init`, so the check
/// fails until each is fixed.
pub const CORRECTNESS: &[&str] = &[
    "obs.failed",
    "obs.rmw",
    "obs.deletedfirst",
    "obs.earlymarker",
    "obs.mixedread",
    "obs.siblings",
    "obs.firstpage",
    "obs.clockkeys",
    "obs.nameorder",
    "obs.raced",
    "obs.passedover",
    "obs.movedfirst",
    "obs.neverread",
    "obs.nameinuse",
    "obs.staleround",
    "obs.ownoutput",
    "obs.misspelt",
    "obs.deletedinuse",
    "obs.tagslost",
    "obs.renewed",
    "obs.notstored",
    "obs.partlost",
    "obs.emptied",
    "obs.sweptunread",
    "obs.offsetlost",
    "obs.abortedinuse",
    "obs.classlost",
    "obs.metaignored",
    "obs.mirrored",
    "obs.stoppedatgap",
    "obs.elsewhere",
    "obs.overlap",
    "obs.laterlook",
    "obs.deletednewer",
    "obs.untyped",
    "obs.cachedlong",
    "obs.latekeys",
    "obs.leftover",
    "obs.metalost",
    "trial",
];

/// Whether a fault of this kind happened in the run it is found in
/// (`happened`), or would (`could`) once something else does, and what:
/// nothing of the run's shows that it did. None of a finding that costs
/// time or money, which it did. (A trial's says its own.)
pub fn seen_of(kind: &str) -> (Option<&'static str>, Option<crate::phrase::Phrase>) {
    let needs = match kind {
        "obs.rmw" => "needs.writer",
        "obs.deletedfirst" | "obs.movedfirst" => "needs.stop",
        "obs.earlymarker" => "needs.marker",
        "obs.cachedlong" => "needs.cached",
        _ if CORRECTNESS.contains(&kind) => return (Some("happened"), None),
        _ => return (None, None),
    };
    (Some("could"), Some(crate::phrase::p(needs, &[])))
}

/// What `check --init` writes as known (`[check.findings]`): each of the
/// run's findings with its count, but a fault in what the program does
/// ([`CORRECTNESS`]) the run shows as one (not a log's note), said apart
/// (identity, text): never known, so the
/// check fails until it is fixed.
pub fn known_of(
    findings: &[Observation],
) -> (
    std::collections::BTreeMap<String, usize>,
    Vec<(String, String)>,
) {
    let mut known = std::collections::BTreeMap::new();
    let mut wrong = Vec::new();
    for o in findings {
        let id = crate::profile::finding_identity(o);
        // (a log's read written back is a note: whether it was conditional
        // the log does not say, so it is counted, not held as a fault)
        // (nor one with one writer: safe as it is)
        let noted = o
            .phrases
            .first()
            .is_some_and(|p| matches!(p.key, "obs.rmw.log" | "obs.rmw.one"))
            // (nor a first page or a prefix that may be all it means)
            || (o.level == "info" && crate::profile::kind_of(&id) != "obs.rmw");
        if CORRECTNESS.contains(&crate::profile::kind_of(&id)) && !noted {
            wrong.push((id, o.text.clone()));
        } else {
            known.insert(id, crate::fixloop::count_of(o));
        }
    }
    (known, wrong)
}

/// What `sonde check --init` writes of a run ([`init_file`]): its
/// `sonde.toml`, the limit on requests it holds the program to, the
/// findings it knows (`[check.findings]`), and those it cannot know (a
/// fault to fix, (identity, text): the check fails until it is).
#[derive(Debug, Clone)]
pub struct InitFile {
    pub text: String,
    pub max_requests: u64,
    /// The `max-errors` it writes (38.0: in `check --init -f json`).
    pub max_errors: usize,
    pub known: std::collections::BTreeMap<String, usize>,
    pub wrong: Vec<(String, String)>,
}

/// What a program's runs are held to once its `sonde.toml` is written
/// ([`init_file`]): its baseline (this run, set as the file is written; or
/// the one it has), or, for a run of no program, a budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// The program has no baseline: this run becomes it.
    Set,
    /// The program's baseline, set before.
    Baseline,
    /// A budget: the run is no program's, which has no baseline.
    Budget,
}

/// The `sonde.toml` a run passes, with room to grow (`tolerance`, a
/// percent), its findings known: what `sonde check --init` writes and the
/// app shows before it writes it, one text for both. `base` is the
/// program's baseline run when it has one ([`Held::Baseline`]): the most a
/// later run may send is the baseline's with room. A demo run's finding
/// made of its times alone is not held (`check` does not hold it either).
pub fn init_file(
    run: &RunPoint,
    base: Option<&RunPoint>,
    findings: &[Observation],
    header: &crate::run::RunHeader,
    tolerance: f64,
    held_to: Held,
) -> InitFile {
    let grow = 1.0 + tolerance / 100.0;
    // the most a later run may send: the tolerance over the run it is made
    // of (its baseline's, when it has one), rounded up: at least one
    // request of room (37.0 rounded a baseline's down, and a run of 4 had
    // none: the next legitimate request failed CI)
    let of = match held_to {
        Held::Baseline => base.unwrap_or(run),
        Held::Budget | Held::Set => run,
    };
    let max_requests = (of.requests as f64 * grow - 1e-9)
        .ceil()
        .max(of.requests as f64) as u64;
    // whole figures a person reads and edits
    let waiting = timing_limit(run.waiting_ms, tolerance / 100.0).ceil();
    let held: Vec<_> = findings
        .iter()
        .filter(|o| header.endpoint != "demo" || !by_time_alone(o))
        .cloned()
        .collect();
    let (known, wrong) = known_of(&held);
    let mut text: Vec<String> = vec![
        "# sonde check: what a run of this program may use against S3.".to_string(),
        format!(
            "# Made from a run of {}; edit freely.",
            sonde_fmt::counted(run.requests as u64, "request")
        ),
    ];
    // the program this file is for: `check` holds its runs, not whichever
    // ran last in the folder ([program] name, else the folder's newest)
    if let (Some(name), Some(runs)) = (key_of(header), program_key(header.command.as_deref())) {
        text.extend([
            format!(
                "# The program this file is for: its name, and what its command runs ({}).",
                // (on one line: a command's line break would end the comment, and
                // what follows it would be read as TOML; its secrets hidden: the
                // file is committed)
                scrub_command(header.command.as_deref().unwrap_or_default())
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect::<String>()
            ),
            "[program]".to_string(),
            format!(
                "name = {}",
                serde_json::to_string(&name).unwrap_or_default()
            ),
            format!(
                "runs = {}",
                serde_json::to_string(&runs).unwrap_or_default()
            ),
            String::new(),
        ]);
    }
    // a program's runs are held to its baseline (requests, cost and
    // errors, with the tolerance of room) and to these limits of the same
    // figures: a baseline is this machine's (`auto`), and CI's data folder
    // is new each time, with none (37.0: no limit was written, and a
    // regression in CI passed with "nothing checked")
    let errors = match held_to {
        Held::Baseline => base.unwrap_or(run).errors,
        _ => run.errors,
    };
    text.push("[check]".into());
    text.push(format!("max-requests = {max_requests}"));
    // time moves from one identical run to the next: a limit made from
    // one run fails the next one in two. Left for a person to set
    text.push(format!(
        "# max-waiting = \"{waiting}ms\"   # measured {}: time varies run to run, set it with room",
        ms_text(run.waiting_ms)
    ));
    // failures after retries are no finding: held to the run's own
    text.push(format!("max-errors = {errors}"));
    if tolerance != 10.0 {
        text.push(format!("tolerance = {tolerance}"));
    }
    text.extend([
        match held_to {
            Held::Set => "baseline = \"auto\"   # the program's baseline: this run, set by --init (--set-baseline sets another)".to_string(),
            Held::Baseline => "baseline = \"auto\"   # the baseline set for the program (in the app, or --set-baseline)".to_string(),
            // a run of no program has no baseline set: `auto` would find none
            Held::Budget => "# baseline = \"other.sonde\"   # a run to hold it to: a run of no program has no baseline set".to_string(),
        },
        "# baseline = \"https://…/main.sonde\"   # or the main branch's run, kept by CI".into(),
        String::new(),
        "# The run's findings, each with its count: a run with another, or more of one, fails (none listed: any fails). One kept on purpose: its reason in place of the count.".into(),
        "[check.findings]".into(),
    ]);
    // (an identity is written as a TOML string: JSON's escapes are TOML's)
    text.extend(
        known
            .iter()
            .map(|(id, n)| format!("{} = {n}", serde_json::to_string(id).unwrap_or_default())),
    );
    text.push(String::new());
    InitFile {
        text: text.join("\n"),
        max_requests,
        max_errors: errors,
        known,
        wrong,
    }
}

/// The change [`init_file`] makes to a `sonde.toml` there is already
/// (`existing`, its text), line by line, the rest of it as it is: with no
/// `[check]`, its `[check]` and `[check.findings]` added at its end; with
/// one, each `[check.findings]` entry the run has less of ([`loose`]) set
/// to the run's count (0: gone, so it fails if it comes back). None where
/// it changes nothing, or the file's findings are not one entry a line.
pub fn init_change(existing: &str, init: &InitFile, loose: &[Gated]) -> Option<String> {
    let lines: Vec<&str> = existing.split('\n').collect();
    let header = |l: &str| l.trim_start().starts_with('[');
    let named = |l: &str, t: &str| {
        l.trim() == t
            || l.trim().starts_with(&format!("{t} "))
            || l.trim().starts_with(&format!("{t}#"))
    };
    if !lines
        .iter()
        .any(|l| named(l, "[check]") || named(l, "[check.findings]"))
    {
        // its [check] onward, as `--init` writes it
        let at = init.text.find("\n[check]\n").map(|i| i + 1)?;
        let mut out = existing.trim_end_matches('\n').to_string();
        out.push_str("\n\n");
        out.push_str(&init.text[at..]);
        return Some(out);
    }
    let start = lines.iter().position(|l| named(l, "[check.findings]"))?;
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let mut changed = false;
    for line in out.iter_mut().skip(start + 1) {
        if header(line) {
            break;
        }
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix('"') else {
            continue;
        };
        // the entry's key, a TOML basic string as `--init` writes it
        let Some(end) = rest.find("\" =").or_else(|| rest.find("\"=")) else {
            continue;
        };
        let Ok(key) = serde_json::from_str::<String>(&format!("\"{}\"", &rest[..end])) else {
            continue;
        };
        if let Some(g) = loose.iter().find(|g| g.identity == key.trim()) {
            let indent = &line[..line.len() - t.len()];
            let quoted = &t[..end + 2];
            // a comment after the count is kept
            let after = t[end + 2..].trim_start_matches([' ', '=']);
            let comment = after
                .find('#')
                .map(|i| format!("   {}", &after[i..]))
                .unwrap_or_default();
            let next = format!("{indent}{quoted} = {}{comment}", g.count);
            if next != *line {
                *line = next;
                changed = true;
            }
        }
    }
    changed.then(|| out.join("\n"))
}

/// A finding the project keeps on purpose, as `check` says it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expected {
    pub identity: String,
    pub text: String,
    /// Why it is kept (`sonde.toml`'s `[check.findings]` reason).
    pub expected: String,
}

/// Why the project keeps finding `o` (`expect`), when it does: an entry of
/// `expect` is its identity, or its kind for every finding of that kind
/// (its identity first). A key in an entry is read as an identity says it
/// (`jobs/{n}/`) by the rules of now ([`crate::profile::IDENTITY_RULES`]),
/// whatever it was named in.
pub fn expected<'a>(
    o: &Observation,
    expect: &'a std::collections::BTreeMap<String, String>,
) -> Option<&'a str> {
    if expect.is_empty() {
        return None;
    }
    let id = crate::profile::finding_identity(o);
    let kind = id.split('|').next().unwrap_or("");
    // an entry made by older rules is read by these; one that names what
    // two findings of a run share names both
    let named = expect
        .iter()
        .find(|(e, _)| entry_names(e, &id) || e.trim() == expected_identity(&id));
    named
        .or_else(|| expect.iter().find(|(e, _)| e.trim() == kind))
        .map(|(_, why)| why.trim())
}

/// Marks each finding the project keeps on purpose with why
/// ([`Observation::expected`]): what `show`, `run` and `check` say of it.
pub fn mark_expected(
    findings: &mut [Observation],
    expect: &std::collections::BTreeMap<String, String>,
) {
    for o in findings {
        o.expected = expected(o, expect).map(String::from);
    }
}

/// The diagnoses whose findings the project keeps on purpose (each marked
/// [`mark_expected`]) after the others, each side in its order: the first
/// diagnosis is the first to act on. Each one's level is made again: a
/// warning kept on purpose is none ([`crate::fixes::level_of`]).
pub fn expected_last(diagnoses: &mut [crate::fixes::Diagnosis], findings: &[Observation]) {
    for d in diagnoses.iter_mut() {
        d.level = crate::fixes::level_of(&d.findings, findings);
    }
    diagnoses.sort_by_key(|d| {
        !d.findings.is_empty()
            && d.findings
                .iter()
                .all(|&i| findings.get(i).is_some_and(|o| o.expected.is_some()))
    });
}

/// Whether an entry of `[check.findings]` or `expect` names the finding of
/// identity `id`: as written, or made by the rules of now
/// ([`expected_identity`]); or, of a finding about its buckets, with a
/// bucket in common ([`crate::profile::same_finding`]: an entry written
/// when its objects were in two buckets names it when they are in one), and
/// rules 5's `"obs.small|/"` (several buckets, none named) the one of its
/// kind.
fn entry_names(entry: &str, id: &str) -> bool {
    let e = entry.trim();
    let by_rules = expected_identity(e);
    e == id
        || by_rules == id
        || crate::profile::same_finding(&by_rules, id)
        || (crate::profile::of_no_bucket(&by_rules)
            && crate::profile::kind_of(&by_rules) == crate::profile::kind_of(id)
            && !id.ends_with('|'))
}

/// An entry of `expect` as an identity: what it is about made
/// [`crate::profile::stable`].
fn expected_identity(e: &str) -> String {
    crate::profile::by_rules(e)
}

/// What is wrong with an entry of `[check.findings]` kept on purpose (a
/// reason, not a count), when something is: its kind is none sonde finds,
/// or the reason is empty.
pub fn expect_error(e: &str, why: &str) -> Option<String> {
    let kind = e.trim().split('|').next().unwrap_or("");
    if crate::profile::FINDING_KINDS.contains(&kind) {
        return why.trim().is_empty().then(|| {
            format!("[check.findings] {e:?} needs its reason, what the team keeps it for (\"{e}\" = \"rewritten by the scheduler\"), or its count")
        });
    }
    Some(format!(
        "[check.findings] {e:?} is not a finding's identity: give one as `sonde show -f json` writes it (\"obs.hot|bucket/key\"), or a kind for all of it ({})",
        crate::profile::FINDING_KINDS.join(", ")
    ))
}

/// A run against a budget, and against a baseline run when there is one.
/// What a program's request cost comes to in a month at the pace it runs:
/// its runs' average cost times how often it ran (runs a day, from the
/// span of `runs`' start times). None with fewer than three runs or less
/// than an hour between the first and the last: no pace to go by.
pub fn monthly_cost(runs: &[RunPoint]) -> Option<(f64, f64)> {
    if runs.len() < 3 {
        return None;
    }
    let at = |r: &RunPoint| chrono::DateTime::parse_from_rfc3339(&r.created).ok();
    let (first, last) = (at(runs.first()?)?, at(runs.last()?)?);
    let days = (last - first).num_seconds() as f64 / 86_400.0;
    if days < 1.0 / 24.0 {
        return None;
    }
    let per_day = (runs.len() - 1) as f64 / days;
    let average = runs.iter().map(|r| r.cost).sum::<f64>() / runs.len() as f64;
    Some((average * per_day * 30.0, per_day))
}

/// What a run may use against its baseline with `tolerance` more (0.1 is
/// 10%): the limits `sonde check` holds a run to, and the app marks a
/// program "past its baseline" by.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BaselineLimits {
    pub requests: f64,
    pub waiting_ms: f64,
    pub cost: f64,
    pub errors: f64,
}

pub const DEFAULT_TOLERANCE: f64 = 0.1;

/// Waiting a run may add to its baseline's whatever the tolerance: a short
/// run on a shared machine (a CI runner) varies by tens of milliseconds, and a
/// budget of 1 ms + 10% failed on that noise alone.
pub const WAITING_SLACK_MS: f64 = 50.0;

/// The most a timing of `base_ms` may be with `tolerance` more (0.1 is
/// 10%) and [`WAITING_SLACK_MS`]: what `check` holds a run's waiting to
/// against its baseline, and writes as `check --init`'s `max-waiting`.
pub fn timing_limit(base_ms: f64, tolerance: f64) -> f64 {
    base_ms * (1.0 + tolerance) + WAITING_SLACK_MS
}

/// The room [`timing_limit`] leaves over `base_ms`: how far one run's
/// timing may be from another's before `check` says it moved. The least a
/// program's noise is taken for by two of its runs, and half of it by more
/// ([`crate::fixloop::spread_ms`]).
pub fn timing_room(base_ms: f64, tolerance: f64) -> f64 {
    base_ms * tolerance + WAITING_SLACK_MS
}

/// The most a timing of `base_ms` may be before `check` fails it against
/// its baseline: past [`timing_limit`] by half its room again
/// ([`crate::fixloop::CLEAR_PAST_BAND`]). Between the two the row passes,
/// `unclear`: a timing of one run is told from noise only clearly past it.
pub fn clear_timing_limit(base_ms: f64, tolerance: f64) -> f64 {
    base_ms + timing_room(base_ms, tolerance) * crate::fixloop::CLEAR_PAST_BAND
}

pub fn baseline_limits(base: &RunPoint, tolerance: f64) -> BaselineLimits {
    let grow = 1.0 + tolerance;
    BaselineLimits {
        // a hair over, so 100 × 1.57 is 157 and not 156.99…
        requests: (base.requests as f64 * grow + 1e-9)
            .floor()
            .max(base.requests as f64),
        // a run this short varies more than its tolerance
        waiting_ms: timing_limit(base.waiting_ms, tolerance),
        // a free baseline (deletes only) still lets a run cost a hundredth of a
        // cent; one that cost anything is held to its percent, however small
        // (the same floor on top was 100% of a run costing 0.0001)
        cost: if base.cost > 0.0 {
            base.cost * grow
        } else {
            0.0001
        },
        errors: base.errors as f64,
    }
}

/// The run is past what its baseline allows (see [`baseline_limits`]).
pub fn past_baseline(run: &RunPoint, base: &RunPoint, tolerance: f64) -> bool {
    let l = baseline_limits(base, tolerance);
    run.requests as f64 > l.requests
        || run.waiting_ms > clear_timing_limit(base.waiting_ms, tolerance)
        || run.cost > l.cost
        || run.errors as f64 > l.errors
}

/// Where a program's runs went past their baseline: the first run of the
/// stretch of runs past it that ends with the newest, and the run before it
/// (the last within), each with its commit when the run recorded one. What
/// to look at between the two commits is what made it worse.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Since {
    /// How many runs ago the first run past the baseline was (0: the newest).
    pub runs_ago: usize,
    pub first_past: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_past_commit: Option<crate::run::GitStamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_within: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_within_commit: Option<crate::run::GitStamp>,
}

/// [`Since`] of `runs` (oldest first, the newest last), against `base`.
/// None when the newest run is within it.
pub fn since(
    runs: &[(RunPoint, Option<crate::run::GitStamp>)],
    base: &RunPoint,
    tolerance: f64,
) -> Option<Since> {
    let past = |r: &RunPoint| r.path != base.path && past_baseline(r, base, tolerance);
    if !past(&runs.last()?.0) {
        return None;
    }
    let mut first = runs.len() - 1;
    while first > 0 && past(&runs[first - 1].0) {
        first -= 1;
    }
    let good = first.checked_sub(1).map(|i| &runs[i]);
    Some(Since {
        runs_ago: runs.len() - 1 - first,
        first_past: runs[first].0.path.clone(),
        first_past_commit: runs[first].1.clone(),
        last_within: good.map(|g| g.0.path.clone()),
        last_within_commit: good.and_then(|g| g.1.clone()),
    })
}

pub fn check(
    run: (&RunPoint, &[Record], &Profile, &[Observation]),
    baseline: Option<(&RunPoint, &[Record], &Profile, &[Observation])>,
    budget: &Budget,
) -> Check {
    let (r, ..) = run;
    let mut v = Vec::new();
    let mut limit = |what, value: f64, limit: f64, against| {
        v.push(Verdict {
            what,
            value,
            limit,
            against,
            base: None,
            ok: value <= limit + 1e-12,
            unclear: false,
        })
    };
    if let Some(n) = budget.max_requests {
        limit("requests", r.requests as f64, n as f64, "budget");
    }
    if let Some(ms) = budget.max_waiting_ms.filter(|_| !budget.untimed) {
        limit("waiting", r.waiting_ms, ms, "budget");
    }
    if let Some(n) = budget.max_errors {
        limit("errors", r.errors as f64, n as f64, "budget");
    }
    if let Some(n) = budget.max_transfer {
        limit("transfer", r.bytes_out as f64, n as f64, "budget");
    }
    let mut findings = Vec::new();
    let mut loose_ones = Vec::new();
    // a demo run's times are not meaningful: a finding made of its times
    // alone is not held either (a slower runner would find it)
    let timed_only: Vec<Observation>;
    let held_findings: &[Observation] = if budget.demo_run {
        timed_only = run
            .3
            .iter()
            .filter(|o| !by_time_alone(o))
            .cloned()
            .collect();
        &timed_only
    } else {
        run.3
    };
    let mut near_ones = Vec::new();
    if let Some(known) = &budget.known {
        findings = gated(held_findings, known);
        near_ones = near_gated(held_findings, known);
        // what is gone is read of every finding: one not held (a demo run's
        // by its times) is still there, and not to be taken out
        loose_ones = loose(run.3, known);
        // nor one of a demo run's times alone said to be tightened: its
        // count is its runner's
        if budget.demo_run {
            loose_ones.retain(|g| crate::profile::kind_of(&g.identity) != "obs.serial");
        }
        limit("findings", findings.len() as f64, 0.0, "budget");
    }
    let mut new_warnings = Vec::new();
    if let Some(b) = baseline {
        let base = b.0;
        if let Some(t) = budget.tolerance {
            let l = baseline_limits(base, t);
            let mut held = |what, value: f64, limit: f64, base: f64| {
                // a timing fails only clearly past its limit
                let fails_past = match what {
                    "waiting" => clear_timing_limit(base, t),
                    _ => limit,
                };
                v.push(Verdict {
                    what,
                    value,
                    limit,
                    against: "baseline",
                    base: Some(base),
                    ok: value <= fails_past + 1e-12,
                    unclear: value > limit + 1e-12 && value <= fails_past + 1e-12,
                })
            };
            held(
                "requests",
                r.requests as f64,
                l.requests,
                base.requests as f64,
            );
            if !budget.untimed {
                held("waiting", r.waiting_ms, l.waiting_ms, base.waiting_ms);
            }
            held("cost", r.cost, l.cost, base.cost);
            held("errors", r.errors as f64, l.errors, base.errors as f64);
        }
        {
            // a warning the baseline did not have as a warning: new, or grown from a note
            let was_warning: Vec<String> =
                b.3.iter()
                    .filter(|o| o.level == "warn")
                    .map(crate::profile::finding_identity)
                    .collect();
            let was_warning: std::collections::HashSet<&str> =
                was_warning.iter().map(String::as_str).collect();
            // (a read written back in two buckets, then in one of them: the same)
            let was_warning = |id: &str| {
                was_warning.contains(id)
                    || was_warning
                        .iter()
                        .any(|w| crate::profile::same_finding(w, id))
            };
            new_warnings = held_findings
                .iter()
                .filter(|o| {
                    o.level == "warn"
                        && !was_warning(&crate::profile::finding_identity(o))
                        && o.expected.is_none()
                        // (one near its threshold of the run's timing: not
                        // told from the baseline's lacking it by chance)
                        && !near(o)
                })
                .map(|o| o.text.clone())
                .collect();
            v.push(Verdict {
                what: "warnings",
                value: new_warnings.len() as f64,
                limit: 0.0,
                against: "baseline",
                base: None,
                ok: new_warnings.is_empty(),
                unclear: false,
            });
        }
    }
    let empty = r.requests == 0;
    Check {
        passed: !empty && v.iter().all(|x| x.ok),
        empty,
        verdicts: v,
        new_warnings,
        findings,
        loose: loose_ones,
        near: near_ones,
        expected: run
            .3
            .iter()
            .filter_map(|o| {
                Some(Expected {
                    identity: crate::profile::finding_identity(o),
                    text: o.text.clone(),
                    expected: o.expected.clone()?,
                })
            })
            .collect(),
    }
}

/// A length of time ([`sonde_fmt::duration`]).
pub fn ms_text(ms: f64) -> String {
    sonde_fmt::duration(ms)
}

/// A cent: a request cost under it is no amount anyone acts on, so a change
/// of one is said by its share alone ([`share_moved`]).
pub const CENT: f64 = 0.01;

/// How much a figure moved, as a share: `-9%`, `under 1%`, `no change`.
pub fn share_moved(a: f64, b: f64) -> String {
    if a == b {
        return "no change".into();
    }
    if a <= 0.0 {
        return "new".into();
    }
    let pct = (b - a) * 100.0 / a;
    if pct.abs() < 0.5 {
        "under 1%".into()
    } else {
        format!("{pct:+.0}%")
    }
}

/// Money to two significant digits under a cent: a run's requests often
/// cost thousandths.
pub fn money_text(v: f64, currency: &str) -> String {
    if !v.is_finite() || v < 0.0 {
        return format!("— {currency}");
    }
    if v > 0.0 && v < 0.01 {
        // two significant digits, after rounding (0.00996 is 0.010, not 0.0100)
        let exp = v.log10().floor() as i32;
        let scale = 10f64.powi(1 - exp);
        let r = (v * scale).round() / scale;
        if r < 1e-6 {
            return format!("<0.000001 {currency}");
        }
        let digits = (1 - r.log10().floor() as i32).max(2) as usize;
        format!("{r:.digits$} {currency}")
    } else {
        format!("{v:.2} {currency}")
    }
}

/// Text the program controls (a finding names its keys), as Markdown that
/// shows it as written: no formatting, no HTML, no table cell break, no
/// @mention.
pub fn md_text(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '#' | '~' | '!' => {
                out.push('\\');
                out.push(c);
            }
            // a word joiner keeps GitHub from reading a mention
            '@' => out.push_str("@\u{2060}"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// A sentence of sonde's own with code spans in it (``program `etl.py` ``), as
/// Markdown: each span kept a span, its text as written (a backslash in a
/// span is shown, not read as an escape), the rest as [`md_text`]. A
/// sentence whose backticks do not pair is all text.
pub fn md_said(t: &str) -> String {
    let parts: Vec<&str> = t.split('`').collect();
    if parts.len().is_multiple_of(2) {
        return md_text(t);
    }
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i % 2 == 0 {
                md_text(p)
            } else {
                format!("`{}`", p.replace(['\n', '\r'], " "))
            }
        })
        .collect()
}

/// A check as a pull request's comment (`sonde check -f markdown`, and the
/// app's preview of it): the verdicts, since which run, what is new, what is
/// expected, and the run's findings with the code that sent their requests.
pub fn check_markdown(
    c: &Check,
    currency: &str,
    since: Option<&str>,
    findings: &[Observation],
) -> String {
    check_markdown_with(c, currency, since, findings, &[])
}

/// What a check found, in a few words: the budget's verdict, the
/// baseline's and the trials', each said as what it is. A run within its
/// budget that is past its baseline is not "over budget", and one that
/// broke under a trial failed whatever its figures.
pub fn check_closing(c: &Check, trials: &[crate::trial::Trial]) -> String {
    use crate::trial::Standing;
    if c.empty {
        return NOTHING_REACHED.into();
    }
    let broke = trials.iter().any(|t| t.standing == Standing::Broke);
    let tried = trials.iter().any(|t| {
        !matches!(
            t.standing,
            Standing::Untested | Standing::Refused | Standing::Unclear
        )
    });
    let of = |against: &str| {
        let mut rows = c
            .verdicts
            .iter()
            .filter(|v| v.against == against)
            .peekable();
        // (none, or whether every one passed)
        rows.peek().is_some().then(|| rows.all(|v| v.ok))
    };
    let held = match (of("budget"), of("baseline")) {
        (None, None) if c.verdicts.is_empty() => None,
        (Some(false), Some(false)) => Some("over budget and over its baseline"),
        (Some(false), _) => Some("over budget"),
        (_, Some(false)) => Some("over its baseline"),
        (None, Some(true)) => Some("within its baseline"),
        (Some(true), Some(true)) => Some("within budget and its baseline"),
        _ => Some("within budget"),
    };
    match (held, broke) {
        (None, true) => "broke under a trial".into(),
        (None, false) if tried => "did not break under its trials".into(),
        (None, false) if !trials.is_empty() => "nothing was tried".into(),
        (None, false) => "nothing checked".into(),
        (Some(held), false) => held.into(),
        (Some(held), true) => format!("{held}, and broke under a trial"),
    }
}

/// The verdict on a run that recorded no request.
pub const NOTHING_REACHED: &str = "nothing reached sonde";

/// [`check_closing`] of a run whose program may have failed (`exit`, not
/// 0): a failed run is said to have failed first, whatever its figures.
pub fn run_closing(c: &Check, trials: &[crate::trial::Trial], exit: Option<i32>) -> String {
    let closing = check_closing(c, trials);
    match exit {
        Some(x) if closing == "nothing checked" => format!("the program failed (exit {x})"),
        Some(x) => format!("the program failed (exit {x}); {closing}"),
        None => closing,
    }
}

/// The closing of a check of a run that would pass but is not whole
/// ([`crate::fixloop::incomplete`]): unclear (`check` exits 5), as its
/// verdict is; what it did not get to would read as within its limits.
pub fn unclear_closing() -> String {
    format!(
        "unclear: the run is {}; record the program again",
        crate::fixloop::INCOMPLETE
    )
}

/// [`check_passed`] of a run whose program may have failed (`exit`, not
/// 0): a run that failed fails its check.
pub fn run_passed(c: &Check, trials: &[crate::trial::Trial], exit: Option<i32>) -> bool {
    exit.is_none() && check_passed(c, trials)
}

/// Whether a check, with the run's trials, passed: a run that reached
/// sonde, every row of the budget and the baseline, and no trial that broke.
pub fn check_passed(c: &Check, trials: &[crate::trial::Trial]) -> bool {
    c.passed
        && !trials
            .iter()
            .any(|t| t.standing == crate::trial::Standing::Broke)
}

/// A Markdown table whose columns line up as text too (a comment is read
/// in a log as often as rendered): every cell as wide as its column,
/// figures to the right (`right`).
fn md_table(head: &[&str], right: &[bool], rows: &[Vec<String>]) -> String {
    let width = |t: &str| t.chars().count();
    let w: Vec<usize> = (0..head.len())
        .map(|i| {
            rows.iter()
                .map(|r| width(&r[i]))
                .chain([width(head[i]), 3])
                .max()
                .unwrap_or(3)
        })
        .collect();
    let line = |cells: &mut dyn Iterator<Item = (usize, String)>| {
        let cells: Vec<String> = cells
            .map(|(i, c)| {
                let pad = " ".repeat(w[i].saturating_sub(width(&c)));
                if right[i] {
                    format!("{pad}{c}")
                } else {
                    format!("{c}{pad}")
                }
            })
            .collect();
        format!("| {} |\n", cells.join(" | "))
    };
    let mut t = line(&mut head.iter().map(|h| h.to_string()).enumerate());
    t.push_str(&line(&mut (0..head.len()).map(|i| {
        (
            i,
            if right[i] {
                format!("{}:", "-".repeat(w[i] - 1))
            } else {
                "-".repeat(w[i])
            },
        )
    })));
    for r in rows {
        t.push_str(&line(&mut r.iter().cloned().enumerate()));
    }
    t
}

/// [`check_markdown`], with the run's trials: their rows, and a heading
/// that says which of the two failed.
pub fn check_markdown_with(
    c: &Check,
    currency: &str,
    since: Option<&str>,
    findings: &[Observation],
    trials: &[crate::trial::Trial],
) -> String {
    check_comment(
        c,
        &Comment {
            currency,
            since,
            findings,
            trials,
            ..Default::default()
        },
    )
}

/// What a pull request's comment says besides the check's rows.
#[derive(Default)]
pub struct Comment<'a> {
    pub currency: &'a str,
    /// Since which run it is past its baseline, as a line.
    pub since: Option<&'a str>,
    /// The run's findings.
    pub findings: &'a [Observation],
    pub trials: &'a [crate::trial::Trial],
    /// The run against its baseline ([`crate::profile::compare_runs`]).
    pub change: Option<&'a crate::profile::RunChange>,
    /// Why there is no baseline, when one was asked for and none was found.
    pub no_baseline: Option<&'a str>,
    /// Where the whole report is (`sonde share`'s page, kept by CI).
    pub report_url: Option<&'a str>,
    /// The program's exit status, when it is not 0, and why when the
    /// policy refused a request ([`RunPoint::refused`]).
    pub failed: Option<(i32, Option<&'a str>)>,
    /// The run's figures, and its baseline's: what it went through to
    /// pass (retries, throttled requests) is said from them.
    pub points: Option<(&'a RunPoint, Option<&'a RunPoint>)>,
    /// The command that records the program again with its verdict
    /// (`sonde run --verdict … -- CMD`), its secrets hidden: said with the
    /// fixes, folded.
    pub verify: Option<&'a str>,
    /// The run did not end whole ([`crate::fixloop::incomplete`]): one that
    /// would pass is unclear ([`unclear_closing`]), and its figures, cut
    /// short, are not said against its baseline's.
    pub incomplete: bool,
}

/// What a run went through to pass, in a line, when it went through any or
/// its baseline did: `retried 3 → 15 times, throttled 0 → 12 (503
/// SlowDown, 429)`. None when neither retried nor was throttled.
pub fn retried_line(run: &RunPoint, base: Option<&RunPoint>) -> Option<String> {
    let any = |p: &RunPoint| p.retries > 0 || p.throttled > 0;
    if !any(run) && !base.is_some_and(any) {
        return None;
    }
    let pair = |a: Option<u64>, b: u64| match a {
        Some(a) if a != b => format!("{a} → {b}"),
        _ => b.to_string(),
    };
    Some(format!(
        "retried {} time{}, throttled {} (503 SlowDown, 429)",
        pair(base.map(|p| p.retries), run.retries),
        if run.retries == 1 { "" } else { "s" },
        pair(base.map(|p| p.throttled as u64), run.throttled as u64),
    ))
}

/// What the run read from the store against its baseline, when it moved by
/// more than a tenth and a MiB: `read 12.0 MiB → 48.0 MiB from the store`.
/// Said, not held: a change that reads whole objects instead of ranges
/// shows, and `max-transfer` is the budget that fails a run for it.
pub fn bytes_line(run: &RunPoint, base: Option<&RunPoint>) -> Option<String> {
    let base = base?;
    let (a, b) = (base.bytes_out, run.bytes_out);
    let moved = a.abs_diff(b);
    (moved > (1 << 20) && moved as f64 > a as f64 / 10.0).then(|| {
        format!(
            "read {} → {} from the store",
            sonde_fmt::bytes(a),
            sonde_fmt::bytes(b)
        )
    })
}

/// A finding the project's `[check.findings]` does not know, or knows with
/// less of it, as a comment's line: which, and what to do (as CI's
/// annotation on its line says it). `place` is where its requests came from.
fn gated_md(g: &Gated, place: &str) -> String {
    let what = match g.known {
        Some(n) => format!("grew {n} → {}", g.count),
        None => "new".into(),
    };
    // the entry as TOML reads it (a JSON string is a TOML basic string); in a
    // code span only when no backtick would end it early
    let entry = format!(
        "{} = {}",
        serde_json::to_string(&g.identity).unwrap_or_default(),
        g.count
    );
    let entry = if entry.contains('`') {
        md_text(&entry)
    } else {
        format!("`{entry}`")
    };
    format!(
        "{what}: {}{place}. Fix it (`sonde show` has the change and the line), or, kept on purpose, give it its count or its reason in `[check.findings]` ({entry})",
        md_text(&g.text)
    )
}

/// Waiting moves this much from one identical run to the next: a change
/// smaller than this and [`WAITING_SLACK_MS`] is not said as one.
const WAITING_NOISE: f64 = 0.1;

/// Whether waiting moved by more than a run's own noise.
pub fn waiting_moved(a: f64, b: f64) -> bool {
    (b - a).abs() >= WAITING_SLACK_MS && (b - a).abs() >= a * WAITING_NOISE
}

/// A figure before and after: `52 → 86 (+65%)`.
fn moved(a: f64, b: f64, text: &dyn Fn(f64) -> String) -> String {
    let pct = if a > 0.0 {
        format!(" ({:+.0}%)", (b - a) * 100.0 / a)
    } else {
        String::new()
    };
    format!("{} → {}{pct}", text(a), text(b))
}

/// A check as a pull request's comment: the verdict first; the rows that
/// failed, never those that passed; against a baseline only what changed
/// (the figures, the kinds of request, the findings new and gone, new first);
/// the trials that did not survive; one link to the report.
pub fn check_comment(c: &Check, m: &Comment) -> String {
    let currency = m.currency;
    let shown = |what: &str, v: f64| match what {
        "waiting" | "p95" => ms_text(v),
        "cost" => money_text(v, currency),
        "transfer" => crate::episode::human_bytes(v as u64),
        _ => format!("{v:.0}"),
    };
    let exit = m.failed.map(|(x, _)| x);
    let mut md = match run_passed(c, m.trials, exit) {
        // (as every format closes it: `check` exits 5)
        true if m.incomplete => format!("### sonde: {} ⚠️\n", unclear_closing()),
        true => format!("### sonde: {} ✅\n", run_closing(c, m.trials, exit)),
        false => format!("### sonde: {} ❌\n", run_closing(c, m.trials, exit)),
    };
    // the whole report, one press from the head
    if let Some(url) = m.report_url {
        // a link as given, its parentheses kept from ending it
        md.push_str(&format!(
            "\n[The report]({}): the run and what changed, on one page\n",
            url.replace('(', "%28")
                .replace(')', "%29")
                .replace(' ', "%20")
        ));
    }
    if let Some((code, why)) = m.failed {
        md.push_str(&format!("\n> ❌ **The program failed** (exit {code})"));
        match why {
            Some(w) => md.push_str(&format!(": {}\n", md_said(w))),
            None => md.push('\n'),
        }
    }
    if m.incomplete {
        md.push_str(
            "\n> ⚠️ **The run is incomplete**: its figures stop where it was cut short, and are not compared with the baseline's\n",
        );
    }
    if let Some(t) = m.since {
        md.push_str(&format!("\n{}\n", md_said(t)));
    }
    if let Some(why) = m.no_baseline {
        md.push_str(&format!(
            "\n> ⚠️ {}: nothing was compared\n",
            // what is missing, not how to set one on this machine
            md_said(why.split(": ").next().unwrap_or(why))
        ));
    }
    // a baseline's rows are said as what changed, below
    let said_below = |v: &Verdict| m.change.is_some() && !m.incomplete && v.against == "baseline";
    let failed: Vec<Vec<String>> = rows_said(&c.verdicts)
        .iter()
        .filter(|v| !v.ok && !said_below(v))
        .map(|v| {
            vec![
                format!("**over** {}", v.over().unwrap_or_default()),
                v.label().to_string(),
                shown(v.what, v.value),
                format!("≤ {}", shown(v.what, v.limit)),
                v.against.to_string(),
            ]
        })
        .collect();
    if !failed.is_empty() {
        md.push('\n');
        md.push_str(&md_table(
            &["", "", "run", "limit", "from"],
            &[false, false, true, true, false],
            &failed,
        ));
    }
    let kept = |text: &str| c.expected.iter().any(|e| e.text == text);
    // listed under "Findings past `[check.findings]`" (each finding once,
    // where it is said most)
    let gated = |text: &str| c.findings.iter().any(|g| g.text == text);
    // where a finding's requests came from, and its engine's setting to change
    let place = |text: &str| {
        let f = m.findings.iter().find(|f| f.text == text);
        let mut out = f
            .and_then(|f| f.callers.first())
            .map(|c| {
                format!(
                    " — `{}`",
                    c.place.replace('`', "'").replace(['\n', '\r'], " ")
                )
            })
            .unwrap_or_default();
        if let Some(s) = f
            .and_then(|f| crate::fixes::for_sdk(&f.fixes, f.sdk.as_deref()))
            .and_then(|x| x.setting.as_ref())
        {
            out.push_str(&format!(
                " — set `{}`",
                s.line().replace('`', "'").replace(['\n', '\r'], " ")
            ));
        }
        out
    };
    // each finding past what sonde.toml knows: which, where, what to do
    if !c.findings.is_empty() {
        md.push_str("\n**Findings past `[check.findings]`**\n\n");
        for g in &c.findings {
            md.push_str(&format!("- {}\n", gated_md(g, &place(&g.text))));
        }
    }
    // what a run went through to pass: retries and throttles, against its baseline
    if let Some(line) = m.points.and_then(|(run, base)| retried_line(run, base)) {
        md.push_str(&format!("\n{}\n", md_text(&line)));
    }
    // what it read, against its baseline: said, not held (not of a run cut short)
    if let Some(line) = m
        .points
        .filter(|_| !m.incomplete)
        .and_then(|(run, base)| bytes_line(run, base))
    {
        md.push_str(&format!("\n{}\n", md_text(&line)));
    }
    if let Some(ch) = m.change {
        // a run cut short: its figures are what it did not get to, no
        // change (said under the head)
        if !m.incomplete {
            let row = |what: &str| {
                c.verdicts
                    .iter()
                    .find(|v| v.what == what && v.against == "baseline")
            };
            let mut figures = Vec::new();
            for (what, a, b) in [
                ("requests", ch.requests.0 as f64, ch.requests.1 as f64),
                ("waiting", ch.waiting_ms.0, ch.waiting_ms.1),
                ("cost", ch.cost.0, ch.cost.1),
                // the requests given up on, as the row holds them (D-386): not
                // every failed attempt, which a retried 503 is too
                match m.points {
                    Some((run, Some(base))) => ("errors", base.errors as f64, run.errors as f64),
                    _ => ("errors", ch.errors.0 as f64, ch.errors.1 as f64),
                },
            ] {
                let past = row(what).is_some_and(|v| !v.ok);
                let changed = if what == "waiting" {
                    waiting_moved(a, b)
                } else {
                    shown(what, a) != shown(what, b)
                };
                if !past && !changed {
                    continue;
                }
                let text = format!("{what} {}", moved(a, b, &|v| shown(what, v)));
                figures.push(match row(what).filter(|_| past) {
                    Some(v) => format!("**{text}**, past the {} it may use", shown(what, v.limit)),
                    None => text,
                });
            }
            md.push_str("\n**Against the baseline**");
            if figures.is_empty() {
                md.push_str(": the same requests, waiting, cost and errors\n");
            } else {
                md.push_str("\n\n");
                for f in &figures {
                    md.push_str(&format!("- {f}\n"));
                }
            }
            // a newer SDK, or one that sends another checksum: a store's
            // refusal waiting, with the setting that sends none unasked
            if let Some(d) = &ch.sdk_changed {
                md.push_str(&format!("\n{}", md_text(&d.said)));
                if let Some(fix) = &d.fix {
                    md.push_str(&format!("; should the store refuse it: `{fix}`"));
                }
                md.push('\n');
            }
            let kinds: Vec<Vec<String>> = ch
                .groups
                .iter()
                .filter(|g| {
                    g.requests.0 != g.requests.1 || waiting_moved(g.waiting_ms.0, g.waiting_ms.1)
                })
                .take(8)
                .map(|g| {
                    vec![
                        md_text(&if g.missed {
                            format!("{} (not found)", g.kind)
                        } else {
                            g.kind.clone()
                        }),
                        format!("{} → {}", g.requests.0, g.requests.1),
                        format!("{} → {}", ms_text(g.waiting_ms.0), ms_text(g.waiting_ms.1)),
                    ]
                })
                .collect();
            if !kinds.is_empty() {
                md.push('\n');
                md.push_str(&md_table(
                    &["kind", "requests", "waiting"],
                    &[false, true, true],
                    &kinds,
                ));
            }
        }
        // new first: what this change brought, as `show --since` says it
        // (one kept on purpose is said under Expected, with why)
        let new: Vec<&str> = ch
            .appeared
            .iter()
            .map(|f| f.text.as_str())
            .filter(|t| !kept(t) && !gated(t))
            .collect();
        if !new.is_empty() {
            md.push_str("\n**New findings**\n\n");
            for t in &new {
                md.push_str(&format!("- {}{}\n", md_text(t), place(t)));
            }
        }
        // one the baseline had as a note, a warning now
        let grown: Vec<&String> = c
            .new_warnings
            .iter()
            .filter(|w| !new.contains(&w.as_str()) && !gated(w))
            .collect();
        if !grown.is_empty() {
            md.push_str("\n**Warnings now**\n\n");
            for t in grown {
                md.push_str(&format!("- {}{}\n", md_text(t), place(t)));
            }
        }
        // (what a run cut short did not get to is not gone)
        if !ch.resolved.is_empty() && !m.incomplete {
            md.push_str("\n**Gone**\n\n");
            for f in &ch.resolved {
                md.push_str(&format!("- {}\n", md_text(&f.text)));
            }
        }
    } else if c.new_warnings.iter().any(|w| !gated(w)) {
        md.push_str("\n**New since the baseline**\n\n");
        for w in c.new_warnings.iter().filter(|w| !gated(w)) {
            md.push_str(&format!("- {}{}\n", md_text(w), place(w)));
        }
    }
    // the trials that did not survive; the rest counted
    use crate::trial::Standing;
    let rows: Vec<Vec<String>> = m
        .trials
        .iter()
        .filter(|t| matches!(t.standing, Standing::Broke | Standing::Degraded))
        .map(|t| {
            vec![
                match t.standing {
                    Standing::Broke => "**broke**".to_string(),
                    s => s.label().to_string(),
                },
                md_text(&t.asked()),
                md_text(&t.line()),
            ]
        })
        .collect();
    if !rows.is_empty() {
        md.push('\n');
        md.push_str(&md_table(&["", "under", ""], &[false, false, false], &rows));
    }
    let survived = m
        .trials
        .iter()
        .filter(|t| t.standing == Standing::Survived)
        .count();
    if survived > 0 {
        md.push_str(&format!(
            "\n{survived} scenario{} survived\n",
            if survived == 1 { "" } else { "s" }
        ));
    }
    // fixed: what sonde.toml may be held to now
    if let Some(t) = loose_line(&c.loose) {
        md.push_str(&format!("\n{}\n", md_text(&t)));
    }
    // better than its baseline: its budget, held closer
    if let Some(line) = m
        .points
        .filter(|_| !m.incomplete)
        .and_then(|(run, base)| ratchet_line(c, run, base?))
    {
        md.push_str(&format!("\n{line}\n"));
    }
    // what the change brought, each with its fix, and how to see it work
    let mut acted: Vec<&str> = c.findings.iter().map(|g| g.text.as_str()).collect();
    if let Some(ch) = m.change {
        acted.extend(ch.appeared.iter().map(|f| f.text.as_str()));
    }
    acted.extend(c.new_warnings.iter().map(String::as_str));
    let mut seen = std::collections::HashSet::new();
    acted.retain(|t| !kept(t) && seen.insert(*t));
    md.push_str(&fixes_md(&acted, m.findings, m.verify));
    // kept on purpose: each with why, for a reviewer and an agent to leave
    if !c.expected.is_empty() {
        md.push_str("\n**Expected** (sonde.toml)\n\n");
        for e in &c.expected {
            md.push_str(&format!(
                "- {}{} — expected: {}\n",
                md_text(&e.text),
                place(&e.text),
                md_said(&e.expected)
            ));
        }
    }
    // without a baseline, what the run has: its first findings
    let findings: Vec<_> = m
        .findings
        .iter()
        .filter(|f| !kept(&f.text))
        .take(5)
        .collect();
    if m.change.is_none() && !findings.is_empty() {
        md.push_str("\n<details><summary>Findings</summary>\n\n");
        for f in findings {
            md.push_str(&format!("- {}{}\n", md_text(&f.text), place(&f.text)));
        }
        md.push_str("\n</details>\n");
    }
    md
}

/// What a pull request acts on, folded: each finding it brought (new, grown
/// past `[check.findings]`, a warning now), at most three, with the line
/// that sent it and the fix for the program's SDK (its engine's setting
/// first); then the command that records it again and exits with the
/// verdict. Nothing when it brought none.
fn fixes_md(acted: &[&str], findings: &[Observation], verify: Option<&str>) -> String {
    let mut items = String::new();
    for text in acted.iter().take(3) {
        let Some(o) = findings.iter().find(|f| f.text == *text) else {
            continue;
        };
        let Some(fix) = crate::fixes::for_sdk(&o.fixes, o.sdk.as_deref())
            .or_else(|| o.fixes.iter().find(|f| f.setting.is_some()))
        else {
            continue;
        };
        items.push_str(&format!("- {}", md_text(text)));
        if let Some(c) = o.callers.first() {
            items.push_str(&format!(
                " — `{}`",
                c.place.replace('`', "'").replace(['\n', '\r'], " ")
            ));
        }
        let lang = match fix.sdk {
            "config" => "",
            "rust-aws" => "rust",
            crate::fixes::ASYNCIO => "python",
            l => l,
        };
        // a fence its code cannot close
        let fence = if fix.code.contains("```") {
            "````"
        } else {
            "```"
        };
        items.push_str(&format!(
            "\n\n  {fence}{lang}\n{}\n  {fence}\n\n",
            fix.code
                .lines()
                .map(|l| format!("  {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    if items.is_empty() {
        return String::new();
    }
    let mut md =
        format!("\n<details><summary>The fix, and how to see it work</summary>\n\n{items}");
    if let Some(v) = verify {
        let fence = if v.contains("```") { "````" } else { "```" };
        md.push_str(&format!(
            "Then record it again{}:\n\n{fence}sh\n{}\n{fence}\n",
            if v.contains("--verdict") {
                " (its exit code says the [verdict](https://github.com/hxddh/sonde/blob/main/docs/cli.md#the-verdict) against the run before)"
            } else {
                ""
            },
            v.replace(['\n', '\r'], " ")
        ));
    }
    md.push_str("\n</details>\n");
    md
}

/// The budget a run that did better than its baseline may be held to now:
/// each of its budget's `max-requests` and `max-errors` its figures are
/// under with room (a tenth, as `check --init` gives), when it sent fewer
/// or failed less than the baseline. A line, or none.
fn ratchet_line(c: &Check, run: &RunPoint, base: &RunPoint) -> Option<String> {
    let mut tighter = Vec::new();
    for v in c.verdicts.iter().filter(|v| v.against == "budget" && v.ok) {
        let (key, now, was, to) = match v.what {
            "requests" => (
                "max-requests",
                run.requests as f64,
                base.requests as f64,
                (run.requests as f64 * 1.1).ceil(),
            ),
            "errors" => (
                "max-errors",
                run.errors as f64,
                base.errors as f64,
                run.errors as f64,
            ),
            _ => continue,
        };
        if now < was && to < v.limit {
            tighter.push(format!("`{key} = {to:.0}` (now {:.0})", v.limit));
        }
    }
    (!tighter.is_empty()).then(|| {
        format!(
            "**Tighten the budget**: this run did better than its baseline; sonde.toml may hold the next ones to {}",
            tighter.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::episode::{episodes, observations};
    use crate::profile::{RequestPrices, profile};
    use chrono::DateTime;

    /// A table's row as its cells, whatever they are padded to.
    fn squeezed(md: &str) -> String {
        let mut out = String::new();
        for w in md.split(' ').filter(|w| !w.is_empty()) {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(w);
        }
        out
    }

    #[test]
    fn a_programs_baseline_is_kept_in_the_folders_index() {
        let dir = tempfile::tempdir().unwrap();
        assert!(baselines(dir.path()).is_empty(), "none set");
        set_baseline(dir.path(), "etl", Some("a.sonde")).unwrap();
        assert_eq!(baselines(dir.path())["etl"], "a.sonde");
        set_baseline(dir.path(), "etl", None).unwrap();
        assert!(baselines(dir.path()).is_empty());
    }

    fn rec(id: u64, key: &str) -> Record {
        Record {
            id,
            time: DateTime::from_timestamp_millis(1_700_000_000_000 + id as i64 * 10).unwrap(),
            method: "GET".into(),
            kind: "GetObject".into(),
            bucket: Some("b".into()),
            key: Some(key.into()),
            status: Some(200),
            latency_ms: 4.0,
            ..Default::default()
        }
    }

    fn point(rs: &[Record]) -> (RunPoint, Profile, Vec<Observation>) {
        let p = profile(rs, &RequestPrices::default());
        let o = observations(rs, &episodes(rs));
        (run_point("x", "", rs, &p, &o), p, o)
    }

    /// 35.0: History's sonde.toml, written as `check --init` writes it:
    /// an existing file without `[check]` gets one at its end; with one,
    /// its findings the run has less of are tightened, the rest kept.
    #[test]
    fn init_change_adds_a_check_or_tightens_its_findings() {
        let init = InitFile {
            text: "# head\n[program]\nname = \"etl\"\n\n[check]\nmax-requests = 11\n\n[check.findings]\n\"obs.hot|b/k\" = 3\n".into(),
            max_requests: 11,
            max_errors: 0,
            known: Default::default(),
            wrong: vec![],
        };
        let added = init_change("[record]\npolicy = \"allow\"\n", &init, &[]).unwrap();
        assert_eq!(
            added,
            "[record]\npolicy = \"allow\"\n\n[check]\nmax-requests = 11\n\n[check.findings]\n\"obs.hot|b/k\" = 3\n"
        );
        let file = "[check]\nmax-requests = 20\n\n[check.findings]\n\"obs.hot|b/k\" = 12   # the cache\n\"obs.listed|b/\" = 4\n\n[record]\n";
        let fewer = Gated {
            identity: "obs.hot|b/k".into(),
            text: String::new(),
            count: 1,
            known: Some(12),
        };
        let tightened = init_change(file, &init, &[fewer]).unwrap();
        assert_eq!(
            tightened,
            "[check]\nmax-requests = 20\n\n[check.findings]\n\"obs.hot|b/k\" = 1   # the cache\n\"obs.listed|b/\" = 4\n\n[record]\n"
        );
        // nothing less: no change
        assert_eq!(init_change(file, &init, &[]), None);
    }

    /// 29.0's eval: a fixed finding left `[check.findings]` as loose as it
    /// was, and a count of throttled requests, which moves run to run, failed
    /// the check by one more. Gone or fewer is said, to tighten; throttling
    /// grows past a fifth more, as requests one after another.
    #[test]
    fn known_findings_gone_are_said_and_throttling_counts_with_room() {
        let hot = |n: u64| -> Vec<Record> { (1..=n).map(|i| rec(i, "hot")).collect() };
        let known = |k: &[(&str, usize)]| -> std::collections::BTreeMap<String, usize> {
            k.iter().map(|(k, n)| (k.to_string(), *n)).collect()
        };
        let (_, _, ob) = point(&hot(11));
        let fewer = loose(&ob, &known(&[("obs.hot|b/hot", 12)]));
        assert_eq!((fewer[0].count, fewer[0].known), (11, Some(12)));
        let (_, _, none) = point(&hot(3));
        let gone = loose(&none, &known(&[("obs.hot|b/hot", 12), ("obs.rmw|b", 4)]));
        assert_eq!(gone.len(), 2);
        assert_eq!(
            loose_line(&gone).as_deref(),
            Some(
                "2 known findings are gone or fewer: tighten [check.findings] (remove \"obs.hot|b/hot\", remove \"obs.rmw|b\")"
            )
        );
        // a finding gone reads as its program kept it (32.0's eval: `""`)
        let mut gone = gone;
        let mut kept = std::collections::BTreeMap::new();
        kept.insert(
            "obs.hot|b/hot".to_string(),
            crate::fixloop::Tracked {
                kind: "obs.hot".into(),
                text: "b/hot was read 12 times".into(),
                state: crate::fixloop::State::Fixed,
                since: "run-2.sonde".into(),
                predicted: Default::default(),
                saved_requests: None,
            },
        );
        kept_texts(&mut gone, &kept);
        assert_eq!(gone[0].text, "b/hot was read 12 times");
        assert_eq!(gone[1].text, "");
        assert!(loose(&ob, &known(&[("obs.hot|b/hot", 11)])).is_empty());
        // a throttling of 110 known at 100: within a fifth, as much
        let throttled = |n: usize| {
            let mut o = ob[0].clone();
            o.phrases = vec![crate::phrase::p(
                "obs.throttled",
                &[("prefix", "b/t/".into()), ("n", n.to_string())],
            )];
            o.identity = "obs.throttled|b/t/".into();
            o.kind = "obs.throttled".into();
            o
        };
        let k = known(&[("obs.throttled|b/t/", 100)]);
        assert!(gated(&[throttled(110)], &k).is_empty());
        assert_eq!(gated(&[throttled(130)], &k).len(), 1);
        assert!(loose(&[throttled(90)], &k).is_empty());
    }

    /// 33.0: a key known at 10,000 reads and read 10,003 times failed the
    /// check as grown. Known counts are held as the fix loop judges them:
    /// to the unit under a hundred, within a hundredth from there.
    #[test]
    fn a_known_count_a_few_off_among_thousands_neither_fails_nor_is_loose() {
        // (the hot key alone: so many reads one after another are a finding too)
        let run = |n: u64| -> Vec<Observation> {
            let (_, _, mut ob) = point(&(1..=n).map(|i| rec(i, "hot")).collect::<Vec<_>>());
            ob.retain(|o| o.kind == "obs.hot");
            ob
        };
        let k = |n: usize| std::collections::BTreeMap::from([("obs.hot|b/hot".to_string(), n)]);
        assert!(gated(&run(10_003), &k(10_000)).is_empty());
        assert!(loose(&run(9_950), &k(10_000)).is_empty());
        assert_eq!(gated(&run(10_101), &k(10_000))[0].known, Some(10_000));
        assert_eq!(loose(&run(9_899), &k(10_000))[0].count, 9_899);
        // a small count, to the unit
        assert_eq!(gated(&run(13), &k(12)).len(), 1);
        assert_eq!(loose(&run(12), &k(13)).len(), 1);
        assert!(gated(&run(12), &k(12)).is_empty() && loose(&run(12), &k(12)).is_empty());
    }

    /// Against the baseline, "errors" is the requests given up on, as the
    /// row that holds them: three 503s each retried until they succeeded are
    /// no "errors 0 → 3" beside a row that says 0 (34.3 read every attempt).
    #[test]
    fn errors_against_the_baseline_are_the_ones_given_up_on() {
        let base: Vec<Record> = (1..=10).map(|i| rec(i, &format!("k{i}"))).collect();
        let mut after = base.clone();
        for (n, k) in ["k1", "k2", "k3"].into_iter().enumerate() {
            let mut failed = rec(100 + n as u64, k);
            failed.status = Some(503);
            failed.time = base[0].time - chrono::Duration::milliseconds(50 - n as i64 * 10);
            after.push(failed);
        }
        let ((pb, prb, ob), (pa, pra, oa)) = (point(&base), point(&after));
        assert_eq!((pb.errors, pa.errors), (0, 0), "retried, not given up on");
        assert_eq!(pa.retries, 3);
        let c = check(
            (&pa, &after, &pra, &oa),
            Some((&pb, &base, &prb, &ob)),
            &Budget {
                tolerance: Some(0.1),
                ..Default::default()
            },
        );
        let ch = crate::profile::compare_runs(
            &crate::profile::Run::of(&base, prb.clone(), ob.to_vec()),
            &crate::profile::Run::of(&after, pra.clone(), oa.to_vec()),
        );
        let md = check_comment(
            &c,
            &Comment {
                currency: "USD",
                findings: &oa,
                change: Some(&ch),
                points: Some((&pa, Some(&pb))),
                verify: None,
                ..Default::default()
            },
        );
        assert!(!md.contains("errors 0 → 3"), "{md}");
        assert!(md.contains("retried 0 → 3 times"), "{md}");
    }

    /// 29.0's eval: `check --init` wrote a read written back
    /// (`"obs.rmw|lake" = 30`) as known: a lost write passed every check.
    #[test]
    fn a_fault_is_never_written_as_known() {
        let (_, _, ob) = point(&(1..=12).map(|i| rec(i, "hot")).collect::<Vec<_>>());
        let mut rmw = ob[0].clone();
        rmw.identity = "obs.rmw|lake".into();
        let (known, wrong) = known_of(&[ob[0].clone(), rmw]);
        assert_eq!(known.keys().collect::<Vec<_>>(), ["obs.hot|b/hot"]);
        assert_eq!(wrong[0].0, "obs.rmw|lake");
        // a log's: whether the write was conditional it does not say (a
        // note), so it is counted, never a check that can only fail
        let mut noted = ob[0].clone();
        noted.identity = "obs.rmw|lake".into();
        noted.phrases = vec![crate::phrase::p("obs.rmw.log", &[])];
        let (known, wrong) = known_of(&[noted]);
        assert_eq!(known.keys().collect::<Vec<_>>(), ["obs.rmw|lake"]);
        assert!(wrong.is_empty());
    }

    /// 28.0's `check` held a run to figures alone. `[check.findings]` holds
    /// it to the findings it knows: another, or more of one by its count,
    /// fails; requests one after another only past a fifth more.
    #[test]
    fn a_finding_not_known_or_grown_fails_the_check() {
        let hot = |n: u64| -> Vec<Record> { (1..=n).map(|i| rec(i, "hot")).collect() };
        let held = |rs: &[Record], known: &[(&str, usize)]| {
            let (pt, pr, ob) = point(rs);
            check(
                (&pt, rs, &pr, &ob),
                None,
                &Budget {
                    known: Some(known.iter().map(|(k, n)| (k.to_string(), *n)).collect()),
                    ..Default::default()
                },
            )
        };
        let c = held(&hot(12), &[("obs.hot|b/hot", 12)]);
        assert!(c.passed && c.findings.is_empty(), "{c:#?}");
        assert_eq!(c.verdicts[0].what, "findings");
        // fewer is no failure
        assert!(held(&hot(11), &[("obs.hot|b/hot", 12)]).passed);
        let grown = held(&hot(13), &[("obs.hot|b/hot", 12)]);
        assert!(!grown.passed);
        assert_eq!(
            (grown.findings[0].count, grown.findings[0].known),
            (13, Some(12))
        );
        let new = held(&hot(12), &[]);
        assert!(!new.passed);
        assert_eq!(new.findings[0].identity, "obs.hot|b/hot");
        assert_eq!(new.findings[0].known, None);
        // one of time alone: its count moves with its timing
        let serial: Vec<Record> = (1..=40u64)
            .map(|i| Record {
                time: DateTime::from_timestamp_millis(1_700_000_000_000 + i as i64 * 11).unwrap(),
                latency_ms: 10.0,
                ..rec(i, &format!("k{i}"))
            })
            .collect();
        let (_, _, ob) = point(&serial);
        let s = ob
            .iter()
            .find(|o| o.kind == "obs.serial")
            .expect("one after another");
        let n = crate::fixloop::count_of(s);
        let id = s.identity.as_str();
        assert!(held(&serial, &[(id, n * 9 / 10)]).passed);
        assert!(!held(&serial, &[(id, n * 3 / 4)]).passed);
    }

    /// `max-errors` counts the requests that failed after their retries:
    /// one 503 retried into a 200 against real S3 fails no budget.
    #[test]
    fn an_error_is_a_request_that_failed_after_its_retries() {
        let at = |id: u64, ms: i64, key: &str, status: u16| {
            let mut r = rec(id, key);
            r.time += chrono::Duration::milliseconds(ms);
            r.status = Some(status);
            r
        };
        let errors = |rs: &[Record]| {
            let mut f = RunFigures::new(RequestPrices::default());
            rs.iter().for_each(|r| f.add(r));
            let p = point(rs).0;
            assert_eq!(f.point().errors, p.errors, "kept as they arrive, the same");
            p.errors
        };
        let mut rs: Vec<Record> = (0..20).map(|i| at(i, i as i64 * 100, "k", 200)).collect();
        assert_eq!(errors(&rs), 0);
        // a 503, sent again 50 ms later and answered
        rs.push(at(30, 2500, "hot", 503));
        rs.push(at(31, 2560, "hot", 200));
        assert_eq!(errors(&rs), 0);
        let c = check(
            (&point(&rs).0, &rs, &point(&rs).1, &point(&rs).2),
            None,
            &Budget {
                max_errors: Some(0),
                ..Default::default()
            },
        );
        assert!(c.passed, "{c:#?}");
        // retried twice and failed again: one request lost, not three
        rs.push(at(40, 4000, "lost", 503));
        rs.push(at(41, 4100, "lost", 503));
        rs.push(at(42, 4300, "lost", 503));
        assert_eq!(errors(&rs), 1);
        // a 403 is not sent again: it failed
        rs.push(at(50, 5000, "secret", 403));
        assert_eq!(errors(&rs), 2);
        // a miss is no failure
        rs.push(at(60, 6000, "none", 404));
        assert_eq!(errors(&rs), 2);
    }

    #[test]
    fn figures_kept_as_requests_arrive_are_those_of_the_records() {
        let mut rs = Vec::new();
        for i in 0..200u64 {
            let mut r = rec(i, &format!("k{}", i % 7));
            // overlapping, touching and apart; some slow, some with no time
            r.latency_ms = match i % 5 {
                0 => 0.0,
                1 => 37.5,
                2 => 10.0,
                _ => 4.0 + i as f64 / 10.0,
            };
            match i % 11 {
                0 => r.status = Some(503),
                1 => r.status = Some(404),
                2 => r.status = None,
                3 => (r.method, r.kind) = ("PUT".into(), "PutObject".into()),
                4 => r.kind = "ListObjectsV2".into(),
                5 => r.method = "DELETE".into(),
                _ => {}
            }
            if i > 150 {
                // a pause, then a late burst
                r.time += chrono::Duration::seconds(30);
            }
            rs.push(r);
        }
        // arrival is by end, not by start
        rs.sort_by_key(|r| r.time.timestamp_micros() + r.latency_us());
        let prices = RequestPrices {
            per_1000_lists: Some(0.004),
            ..Default::default()
        };
        let mut f = RunFigures::new(prices.clone());
        rs.iter().for_each(|r| f.add(r));
        let p = profile(&rs, &prices);
        let want = run_point("", "", &rs, &p, &[]);
        assert_eq!(f.point(), want);
        assert!(want.errors > 0 && want.cost > 0.0 && want.p95_ms > 10.0);
        assert!(want.waiting_ms < want.wall_ms);
        assert_eq!(RunFigures::new(prices.clone()).point().requests, 0);
        assert_eq!(
            RunFigures::new(prices.clone()).point(),
            run_point("", "", &[], &profile(&[], &prices), &[])
        );
    }

    #[test]
    fn a_month_at_the_pace_a_program_runs() {
        let pt = |h: u32, cost: f64| RunPoint {
            path: String::new(),
            created: format!("2026-11-01T{h:02}:00:00Z"),
            requests: 1,
            waiting_ms: 1.0,
            wall_ms: 1.0,
            cost,
            currency: "USD".into(),
            bytes_out: 0,
            errors: 0,
            retries: 0,
            throttled: 0,
            warnings: 0,
            findings: 0,
            p95_ms: 0.0,
            ..Default::default()
        };
        // every hour, a cent a run: 24 runs a day, $7.20 a month
        let (month, per_day) = monthly_cost(&[pt(0, 0.01), pt(1, 0.01), pt(2, 0.01)]).unwrap();
        assert!((per_day - 24.0).abs() < 1e-9);
        assert!((month - 7.2).abs() < 1e-9);
        assert_eq!(monthly_cost(&[pt(0, 0.01), pt(1, 0.01)]), None);
    }

    #[test]
    fn the_run_where_a_program_went_past_its_baseline() {
        let pt = |path: &str, requests: usize| RunPoint {
            path: path.into(),
            created: String::new(),
            requests,
            waiting_ms: 10.0,
            wall_ms: 10.0,
            cost: 0.0,
            currency: "USD".into(),
            bytes_out: 0,
            errors: 0,
            retries: 0,
            throttled: 0,
            warnings: 0,
            findings: 0,
            p95_ms: 0.0,
            ..Default::default()
        };
        let git = |c: &str| {
            Some(crate::run::GitStamp {
                commit: c.into(),
                branch: None,
                dirty: false,
            })
        };
        let base = pt("a", 100);
        let runs = vec![
            (pt("a", 100), git("aaa")),
            (pt("b", 105), git("bbb")),
            (pt("c", 140), git("ccc")),
            (pt("d", 150), git("ddd")),
        ];
        let s = since(&runs, &base, DEFAULT_TOLERANCE).unwrap();
        assert_eq!(s.runs_ago, 1);
        assert_eq!(s.first_past, "c");
        assert_eq!(s.first_past_commit.unwrap().commit, "ccc");
        assert_eq!(s.last_within.as_deref(), Some("b"));
        assert_eq!(s.last_within_commit.unwrap().commit, "bbb");
        // within again: nothing to say
        let mut back = runs.clone();
        back.push((pt("e", 101), None));
        assert_eq!(since(&back, &base, DEFAULT_TOLERANCE), None);
    }

    #[test]
    fn an_expected_finding_is_never_new_and_says_why() {
        use std::collections::BTreeMap;
        let base: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        let mut grown = base.clone();
        grown.extend((0..12).map(|i| rec(100 + i, "hot")));
        let (pb, prb, ob) = point(&base);
        let (pg, prg, og) = point(&grown);
        let new = |expect: &[(&str, &str)]| {
            let expect: BTreeMap<String, String> = expect
                .iter()
                .map(|(e, why)| (e.to_string(), why.to_string()))
                .collect();
            let mut og = og.clone();
            mark_expected(&mut og, &expect);
            check(
                (&pg, &grown, &prg, &og),
                Some((&pb, &base, &prb, &ob)),
                &Budget::default(),
            )
        };
        assert!(new(&[]).expected.is_empty());
        // the finding, expected by its identity or its kind; never by words
        // of its text, which change
        let hot = og.iter().find(|o| o.text.contains("hot")).unwrap();
        let id = crate::profile::finding_identity(hot);
        for e in [id.clone(), id.split('|').next().unwrap().to_string()] {
            let c = new(&[(&e, "rewritten by the scheduler")]);
            assert!(c.new_warnings.is_empty(), "{e}: {c:#?}");
            assert_eq!(c.expected.len(), 1);
            assert_eq!(c.expected[0].expected, "rewritten by the scheduler");
            assert_eq!(c.expected[0].identity, id);
            assert!(c.passed);
            // said with why in the comment, and not again as new
            let md = check_comment(&c, &Comment::default());
            assert!(
                md.contains("**Expected** (sonde.toml)")
                    && md.contains("expected: rewritten by the scheduler"),
                "{md}"
            );
        }
        assert!(new(&[("hot", "x")]).expected.is_empty());
        // its identity is said before its kind
        let both = BTreeMap::from([
            ("obs.hot".to_string(), "all of them".to_string()),
            (id.clone(), "this one".to_string()),
        ]);
        assert_eq!(expected(hot, &both), Some("this one"));
        // a key named as the program named it is read as an identity says it
        let job = |key: &str| Observation {
            phrases: vec![crate::phrase::p("obs.hot", &[("key", key.into())])],
            identity: String::new(),
            kind: String::new(),
            saves_cost: 0.0,
            ..hot.clone()
        };
        let one = |e: &str| BTreeMap::from([(e.to_string(), "kept".to_string())]);
        assert_eq!(
            expected(
                &job("b/jobs/1794558464595/state.json"),
                &one("obs.hot|b/jobs/1794558465084/state.json")
            ),
            Some("kept")
        );
        assert_eq!(
            expected(
                &job("b/jobs/1794558464595/state.json"),
                &one("obs.hot|b/other")
            ),
            None
        );
        // one sonde does not find is no identity; each gives its reason
        assert_eq!(expect_error("obs.hot|b/k", "kept"), None);
        assert_eq!(expect_error("obs.listed", "kept"), None);
        assert!(
            expect_error("obs.listed", "")
                .unwrap()
                .contains("needs its reason")
        );
        for e in ["obs.retried", "hot", "obs.hto|b/k"] {
            assert!(
                expect_error(e, "kept")
                    .unwrap()
                    .contains("not a finding's identity"),
                "{e}"
            );
        }
    }

    #[test]
    fn a_demo_run_is_never_held_to_its_waiting() {
        let base: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        let (pb, prb, ob) = point(&base);
        let (mut pg, prg, og) = point(&base);
        pg.waiting_ms = pb.waiting_ms * 3.0 + 500.0;
        let held = |untimed: bool| {
            check(
                (&pg, &base, &prg, &og),
                Some((&pb, &base, &prb, &ob)),
                &Budget {
                    max_waiting_ms: Some(1.0),
                    tolerance: Some(0.1),
                    untimed,
                    ..Default::default()
                },
            )
        };
        let timed = held(false);
        assert!(!timed.passed);
        assert_eq!(
            timed
                .verdicts
                .iter()
                .filter(|v| v.what == "waiting")
                .count(),
            2
        );
        let demo = held(true);
        assert!(demo.passed, "{demo:#?}");
        assert!(demo.verdicts.iter().all(|v| v.what != "waiting"));
    }

    /// A demo run's finding made of its times alone (requests one after
    /// another) is held neither to `[check.findings]` nor as a new warning:
    /// a slower runner would find it (34.4.1 failed such a check).
    #[test]
    fn a_demo_runs_finding_by_its_times_alone_is_not_held() {
        let hot: Vec<Record> = (1..=11).map(|i| rec(i, "hot")).collect();
        let (p, pr, o) = point(&hot);
        let mut serial = o.iter().find(|o| o.text.contains("hot")).unwrap().clone();
        serial.kind = "obs.serial".into();
        serial.identity = "obs.serial|".into();
        serial.level = "warn";
        serial.text = "11 requests ran one after another".into();
        let found = [serial];
        let held = |untimed: bool, demo_run: bool| {
            check(
                (&p, &hot, &pr, &found),
                Some((&p, &hot, &pr, &[])),
                &Budget {
                    known: Some(std::collections::BTreeMap::new()),
                    tolerance: Some(0.1),
                    untimed,
                    demo_run,
                    ..Default::default()
                },
            )
        };
        let timed = held(false, false);
        assert_eq!(timed.findings.len(), 1);
        assert_eq!(timed.new_warnings.len(), 1);
        // a real run against a demo baseline: its waiting is not held, its
        // finding is (34.5.0 let it go)
        let on_demo = held(true, false);
        assert_eq!(on_demo.findings.len(), 1, "{on_demo:#?}");
        assert_eq!(on_demo.new_warnings.len(), 1, "{on_demo:#?}");
        let demo = held(true, true);
        assert!(
            demo.findings.is_empty() && demo.new_warnings.is_empty(),
            "{demo:#?}"
        );
        assert!(demo.passed, "{demo:#?}");
        // known, and not held: not said to be gone either
        let kept = check(
            (&p, &hot, &pr, &found),
            None,
            &Budget {
                known: Some(std::collections::BTreeMap::from([(
                    "obs.serial|".to_string(),
                    11,
                )])),
                untimed: true,
                demo_run: true,
                ..Default::default()
            },
        );
        assert!(kept.loose.is_empty(), "{kept:#?}");
        // gone on a demo run (a faster runner): not to be tightened either
        let gone = check(
            (&p, &hot, &pr, &[]),
            None,
            &Budget {
                known: Some(std::collections::BTreeMap::from([(
                    "obs.serial|".to_string(),
                    11,
                )])),
                untimed: true,
                demo_run: true,
                ..Default::default()
            },
        );
        assert!(gone.loose.is_empty(), "{gone:#?}");
    }

    #[test]
    fn a_run_file_is_named_by_its_program_not_its_interpreter() {
        // 20.0 named every Python run `…-python3.sonde`
        assert_eq!(
            file_stem(None, Some("python3 etl.py --day 1")).as_deref(),
            Some("etl")
        );
        assert_eq!(
            file_stem(Some("nightly etl"), Some("python3 etl.py")).as_deref(),
            Some("nightly-etl")
        );
        assert_eq!(
            file_stem(None, Some("./load --all")).as_deref(),
            Some("load")
        );
        assert_eq!(file_stem(None, None), None);
    }

    /// A program is what its command runs, whatever its arguments: a run
    /// with another date, number or id is another run of it.
    #[test]
    fn a_program_is_what_its_command_runs() {
        let key = |c: &str| program_key(Some(c));
        for (command, program) in [
            ("python3 etl.py 5", "etl"),
            ("  python3  etl.py  --day 1 ", "etl"),
            ("/opt/py3.13/bin/python etl.py --date 2026-11-14", "etl"),
            ("AWS_PROFILE=x python -u jobs/load.py --limit 30", "load"),
            ("node dist/sync.mjs", "sync"),
            ("./load --all", "load"),
            ("sh get.sh", "get"),
            ("aws s3 ls", "aws"),
            ("logs of s3://b/logs/", "logs of s3://b/logs/"),
            // 21.0 named these `big`, `example` and `docker`
            ("sh -c 'aws s3 cp big.bin s3://b/'", "aws"),
            ("bash -c \"curl https://example.invalid\"", "curl"),
            ("sh -c 'exit 3'", "sh"),
            ("docker run --rm -e A amazon/aws-cli:2.40 s3 ls", "aws-cli"),
            ("podman run -v a:b rclone/rclone ls", "rclone"),
            ("python3 -m pytest tests/", "pytest"),
            ("python3 -c 'import boto3; s3.get_object()'", "python3"),
            // Windows: an interpreter by its file's name, and the launcher
            (r"C:\Python312\python.exe etl.py --day 2", "etl"),
            ("python3.exe etl.py", "etl"),
            ("py -3 etl.py", "etl"),
            ("py etl.py", "etl"),
            ("node.exe dist\\sync.mjs", "sync"),
            ("npx.cmd tsx sync.ts", "sync"),
            ("bash.exe -c 'aws s3 ls'", "aws"),
        ] {
            assert_eq!(key(command).as_deref(), Some(program), "{command}");
        }
        assert_eq!(key("python etl.py 20"), key("python etl.py 5"));
        assert_ne!(key("python load.py"), key("python etl.py"));
        assert_eq!(key("replay of etl"), None);
        assert_eq!(key("imported from CloudTrail"), None);
        assert_eq!(program_key(None), None);
    }

    #[test]
    fn a_changed_command_says_the_words_that_changed() {
        let change = |a: &str, b: &str| command_change(Some(a), Some(b));
        assert_eq!(
            change("python etl.py --limit 200", "python etl.py --limit 20").as_deref(),
            Some("--limit 200 → 20")
        );
        assert_eq!(
            change("python etl.py --limit 200 --v", "python etl.py --v").as_deref(),
            Some("--limit 200 → —")
        );
        assert_eq!(
            change("python a.py s3://b/x", "python b.py s3://b/x").as_deref(),
            Some("a.py → b.py")
        );
        // an argument of one program is a change, a date as any other
        assert_eq!(
            change("etl --date 2026-11-13", "etl --date 2026-11-14").as_deref(),
            Some("--date 2026-11-13 → 2026-11-14")
        );
        assert_eq!(change("etl", "etl"), None);
        // a trial's place is none
        assert_eq!(change("etl s3://b/x-{trial}/", "etl s3://b/x/"), None);
        // a secret never shows
        assert_eq!(
            change("TOKEN=abc etl", "TOKEN=xyz etl --all").as_deref(),
            Some("— → --all")
        );
        // a shell given the command (the Action's `bash -c`) is the command
        // typed alone: 24.0.1's Action against a 24.0.0 baseline
        assert_eq!(
            change("bash -c 'python3 etl.py --day 2'", "python3 etl.py --day 3"),
            change("python3 etl.py --day 2", "python3 etl.py --day 3")
        );
        assert_eq!(change("bash -c 'python3 etl.py'", "python3 etl.py"), None);
        assert_eq!(
            change("python3 etl.py", "/bin/sh -c \"python3 etl.py\""),
            None
        );
        // more than the one argument is another command
        assert!(change("bash -c 'python3 etl.py' x", "python3 etl.py").is_some());
    }

    #[test]
    fn a_run_within_budget_and_one_grown_past_its_baseline() {
        let base: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        // the change reads one key again and again
        let mut grown = base.clone();
        grown.extend((0..12).map(|i| rec(100 + i, "hot")));
        let (pb, prb, ob) = point(&base);
        let (pg, prg, og) = point(&grown);
        let budget = Budget {
            max_requests: Some(50),
            tolerance: Some(0.1),
            ..Default::default()
        };
        let ok = check(
            (&pb, &base, &prb, &ob),
            Some((&pb, &base, &prb, &ob)),
            &budget,
        );
        assert!(ok.passed, "{ok:#?}");
        let c = check(
            (&pg, &grown, &prg, &og),
            Some((&pb, &base, &prb, &ob)),
            &budget,
        );
        assert!(!c.passed);
        let req = c
            .verdicts
            .iter()
            .find(|v| v.what == "requests" && v.against == "baseline")
            .unwrap();
        assert_eq!((req.value, req.limit, req.ok), (22.0, 11.0, false));
        assert!(
            c.verdicts
                .iter()
                .any(|v| v.what == "requests" && v.against == "budget" && v.ok)
        );
    }

    #[test]
    fn nothing_to_check_passes_nothing_and_a_free_baseline_allows_a_cent() {
        let base: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        let (pb, prb, ob) = point(&base);
        let empty = check((&pb, &base, &prb, &ob), None, &Budget::default());
        assert!(empty.verdicts.is_empty());
        // a baseline that cost nothing, a run that cost a read
        let mut free = pb.clone();
        free.cost = 0.0;
        let mut run = pb.clone();
        run.cost = 4e-7;
        let c = check(
            (&run, &base, &prb, &ob),
            Some((&free, &base, &prb, &ob)),
            &Budget {
                tolerance: Some(0.1),
                ..Default::default()
            },
        );
        assert!(
            c.verdicts.iter().find(|v| v.what == "cost").unwrap().ok,
            "{c:#?}"
        );
    }

    /// 38.0: one run's timing past its room failed a check of the same
    /// code. A waiting row held to the baseline fails only past half its
    /// room again; between the two it passes, said unclear.
    #[test]
    fn a_waiting_just_past_its_room_is_unclear_not_failed() {
        let base: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        let (mut pb, prb, ob) = point(&base);
        pb.waiting_ms = 500.0;
        let held = |waiting: f64| {
            let mut run = pb.clone();
            run.waiting_ms = waiting;
            let c = check(
                (&run, &base, &prb, &ob),
                Some((&pb, &base, &prb, &ob)),
                &Budget {
                    tolerance: Some(0.1),
                    ..Default::default()
                },
            );
            let v = c
                .verdicts
                .iter()
                .find(|v| v.what == "waiting")
                .unwrap()
                .clone();
            (v.ok, v.unclear, c.passed)
        };
        // room: 50 ms + 50 ms; 600 ms its limit, 650 ms where it fails
        assert_eq!(held(590.0), (true, false, true));
        assert_eq!(held(640.0), (true, true, true));
        assert_eq!(held(660.0), (false, false, false));
        let mut run = pb.clone();
        run.waiting_ms = 640.0;
        assert!(!past_baseline(&run, &pb, 0.1), "not clearly past");
        run.waiting_ms = 660.0;
        assert!(past_baseline(&run, &pb, 0.1));
    }

    #[test]
    fn a_small_cost_is_held_to_its_percent_and_a_failed_row_says_by_how_much() {
        let base: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        let (mut pb, prb, ob) = point(&base);
        // what a short run costs: a ten-thousandth
        pb.cost = 0.0001;
        pb.requests = 100;
        let mut run = pb.clone();
        run.cost = 0.00019;
        run.requests = 123;
        run.errors = 2;
        let c = check(
            (&run, &base, &prb, &ob),
            Some((&pb, &base, &prb, &ob)),
            &Budget {
                max_requests: Some(100),
                tolerance: Some(0.1),
                ..Default::default()
            },
        );
        let row = |what: &str, against: &str| {
            c.verdicts
                .iter()
                .find(|v| v.what == what && v.against == against)
                .unwrap()
        };
        let cost = row("cost", "baseline");
        assert!(!cost.ok, "90% more is past 10%: {cost:?}");
        assert!((cost.limit - 0.00011).abs() < 1e-9, "{cost:?}");
        // over the baseline the row names, not over baseline-and-tolerance
        assert_eq!(cost.over().as_deref(), Some("+90%"));
        assert_eq!(row("requests", "budget").over().as_deref(), Some("+23%"));
        // no limit to be a percent of: the count
        assert_eq!(row("errors", "baseline").over().as_deref(), Some("+2"));
        assert_eq!(row("waiting", "baseline").over(), None, "it passed");
        let md = check_markdown(&c, "USD", None, &[]);
        assert!(
            squeezed(&md).contains("| **over** +23% | requests | 123 | ≤ 100 | budget |"),
            "{md}"
        );
        // the columns line up as text: every row as long as the heading's
        let rows: Vec<&str> = md.lines().filter(|l| l.starts_with('|')).collect();
        assert!(rows.len() > 3, "{md}");
        assert!(
            rows.iter()
                .all(|r| r.chars().count() == rows[0].chars().count()),
            "{md}"
        );
        assert!(
            md.starts_with("### sonde: over budget and over its baseline"),
            "{md}"
        );
    }

    #[test]
    fn a_check_says_whether_the_budget_or_a_trial_failed_it() {
        use crate::trial::{Standing, judge};
        let rs: Vec<Record> = (0..3).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        let (pt, pr, ob) = point(&rs);
        let scenario = sonde_proxy::fault::scenario("slowdown").unwrap();
        let broke = judge(&scenario, &rs, 0, &rs, 1);
        assert_eq!(broke.standing, Standing::Broke);
        let mut fine = broke.clone();
        fine.standing = Standing::Degraded;
        let within = check(
            (&pt, &rs, &pr, &ob),
            None,
            &Budget {
                max_requests: Some(10),
                ..Default::default()
            },
        );
        let none = check((&pt, &rs, &pr, &ob), None, &Budget::default());
        assert_eq!(check_closing(&within, &[]), "within budget");
        assert_eq!(
            check_closing(&within, std::slice::from_ref(&broke)),
            "within budget, and broke under a trial"
        );
        assert!(!check_passed(&within, std::slice::from_ref(&broke)));
        // trials alone are a check: no budget is needed to fail one
        assert_eq!(
            check_closing(&none, std::slice::from_ref(&broke)),
            "broke under a trial"
        );
        assert!(!check_passed(&none, std::slice::from_ref(&broke)));
        assert_eq!(
            check_closing(&none, &[fine.clone()]),
            "did not break under its trials"
        );
        assert!(check_passed(&none, &[fine.clone()]));
        let md = check_markdown_with(&within, "USD", None, &[], &[broke, fine]);
        assert!(
            md.starts_with("### sonde: within budget, and broke under a trial ❌"),
            "{md}"
        );
        assert!(!md.contains("over budget"), "{md}");
        assert!(squeezed(&md).contains("| **broke** | slowdown |"), "{md}");
        assert!(
            squeezed(&md).contains("| degraded | slowdown |"),
            "degraded is not a pass: {md}"
        );
    }

    #[test]
    fn a_named_program_is_its_name_whatever_its_command() {
        let mut h = crate::run::RunHeader::new("e", "", "", Some("python etl.py /tmp/a".into()));
        assert_eq!(key_of(&h).as_deref(), Some("etl"));
        h.name = Some("nightly-etl".into());
        assert_eq!(key_of(&h).as_deref(), Some("nightly-etl"));
        h.command = Some("/opt/py3.13/bin/python etl.py /tmp/b".into());
        assert_eq!(key_of(&h).as_deref(), Some("nightly-etl"));
        // a replay of it is not a run of it
        h.command = Some("replay of python etl.py".into());
        assert_eq!(key_of(&h), None);
        assert!(!h.is_recording());
        h.command = None;
        assert!(h.is_recording(), "a proxy's run");
        h.scenario = Some("slowdown".into());
        assert!(!h.is_recording(), "a trial");
    }

    #[test]
    fn the_warnings_row_says_it_counts_the_new_ones() {
        let quiet: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        // a run with a warning its baseline has too: a request it gave up
        // on after a 503
        let mut warned = quiet.clone();
        let mut failed = rec(50, "k0");
        failed.status = Some(503);
        warned.push(failed);
        let (p, pr, o) = point(&warned);
        assert!(o.iter().any(|f| f.level == "warn"), "{o:#?}");
        let c = check(
            (&p, &warned, &pr, &o),
            Some((&p, &warned, &pr, &o)),
            &Budget {
                ..Default::default()
            },
        );
        let row = c.verdicts.iter().find(|v| v.what == "warnings").unwrap();
        assert_eq!((row.value, row.label()), (0.0, "new warnings"));
        let md = check_markdown(&c, "USD", None, &o);
        // a row that passed is not repeated in a comment
        assert!(!md.contains("| pass"), "{md}");
        // held to a baseline alone, and within it: not "within budget"
        assert!(md.starts_with("### sonde: within its baseline"), "{md}");
    }

    #[test]
    fn findings_and_warnings_are_said_on_one_row() {
        let row = |what, value, ok| Verdict {
            what,
            value,
            limit: 0.0,
            against: "budget",
            base: None,
            ok,
            unclear: false,
        };
        let both = [
            row("findings", 0.0, true),
            row("warnings", 2.0, false),
            row("requests", 9.0, true),
        ];
        let said = rows_said(&both);
        assert_eq!(said.len(), 2);
        assert_eq!(
            (said[0].what, said[0].value, said[0].ok),
            ("findings", 2.0, false)
        );
        // warnings alone stay their own row
        assert_eq!(rows_said(&both[1..]).len(), 2);
    }

    #[test]
    fn a_tolerance_of_57_percent_allows_157_of_100() {
        let base: Vec<Record> = (0..10).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        let (mut pb, prb, ob) = point(&base);
        pb.requests = 100;
        let mut run = pb.clone();
        run.requests = 157;
        let c = check(
            (&run, &base, &prb, &ob),
            Some((&pb, &base, &prb, &ob)),
            &Budget {
                tolerance: Some(0.57),
                ..Default::default()
            },
        );
        assert!(
            c.verdicts.iter().find(|v| v.what == "requests").unwrap().ok,
            "{c:#?}"
        );
    }

    /// A reviewer reads the verdict, what changed against the baseline (by
    /// kind, the new findings first) and one link; never a row that passed.
    #[test]
    fn a_pr_comment_says_only_what_changed_new_findings_first_and_one_link() {
        use crate::profile::{Run, compare_runs};
        let base: Vec<Record> = (0..20).map(|i| rec(i + 1, &format!("k{i}"))).collect();
        // the same reads, each after a HEAD of its key
        let mut after = Vec::new();
        for (i, r) in base.iter().enumerate() {
            let mut head = r.clone();
            head.id = 100 + i as u64;
            head.method = "HEAD".into();
            head.kind = "HeadObject".into();
            head.time = r.time - chrono::Duration::milliseconds(5);
            after.push(head);
            after.push(r.clone());
        }
        let (pb, prb, ob) = point(&base);
        let (pa, pra, oa) = point(&after);
        let c = check(
            (&pa, &after, &pra, &oa),
            Some((&pb, &base, &prb, &ob)),
            &Budget {
                max_requests: Some(1000),
                tolerance: Some(0.1),
                ..Default::default()
            },
        );
        assert!(!c.passed);
        let ch = compare_runs(
            &Run::of(&base, prb.clone(), ob.to_vec()),
            &Run::of(&after, pra.clone(), oa.to_vec()),
        );
        assert!(!ch.appeared.is_empty(), "HEAD before GET is new: {oa:#?}");
        let md = check_comment(
            &c,
            &Comment {
                currency: "USD",
                findings: &oa,
                change: Some(&ch),
                report_url: Some("https://example.com/r(1)"),
                ..Default::default()
            },
        );
        assert!(md.starts_with("### sonde: over its baseline ❌"), "{md}");
        // the figure past the baseline, bold, said once; no table of verdicts
        assert!(
            md.contains("- **requests 20 → 40 (+100%)**, past the 22 it may use"),
            "{md}"
        );
        assert!(
            !md.contains("| survived") && !md.contains("**over**"),
            "{md}"
        );
        assert!(squeezed(&md).contains("| HeadObject | 0 → 20 |"), "{md}");
        let new = md.find("**New findings**").expect("new findings");
        assert!(md[new..].contains("HEAD"), "{md}");
        assert!(!md.contains("<summary>Findings</summary>"), "{md}");
        assert_eq!(md.matches("](").count(), 1, "one link: {md}");
        assert!(md.contains("[The report](https://example.com/r%281%29)"));
        // no baseline: said, and nothing compared
        let alone = check((&pa, &after, &pra, &oa), None, &Budget::default());
        let md = check_comment(
            &alone,
            &Comment {
                currency: "USD",
                no_baseline: Some("no baseline yet for program `etl`"),
                ..Default::default()
            },
        );
        assert!(
            md.contains("> ⚠️ no baseline yet for program `etl`: nothing was compared"),
            "{md}"
        );
        // a note of the baseline's that is a warning now is not new: the
        // finding is the same one, as `show --since` says
        let same = compare_runs(
            &Run::of(&after, pra.clone(), oa.to_vec()),
            &Run::of(&after, pra.clone(), oa.to_vec()),
        );
        let grown = Check {
            new_warnings: vec!["20 objects were checked with HEAD".into()],
            ..c.clone()
        };
        let md = check_comment(
            &grown,
            &Comment {
                currency: "USD",
                findings: &oa,
                change: Some(&same),
                ..Default::default()
            },
        );
        assert!(!md.contains("**New findings**"), "{md}");
        assert!(md.contains("**Warnings now**\n\n- 20 objects"), "{md}");
        // one sonde.toml does not know is said there alone, not again as a
        // warning now (34.4.1 said it twice)
        let past = Check {
            findings: vec![Gated {
                identity: "obs.headget|".into(),
                text: "20 objects were checked with HEAD".into(),
                count: 20,
                known: None,
            }],
            ..grown.clone()
        };
        let md = check_comment(
            &past,
            &Comment {
                currency: "USD",
                findings: &oa,
                change: Some(&same),
                ..Default::default()
            },
        );
        assert!(md.contains("**Findings past `[check.findings]`**"), "{md}");
        assert!(!md.contains("**Warnings now**"), "{md}");
        assert_eq!(
            md.matches("20 objects were checked with HEAD").count(),
            1,
            "{md}"
        );
        // a program that failed is said first, with why
        let mut refused = rec(1, "k");
        refused.method = "DELETE".into();
        refused.status = Some(403);
        refused.rare_mut().error_body = Some("sonde refused DeleteObject: no-delete mode".into());
        refused
            .lists_mut()
            .response_headers
            .push(reqlog::Header::new("x-sonde-policy", "no-delete"));
        let (pf, prf, of) = point(std::slice::from_ref(&refused));
        assert_eq!(
            pf.refused.as_deref(),
            Some("sonde refused DeleteObject: no-delete mode")
        );
        let c = check((&pf, &[refused], &prf, &of), None, &Budget::default());
        let md = check_comment(
            &c,
            &Comment {
                currency: "USD",
                failed: Some((1, pf.refused.as_deref())),
                ..Default::default()
            },
        );
        assert!(md.lines().next().unwrap().ends_with('❌'), "{md}");
        assert!(
            md.contains(
                "> ❌ **The program failed** (exit 1): sonde refused DeleteObject: no-delete mode"
            ),
            "{md}"
        );
    }

    /// A finding an engine's setting acts on says the setting in the
    /// comment, where a reviewer reads it.
    #[test]
    fn a_pr_comment_names_the_engines_setting() {
        let mut after = Vec::new();
        for i in 0..6u64 {
            let mut get = rec(i * 2 + 2, &format!("in/k{i}"));
            get.time += chrono::Duration::milliseconds(i as i64 * 100);
            let mut head = get.clone();
            head.id = i * 2 + 1;
            head.method = "HEAD".into();
            head.kind = "HeadObject".into();
            head.time -= chrono::Duration::milliseconds(5);
            for r in [&mut head, &mut get] {
                r.lists_mut()
                    .request_headers
                    .push(reqlog::Header::new("user-agent", "rclone/v1.68.2"));
            }
            after.extend([head, get]);
        }
        let (pa, pra, oa) = point(&after);
        assert!(oa.iter().any(|o| o.kind == "obs.headget"), "{oa:#?}");
        let c = check((&pa, &after, &pra, &oa), None, &Budget::default());
        let md = check_comment(
            &c,
            &Comment {
                currency: "USD",
                findings: &oa,
                ..Default::default()
            },
        );
        assert!(
            md.contains("— set `--s3-no-head-object = true (rclone)`"),
            "{md}"
        );
    }
}

#[cfg(test)]
mod command_tests {
    use super::*;

    /// The commands both ways of hiding a secret are held to: this one and
    /// the app's `scrubCommand` (app/src/command.ts), each case's `out`, or
    /// its `rust` and `app` where they write it differently by design (the
    /// app keeps a line break as itself, written out, and a script's spacing).
    const CORPUS: &str = include_str!("../../../tests/scrub-corpus.json");

    /// The words a shown command lets a reader see: what is not hidden,
    /// apart from how it is quoted, spaced or written out (`⟨U+000A⟩`).
    fn shown_words(text: &str) -> std::collections::BTreeSet<String> {
        let mut plain = String::new();
        let mut rest = text;
        while let Some(at) = rest.find('⟨') {
            plain.push_str(&rest[..at]);
            plain.push(' ');
            rest = rest[at..]
                .find('⟩')
                .map_or("", |e| &rest[at + e + '⟩'.len_utf8()..]);
        }
        plain.push_str(rest);
        plain
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect()
    }

    /// Every case of the corpus as it says, and no word shown here that the
    /// app hides, or hidden here that the app shows: what one hides, the
    /// other may not let a reader see (the app's tests hold it to the same,
    /// from its side: app/tests/desktop.test.tsx).
    #[test]
    fn the_corpus_is_hidden_as_it_says_and_as_the_app_hides_it() {
        let corpus: serde_json::Value =
            serde_json::from_str(CORPUS).expect("tests/scrub-corpus.json");
        let cases = corpus["cases"].as_array().expect("cases");
        assert!(cases.len() > 50, "{} cases", cases.len());
        for c in cases {
            let input = c["in"].as_str().expect("in");
            let (rust, app) = match c["out"].as_str() {
                Some(out) => (out, out),
                None => {
                    let both = (
                        c["rust"].as_str().expect("rust"),
                        c["app"].as_str().expect("app"),
                    );
                    assert_ne!(
                        both.0, both.1,
                        "{input:?}: one `out` where both are the same"
                    );
                    both
                }
            };
            let here = scrub_command(input);
            assert_eq!(here, rust, "{input:?}");
            let (mine, theirs) = (shown_words(&here), shown_words(app));
            assert!(
                mine == theirs,
                "{input:?}: shown here only {:?}, in the app only {:?}",
                mine.difference(&theirs).collect::<Vec<_>>(),
                theirs.difference(&mine).collect::<Vec<_>>()
            );
        }
    }

    /// The line a step's `run:` is on: a JSON string (which YAML reads as
    /// its double-quoted one), and the command it holds.
    fn run_of(step: &[String]) -> String {
        let line = step
            .iter()
            .find_map(|l| l.strip_prefix("    run: "))
            .unwrap();
        serde_json::from_str(line).unwrap()
    }

    /// 34.8.0's review: `check --init` and Copy CI step wrote the command
    /// as it was, secrets and all, as YAML's plain text (`a: b` a mapping,
    /// ` #` a comment, a line break a key of its own).
    #[test]
    fn a_ci_step_holds_its_command_as_one_string_and_no_secret() {
        for c in [
            "etl --where='a: b'",
            "etl 'a #b'",
            "'my prog' --x",
            "*x",
            "./x\n    run-args: --demo",
            "{a: 1}",
        ] {
            let ci = ci_command(c);
            assert_eq!((ci.run.as_str(), ci.hidden), (c, false), "{c:?}");
            let step = ci_step("hxddh/sonde@v34", &ci, Some("--demo"));
            assert_eq!(
                step,
                [
                    "- uses: hxddh/sonde@v34".to_string(),
                    "  with:".into(),
                    format!("    run: {}", serde_json::to_string(c).unwrap()),
                    "    run-args: \"--demo\"".into(),
                ],
                "{c:?}"
            );
            assert_eq!(run_of(&step), c);
        }
        // a variable set to a secret is the repository's secret; one that
        // is none stays
        let ci = ci_command("AWS_PROFILE=ci AWS_SECRET_ACCESS_KEY=abc ./etl --day 1");
        assert_eq!(
            ci,
            CiCommand {
                run: "AWS_PROFILE=ci ./etl --day 1".into(),
                secrets: vec!["AWS_SECRET_ACCESS_KEY".into()],
                hidden: false,
            }
        );
        assert_eq!(
            ci_step("hxddh/sonde@v34", &ci, None),
            [
                "- uses: hxddh/sonde@v34",
                "  with:",
                "    run: \"AWS_PROFILE=ci ./etl --day 1\"",
                "  env:",
                "    AWS_SECRET_ACCESS_KEY: ${{ secrets.AWS_SECRET_ACCESS_KEY }}",
            ]
        );
        assert_eq!(ci_command("AWS_SECRET_ACCESS_KEY=abc ./etl").run, "./etl");
        let url = ci_command("DB=postgres://me:pw@db/x ./etl");
        assert_eq!(
            (url.run.as_str(), &url.secrets[..]),
            ("./etl", &["DB".to_string()][..])
        );
        // any other secret hidden, to be replaced
        let ci = ci_command("./etl --password=x");
        assert_eq!((ci.run.as_str(), ci.hidden), ("./etl --password=…", true));
        assert!(!run_of(&ci_step("a", &ci, None)).contains("=x"));
        // a value a command makes is the command's; set for no command, hidden
        let ci = ci_command("TOKEN=$(cat t) ./etl");
        assert_eq!(
            (ci.run.as_str(), ci.secrets.len()),
            ("TOKEN=$(cat t) ./etl", 0)
        );
        let ci = ci_command("TOKEN=abc; ./etl");
        assert!(ci.hidden && !ci.run.contains("abc"), "{ci:?}");
        // a variable not known to be a setting is the repository's secret,
        // whatever its name (34.8.0's review); a setting or a number stays
        for c in [
            "DB_PASS=hunter2 ./etl",
            "SLACK_WEBHOOK=https://hooks.slack.com/services/T0/B0/xyz ./etl",
            "AZURE_STORAGE_CONNECTION_STRING='a=b;AccountKey=k' ./etl",
            "GH_PAT=ghp_x ./etl",
        ] {
            let ci = ci_command(c);
            assert_eq!(ci.run, "./etl", "{c}");
            assert_eq!(ci.secrets.len(), 1, "{c}");
        }
        let ci = ci_command("AWS_REGION=eu-west-1 WORKERS=4 DRY_RUN=true ./etl");
        assert_eq!(
            (ci.run.as_str(), ci.secrets.len()),
            ("AWS_REGION=eu-west-1 WORKERS=4 DRY_RUN=true ./etl", 0)
        );
        // a `${{` of the command is no expression of GitHub's
        let ci = ci_command("./etl --tmpl '${{ x }}'");
        let step = ci_step("a", &ci, Some("--url ${{ vars.S3_URL }}"));
        assert_eq!(step[2], "    run: \"./etl --tmpl '${{ '${{' }} x }}'\"");
        assert_eq!(step[3], "    run-args: \"--url ${{ vars.S3_URL }}\"");
        // what YAML does not print is escaped
        assert_eq!(yaml_quoted("a\u{7f}\u{85}b"), "\"a\\u007f\u{85}b\"");
    }

    /// 37.0: `check --init` and the app's step were made of the run file's
    /// command, its settings hidden: `ROWS=1000` became a secret and
    /// `AWS_PROFILE=…` was written as such. As typed, when recorded here;
    /// from elsewhere, each hidden variable is the repository's secret.
    #[test]
    fn a_ci_step_is_made_of_the_command_as_typed() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs");
        for (typed, run) in [
            ("ROWS=1000 python etl.py", "ROWS=1000 python etl.py"),
            (
                "AWS_PROFILE=dev python etl.py",
                "AWS_PROFILE=dev python etl.py",
            ),
        ] {
            let h = crate::run::RunHeader::new("e", "http://s3", "", Some(scrub_command(typed)));
            crate::typed::keep(&runs, &h, typed, &runs.join("r.sonde")).unwrap();
            let ci = ci_command_of(&runs, &h);
            assert_eq!(
                ci,
                CiCommand {
                    run: run.into(),
                    secrets: Vec::new(),
                    hidden: false
                },
                "{typed}"
            );
            // from elsewhere: no `…` written, the variable a secret
            let elsewhere = ci_command_of(&dir.path().join("other"), &h);
            assert!(!elsewhere.run.contains('…'), "{elsewhere:?}");
            assert_eq!(elsewhere.secrets.len(), 1, "{elsewhere:?}");
            assert!(!elsewhere.hidden, "{elsewhere:?}");
        }
        // a `…` of the command's own is no secret hidden
        let literal = "python etl.py --label batch…1";
        let h = crate::run::RunHeader::new("e", "http://s3", "", Some(literal.into()));
        crate::typed::keep(&runs, &h, literal, &runs.join("r.sonde")).unwrap();
        let ci = ci_command_of(&runs, &h);
        assert_eq!((ci.run.as_str(), ci.hidden), (literal, false));
    }

    /// What names a program, and what is said about one beside its hidden
    /// command (the commands hidden: tests/scrub-corpus.json, above).
    #[test]
    fn a_secret_set_for_the_command_never_names_it() {
        let c = "AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI env X=1 /usr/bin/python etl.py --day 1";
        assert_eq!(program_name(c).as_deref(), Some("python"));
        assert!(!scrub_command(c).contains("wJalr"));
        assert_eq!(program_name("aws s3 ls").as_deref(), Some("aws"));
        assert_eq!(program_name("A=1 B=2"), None);
        // quoted values are one word
        let q = r#"TOKEN="ab cd" SECRET='x y' ./app --flag "my file""#;
        assert_eq!(program_name(q).as_deref(), Some("app"));
        assert_eq!(
            program_name("env -i X=1 python a.py").as_deref(),
            Some("python")
        );
        assert_eq!(
            program_name("env -u HOME python a.py").as_deref(),
            Some("python")
        );
        // a compound command: the program, not the step before it
        assert_eq!(program_name("sleep 4; curl -s x").as_deref(), Some("curl"));
        assert_eq!(
            program_name("cd etl && A=1 python load.py").as_deref(),
            Some("python")
        );
        assert_eq!(program_name("cd etl").as_deref(), Some("cd"));
        // a run's command quotes an argument with a space in it whole
        // (shell_join), as each system's shell does: its value hidden to the
        // closing quote
        assert_eq!(
            scrub_command(&shell_join(&["app".into(), "--password=my secret".into()])),
            if cfg!(windows) {
                r#"app "--password=…""#
            } else {
                "app '--password=…'"
            }
        );
        // quotes in quotes a hundred deep are read no deeper than a few: at
        // once (a fuzz find, 34.6.0: over 30 s)
        let nested = r#"""""""""""""""""""""""""""""""""""l""""""""""=""""""""""""""""""""""""""" """"""""""""#.repeat(20);
        let at = std::time::Instant::now();
        let _ = scrub_command(&nested);
        assert!(
            at.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            at.elapsed()
        );
        assert_eq!(
            command_change(Some("etl --token abc"), Some("etl --token xyz")),
            None
        );
        assert_eq!(
            shell_join(&["python".into(), "my script.py".into(), "it's".into()]),
            if cfg!(windows) {
                r#"python "my script.py" "it's""#
            } else {
                r#"python 'my script.py' 'it'\''s'"#
            }
        );
    }

    #[test]
    fn a_line_for_windows_reads_as_it_was_given() {
        for a in [
            r"\\?\C:\Users\a b\r-2.sonde",
            r"C:\dir\",
            r"\\host\share\",
            r#"say "hi""#,
            r#"a\"b\\"#,
            "",
            "it's",
        ] {
            let line = format!("sonde -o {} --force", windows_quoted(a));
            assert_eq!(windows_argv(&line), ["sonde", "-o", a, "--force"], "{line}");
        }
        assert_eq!(
            windows_argv(r"cmd /c type C:\a\answer.json"),
            ["cmd", "/c", "type", r"C:\a\answer.json"]
        );
    }

    /// What a run went through to pass is said from its figures and its
    /// baseline's, and only when either retried or was throttled.
    /// What a run read is said against its baseline when it moved by more
    /// than a tenth and a MiB, and never held.
    #[test]
    fn bytes_read_are_said_against_the_baseline_when_they_moved() {
        let at = |bytes: u64| RunPoint {
            path: String::new(),
            created: String::new(),
            requests: 10,
            waiting_ms: 1.0,
            wall_ms: 1.0,
            cost: 0.0,
            currency: "USD".into(),
            bytes_out: bytes,
            errors: 0,
            retries: 0,
            throttled: 0,
            warnings: 0,
            findings: 0,
            p95_ms: 0.0,
            ..Default::default()
        };
        assert_eq!(bytes_line(&at(48 << 20), None), None);
        assert_eq!(bytes_line(&at(12 << 20), Some(&at(12 << 20))), None);
        // under a MiB, or under a tenth: not said
        assert_eq!(bytes_line(&at(2 << 19), Some(&at(1 << 19))), None);
        assert_eq!(bytes_line(&at(105 << 20), Some(&at(100 << 20))), None);
        assert_eq!(
            bytes_line(&at(48 << 20), Some(&at(12 << 20))).unwrap(),
            "read 12.0 MiB → 48.0 MiB from the store"
        );
    }

    #[test]
    fn a_run_says_what_it_went_through_to_pass() {
        let pt = |retries: u64, throttled: usize| RunPoint {
            path: String::new(),
            created: String::new(),
            requests: 10,
            waiting_ms: 1.0,
            wall_ms: 1.0,
            cost: 0.0,
            currency: "USD".into(),
            bytes_out: 0,
            errors: 0,
            retries,
            throttled,
            warnings: 0,
            findings: 0,
            p95_ms: 0.0,
            ..Default::default()
        };
        assert_eq!(retried_line(&pt(0, 0), None), None);
        assert_eq!(retried_line(&pt(0, 0), Some(&pt(0, 0))), None);
        assert_eq!(
            retried_line(&pt(15, 12), Some(&pt(3, 0))).unwrap(),
            "retried 3 → 15 times, throttled 0 → 12 (503 SlowDown, 429)"
        );
        assert_eq!(
            retried_line(&pt(1, 1), None).unwrap(),
            "retried 1 time, throttled 1 (503 SlowDown, 429)"
        );
        // a baseline that retried, a run that no longer does: said too
        assert_eq!(
            retried_line(&pt(0, 0), Some(&pt(4, 4))).unwrap(),
            "retried 4 → 0 times, throttled 4 → 0 (503 SlowDown, 429)"
        );
    }
}
