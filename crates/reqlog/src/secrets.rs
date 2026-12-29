//! What reads like a secret in text a person wrote or a program printed (its
//! code, its output), masked before the text is kept or handed on: the one
//! place that decides it, for a run's output and for `sonde review`'s case.
//! A guess by form and by name, not a proof: a password that looks like a
//! word, given by position, is not known for one (security.md).

use std::ops::Range;

/// What stands in a secret's place.
pub const HIDDEN: &str = "«hidden»";

/// Names whose value is a secret, wherever they stand in a longer one.
const NAMES: &[&str] = &[
    "secret",
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "token",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "access-key",
    "accesskey",
    "private_key",
    "private-key",
    "privatekey",
    "account_key",
    "accountkey",
    "auth_key",
    "encryption_key",
    "customer_key",
    "customerkey",
    "credential",
];

/// Names that hold one of those and are no secret's: a listing's next page,
/// a model's or a parser's tokens.
const PLAIN: &[&str] = &[
    "continuation",
    "nexttoken",
    "next_token",
    "next-token",
    "page_token",
    "pagetoken",
    "tokeniz",
    "max_token",
    "maxtoken",
];

/// How a token of a known service begins, and the least that follows it.
const PREFIXES: &[(&str, usize)] = &[
    ("AKIA", 12),
    ("ASIA", 12),
    ("sk-", 16),
    ("sk_live_", 10),
    ("sk_test_", 10),
    ("rk_live_", 10),
    ("whsec_", 16),
    ("xoxa-", 10),
    ("xoxb-", 10),
    ("xoxe-", 10),
    ("xoxp-", 10),
    ("xoxr-", 10),
    ("xoxs-", 10),
    ("xapp-", 10),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("glpat-", 16),
    ("npm_", 30),
    ("pypi-", 30),
    ("hf_", 20),
    ("AIza", 30),
    ("ya29.", 20),
    ("SG.", 30),
    ("dop_v1_", 30),
    ("dckr_pat_", 16),
    ("shpat_", 20),
];

/// `text` with its secrets masked, and how many there were. Its lines stay
/// as many as they were.
pub fn masked(text: &str) -> (String, usize) {
    masked_too(text, &[])
}

/// [`masked`], with values known for secrets from elsewhere (a program's
/// code) masked where they stand alone: a password it prints with no name.
pub fn masked_too(text: &str, known: &[String]) -> (String, usize) {
    let mut found = found(text);
    for v in known {
        let whole = |r: &Range<usize>| {
            let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            !word(text[..r.start].chars().next_back()) && !word(text[r.end..].chars().next())
        };
        let all = text.match_indices(v.as_str()).map(|(i, _)| i..i + v.len());
        found.extend(all.filter(whole));
    }
    let spans = joined(found);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for r in &spans {
        out.push_str(&text[from..r.start]);
        out.push_str(HIDDEN);
        out.extend(text[r.clone()].chars().filter(|c| *c == '\n'));
        from = r.end;
    }
    out.push_str(&text[from..]);
    (out, spans.len())
}

/// A shorter value is a word like any other: masked where it is named alone.
const KNOWN: usize = 6;

/// The values [`masked`] hides in `text`, for [`masked_too`].
pub fn values(text: &str) -> Vec<String> {
    // (one not in quotes, nor in a URL, may be a name of the code's: `cfg.password`)
    let quoted = |r: &Range<usize>| text[..r.start].ends_with(['"', '\'', '`']);
    let mut all: Vec<String> = (found(text).into_iter())
        .filter(|r| {
            quoted(r)
                || text[r.end..].starts_with('@')
                || !text[r.clone()].contains(['[', '(', '{', '.'])
        })
        .map(|r| text[r].to_string())
        .filter(|v| v.chars().count() >= KNOWN && !v.contains('\n'))
        .collect();
    all.sort();
    all.dedup();
    all
}

fn found(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    keys_of_pem(text, &mut found);
    in_urls(text, &mut found);
    tokens(text, &mut found);
    after_words(text, &mut found);
    named(text, &mut found);
    found.retain(|r| !r.is_empty() && !text[r.clone()].starts_with('«'));
    found
}

/// Ranges in order, those that meet made one.
fn joined(mut found: Vec<Range<usize>>) -> Vec<Range<usize>> {
    found.sort_by_key(|r| (r.start, r.end));
    let mut spans: Vec<Range<usize>> = Vec::new();
    for r in found {
        match spans.last_mut() {
            Some(last) if r.start < last.end => last.end = last.end.max(r.end),
            _ => spans.push(r),
        }
    }
    spans
}

/// Text that comes in pieces, masked a whole line at a time: what is a
/// secret only together is not let by in two halves.
#[derive(Debug, Default)]
pub struct Stream {
    held: String,
    /// Within a private key begun on a line before.
    key: bool,
    pub count: usize,
}

/// A line longer than this is let go as it is (masked by itself).
const LINE: usize = 64 << 10;

impl Stream {
    /// Takes `text`, and gives what is whole of it.
    pub fn push(&mut self, text: &str) -> String {
        self.held.push_str(text);
        let end = match self.held.rfind(['\n', '\r']) {
            Some(i) => i + 1,
            None if self.held.len() > LINE => self.held.len(),
            None => return String::new(),
        };
        let rest = self.held.split_off(end);
        let whole = std::mem::replace(&mut self.held, rest);
        self.mask(&whole)
    }

    /// What was held for its line's end.
    pub fn end(&mut self) -> String {
        let whole = std::mem::take(&mut self.held);
        self.mask(&whole)
    }

    fn mask(&mut self, whole: &str) -> String {
        let mut text = whole;
        let mut out = String::new();
        if self.key {
            // the key's lines, to its end: masked where it began
            let Some(i) = whole.find("-----END") else {
                return whole.chars().filter(|c| *c == '\n').collect();
            };
            out.extend(whole[..i].chars().filter(|c| *c == '\n'));
            text = &whole[i..];
            self.key = false;
        }
        self.key = open_pem(text);
        let (masked, n) = masked(text);
        self.count += n;
        out.push_str(&masked);
        out
    }
}

const BEGIN: &str = "-----BEGIN ";

/// Where each private key's body is: from its header to its end, or the
/// text's.
fn keys_of_pem(text: &str, found: &mut Vec<Range<usize>>) {
    let mut at = 0;
    while let Some(i) = text[at..].find(BEGIN).map(|i| at + i) {
        at = i + BEGIN.len();
        let Some(head) = text[at..].find("-----").map(|n| at + n) else {
            break;
        };
        if !text[at..head].ends_with("PRIVATE KEY") {
            continue;
        }
        let body = head + 5;
        let end = text[body..]
            .find("-----END")
            .map_or(text.len(), |n| body + n);
        found.push(body..end);
        at = end;
    }
}

fn open_pem(text: &str) -> bool {
    text.rfind(BEGIN).is_some_and(|i| {
        let rest = &text[i + BEGIN.len()..];
        rest.find("-----")
            .is_some_and(|h| rest[..h].ends_with("PRIVATE KEY") && !rest[h..].contains("-----END"))
    })
}

/// A value the program fills in, or no value: `{password}`, `$TOKEN`,
/// `%s`, `<token>`, `***`.
fn filled_in(v: &str) -> bool {
    v.starts_with(['{', '$', '%', '<', '*', '«'])
        || v.starts_with("...")
        || ["none", "null", "nil", "true", "false", "undefined"]
            .iter()
            .any(|w| v.eq_ignore_ascii_case(w))
}

/// `scheme://user:password@host`.
fn in_urls(text: &str, found: &mut Vec<Range<usize>>) {
    for (i, _) in text.match_indices("://") {
        let from = i + 3;
        let auth = text[from..]
            .find(|c: char| c.is_whitespace() || "/?#\"'`<>)]".contains(c))
            .map_or(&text[from..], |n| &text[from..from + n]);
        if let Some(at) = auth.rfind('@')
            && let Some(colon) = auth[..at].find(':')
            && !filled_in(&auth[colon + 1..at])
        {
            found.push(from + colon + 1..from + at);
        }
    }
}

fn of_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_-./+=~".contains(&b)
}

/// The run of a token's characters from `i`, no `.` or `=` at its end left
/// out of a sentence's.
fn run(text: &str, i: usize) -> &str {
    let b = text.as_bytes();
    let n = b[i..].iter().take_while(|b| of_token(**b)).count();
    text[i..i + n].trim_end_matches('.')
}

/// Tokens known by their form alone.
fn tokens(text: &str, found: &mut Vec<Range<usize>>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_alphanumeric() || (i > 0 && b[i - 1].is_ascii_alphanumeric()) {
            i += 1;
            continue;
        }
        let whole = run(text, i);
        let known = PREFIXES.iter().any(|(p, least)| {
            whole.strip_prefix(p).is_some_and(|rest| {
                let n = (rest.bytes())
                    .take_while(|b| b.is_ascii_alphanumeric() || b"_-.".contains(b))
                    .count();
                n >= *least
                    && rest
                        .bytes()
                        .any(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
            })
        });
        // a JSON web token: three parts, the first two an object's base64
        let web = whole.starts_with("eyJ") && whole.matches('.').count() >= 2 && whole.len() >= 20;
        // (`=` before a value is a name's, not the token's)
        if known || web {
            let end = whole.trim_end_matches('/').len();
            found.push(i..i + end);
            i += end;
        } else {
            let word = (whole.bytes())
                .take_while(|b| b.is_ascii_alphanumeric() || b"+/".contains(b))
                .count();
            if random(&whole[..word]) {
                found.push(i..i + word);
            }
            i += word.max(1);
        }
    }
}

/// Whether a word is a key's bytes as base64: long, of three kinds of
/// character, changing from one to another all along.
fn random(word: &str) -> bool {
    if word.len() < 32 || word.len() > 512 {
        return false;
    }
    let kind = |b: u8| match b {
        b'0'..=b'9' => 0,
        b'a'..=b'z' => 1,
        b'A'..=b'Z' => 2,
        _ => 3,
    };
    let mut n = [0usize; 4];
    let mut turns = 0;
    let mut last = None;
    for k in word.bytes().map(kind) {
        n[k] += 1;
        turns += (last.is_some_and(|l| l != k)) as usize;
        last = Some(k);
    }
    // (a path has a `/` for each few letters, and its words are words; an AWS
    // secret key is 40 long, and may hold one digit)
    n[0] >= 2 - (word.len() == 40) as usize
        && n[1] >= 4
        && n[2] >= 4
        && n[3] * 12 <= word.len()
        && turns * 3 >= word.len()
}

/// `Bearer …`, `Basic …`.
fn after_words(text: &str, found: &mut Vec<Range<usize>>) {
    let low = text.to_ascii_lowercase();
    for word in ["bearer ", "basic "] {
        for (i, _) in low.match_indices(word) {
            let at = i + word.len();
            let v = run(text, at);
            let mixed = v.bytes().any(|b| b.is_ascii_digit())
                || v.bytes().skip(1).any(|b| b.is_ascii_uppercase());
            if v.len() >= 12 && mixed {
                found.push(at..at + v.len());
            }
        }
    }
}

/// The value given to a name that says it is a secret: `NAME = "…"`,
/// `name: …`, `"name": "…"`, `("NAME", "…")`, `--name …`.
fn named(text: &str, found: &mut Vec<Range<usize>>) {
    let low = text.to_ascii_lowercase();
    let (b, l) = (text.as_bytes(), low.as_bytes());
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let mut i = 0;
    while i < b.len() {
        if !ident(l[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && ident(l[i]) {
            i += 1;
        }
        let name = &low[start..i];
        if !NAMES.iter().any(|w| name.contains(w)) || PLAIN.iter().any(|w| name.contains(w)) {
            continue;
        }
        let skip = |mut j: usize, of: &[u8]| {
            while j < b.len() && of.contains(&b[j]) {
                j += 1;
            }
            j
        };
        let closed = skip(i, b"\\\"'`]");
        let quoted = closed > i;
        let mut j = skip(closed, b" \t");
        // (a type between: `token: str = "…"`)
        if b.get(j) == Some(&b':')
            && let Some(eq) = text[j..].find(['=', '\n']).map(|n| j + n)
            && b[eq] == b'='
            && text[j + 1..eq]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b" |[].".contains(&c))
            && !text[j + 1..eq].trim().is_empty()
        {
            j = eq;
        }
        let comma = quoted && b.get(j) == Some(&b',');
        let flag = name.starts_with("--") && j > i && !quoted;
        let gives = matches!(b.get(j), Some(b'=' | b':'));
        if !gives && !comma && !flag {
            continue;
        }
        if gives || comma {
            j = skip(skip(j, b"=:>,"), b" \t(");
        }
        // a string's prefix, and quotes escaped in another's
        let mut q = j;
        while q < b.len() && q < j + 2 && b"rRbBuUfF".contains(&b[q]) {
            q += 1;
        }
        q = skip(q, b"\\");
        if let Some(&c) = b.get(q).filter(|c| b"\"'`".contains(c)) {
            let from = skip(q, &[c]);
            // an empty one
            if from == q + 2 {
                i = from;
                continue;
            }
            let n = text[from..].find([c as char, '\n']);
            let v = n.map_or(&text[from..], |n| &text[from..from + n]);
            let v = v.trim_end_matches('\\');
            let sure = ["password", "passwd", "passphrase", "secret"]
                .iter()
                .any(|w| name.ends_with(w));
            let may = v.len() >= 4 && !filled_in(v) && (sure || !v.contains(' '));
            if may && (!comma || v.bytes().any(|b| b.is_ascii_digit())) {
                found.push(from..from + v.len());
            }
            i = from + v.len();
            continue;
        }
        if comma || !(flag || in_text(text, start)) {
            continue;
        }
        let n = text[j..].find(|c: char| c.is_whitespace() || "\"'`,;&)}]<>\\".contains(c));
        let v = n.map_or(&text[j..], |n| &text[j..j + n]);
        // (`os.environ["…"]`, cut at its quote: code, not a value)
        if v.len() >= 4 && !filled_in(v) && !v.contains('(') && !v.ends_with('[') {
            found.push(j..j + v.len());
        }
        i = j + v.len();
    }
}

/// Whether what is at `i` is text rather than code: within a string of its
/// line, or on a line that is no statement (`name=value` alone, `name: value`).
fn in_text(text: &str, i: usize) -> bool {
    let from = text[..i].rfind('\n').map_or(0, |n| n + 1);
    let before = &text[from..i];
    let open = |q: char| before.matches(q).count() % 2 == 1;
    if open('"') || open('\'') || open('`') {
        return true;
    }
    let line = text[from..].lines().next().unwrap_or("");
    let value = line[i - from..]
        .split_once(['=', ':'])
        .map_or("", |(_, v)| v.trim());
    // code gives a name what another name holds, or a call's answer; an
    // environment file, or a program's words, the value itself
    value.bytes().any(|b| b.is_ascii_digit())
        && !value.contains(['(', '[', '{'])
        && !before.contains('(')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> String {
        masked(text).0
    }

    #[test]
    fn every_kind_of_secret_is_masked() {
        for (text, secret) in [
            (r#"KEY="AKIAIOSFODNN7EXAMPLE""#, "AKIA"),
            (r#"password = "hunter2-very-secret""#, "hunter2"),
            (r#"password: str = "hunter2""#, "hunter2"),
            (
                r#"API_TOKEN = "ghp_abcdefghijklmnopqrstuvwxyz0123456789""#,
                "ghp_",
            ),
            (
                r#"DSN = "postgres://admin:s3cr3tpw@db.internal:5432/prod""#,
                "s3cr3tpw",
            ),
            (r#"r = "redis://:s3cr3tpw@cache:6379""#, "s3cr3tpw"),
            (
                r#"print("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIx.dozjgNryP4J3")"#,
                "eyJ",
            ),
            (
                r#"headers = {"Authorization": "Basic dXNlcjpwYXNzd29yZA=="}"#,
                "dXNl",
            ),
            (
                r#"print("sk-ant-api03-AAAABBBBCCCCDDDDEEEEFFFF")"#,
                "AAAABBBB",
            ),
            (r#"print("xoxb-1234567890-abcdefghijkl")"#, "1234567890"),
            (
                r#"print("aws_secret_access_key=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY")"#,
                "wJalr",
            ),
            (
                r#"client("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY")"#,
                "wJalr",
            ),
            (r#"os.environ["DB_PASSWORD"] = "swordfish""#, "swordfish"),
            (
                r#"env.setdefault("AWS_SECRET_ACCESS_KEY", "abc123def456")"#,
                "abc123",
            ),
            (r#"{"password": "hunter2"}"#, "hunter2"),
            (r#"json = "{\"password\": \"hunter2\"}""#, "hunter2"),
            (r#"{'secret': b'hunter2'}"#, "hunter2"),
            ("password: hunter2", "hunter2"),
            ("token=abc123def456", "abc123"),
            ("export DB_PASSWORD=hunter2", "hunter2"),
            ("mysql --password hunter2 -h db", "hunter2"),
            ("AccountKey=abcd1234efgh5678==;EndpointSuffix=x", "abcd1234"),
            (
                "SG.abcdefghijklmnopqrstuv.wxyzABCDEFGHIJKLMNOP0123456789",
                "wxyzABC",
            ),
        ] {
            let out = all(text);
            assert!(!out.contains(secret), "{text} -> {out}");
            assert!(out.contains(HIDDEN), "{text} -> {out}");
            assert_eq!(all(&out), out, "masked twice");
        }
    }

    #[test]
    fn a_secret_of_the_code_is_masked_where_it_is_printed_bare() {
        let known = values(
            "password = \"correct horse battery\"\npin_secret = \"abcd\"\nurl = \"redis://:s3cr3t.pw@cache\"\n",
        );
        assert_eq!(known, ["correct horse battery", "s3cr3t.pw"]);
        let (out, n) = masked_too(
            "as correct horse battery, by (s3cr3t.pw)\nxs3cr3t.pw abcd",
            &known,
        );
        assert_eq!(n, 2);
        assert_eq!(out, format!("as {HIDDEN}, by ({HIDDEN})\nxs3cr3t.pw abcd"));
        // (one that is named too is one)
        assert_eq!(masked_too("password: s3cr3t.pw", &known).1, 1);
        assert_eq!(masked_too("", &known), (String::new(), 0));
    }

    #[test]
    fn what_is_no_secret_stays() {
        for text in [
            r#"key = "state/latest.json""#,
            r#"print("token expired", n)"#,
            r#"token = page["NextContinuationToken"]"#,
            r#"kw["ContinuationToken"] = r["NextContinuationToken"]"#,
            r#"ContinuationToken = "abc123def456""#,
            "password = getpass.getpass()",
            "client(aws_secret_access_key=cfg.key2, region=r)",
            r#"url = f"postgres://{user}:{password}@{host}/db""#,
            r#"secret = os.environ["APP_SECRET"]"#,
            r#"    "secret": os.environ["AWS_SECRET_ACCESS_KEY"],"#,
            r#"tokens = text.split()"#,
            r#"s3.get_object(Bucket="demo-bucket", Key="in/2024/01/02/part-00000.parquet")"#,
            r#"etag = "9b2cf535f27731c974343645a3985328""#,
            r#"path = "warehouse/Sales2024/ByRegion/Part0001/Final/Report/Q3Data.csv""#,
            "https://example.com/a:b@c",
            "Basic information about the run",
            "Bearer tokens are used",
            "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----",
        ] {
            assert_eq!(all(text), text);
        }
    }

    #[test]
    fn a_private_key_goes_whole_and_its_lines_stay_counted() {
        let pem = "a\n-----BEGIN RSA PRIVATE KEY-----\nMIIEow\nIBAAKC\n-----END RSA PRIVATE KEY-----\nb\n";
        let (out, n) = masked(pem);
        assert_eq!(n, 1);
        assert!(!out.contains("MIIE") && !out.contains("IBAAKC"), "{out}");
        assert_eq!(out.lines().count(), pem.lines().count());
        let one = r#"K = "-----BEGIN PRIVATE KEY-----\nMIIEow\n-----END PRIVATE KEY-----""#;
        assert!(!all(one).contains("MIIE"));
    }

    #[test]
    fn a_secret_that_comes_in_pieces_is_masked() {
        let text = "x\npassword: hunter2\n-----BEGIN PRIVATE KEY-----\nMIIE\nIBAA\n-----END PRIVATE KEY-----\ntail é";
        for n in 1..12 {
            let mut s = Stream::default();
            let mut out = String::new();
            let chars: Vec<char> = text.chars().collect();
            for c in chars.chunks(n) {
                out.push_str(&s.push(&c.iter().collect::<String>()));
            }
            out.push_str(&s.end());
            assert_eq!(out.lines().count(), text.lines().count(), "{n}: {out}");
            for secret in ["hunter2", "MIIE", "IBAA"] {
                assert!(!out.contains(secret), "{n}: {out}");
            }
            assert!(out.starts_with("x\n") && out.ends_with("tail é"), "{out}");
            assert_eq!(s.count, 2);
        }
    }

    /// A token stays hidden, and no line is lost, whatever pieces of code
    /// and output stand before and after it (the fuzzer's, in small).
    #[test]
    fn a_token_is_masked_whatever_stands_beside_it() {
        const TOKEN: &str = "ghp_16C7e42F292c6912E7710c838347Ae178B4a";
        const OF: &[&str] = &[
            "password",
            "token",
            "secret_key",
            "=",
            ": ",
            "\"",
            "'",
            " ",
            "\n",
            "\\n",
            ",",
            "}",
            "(",
            "https://",
            "u:p@h/",
            "?X-Amz-Signature=",
            "&sig=",
            "Bearer ",
            "Authorization",
            "ghp_",
            "AKIA",
            "eyJ",
            ".",
            "aB3dE5fG7hI9jK1lM3nO5pQ7rS9tU1vW3xY5zA7b",
            "hunter2",
            "é",
            "«hidden»",
            "«",
            "»",
            "-----BEGIN PRIVATE KEY-----",
            "-----END PRIVATE KEY-----",
            "MIIEow",
            "os.environ[",
            "None",
            "--",
            "\r",
        ];
        let mut x = 7_u64;
        for _ in 0..40_000 {
            let mut some = || {
                let mut text = String::new();
                for _ in 0..6 {
                    x = x
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    text.push_str(OF[(x >> 33) as usize % OF.len()]);
                }
                text
            };
            let text = format!("{} {TOKEN} {}", some(), some());
            let (out, n) = masked(&text);
            assert!(n > 0 && !out.contains(TOKEN), "{text:?} as {out:?}");
            assert_eq!(
                out.matches('\n').count(),
                text.matches('\n').count(),
                "{text:?}"
            );
        }
    }
}
