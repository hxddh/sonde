//! Masks secrets in headers, URLs and text.
//!
//! What is masked:
//! - `Authorization`: the signature is replaced, the access key id shortened
//!   to its first four and last two characters; the scope and the signed
//!   header list stay (they are what one diagnoses);
//! - `x-amz-security-token`, `x-amz-s3session-token` (S3 Express), the
//!   SSE-C key headers, `Cookie`, `Proxy-Authorization`,
//!   `x-amz-copy-source-server-side-encryption-customer-key`, and any
//!   header whose name says it holds a credential (`X-Api-Key`,
//!   `X-Auth-Token`, `*secret*`, `*password*`, `*cookie*`: 41.0);
//! - presign query parameters: `X-Amz-Signature`, `X-Amz-Security-Token`,
//!   `X-Amz-Credential` (its key id), SigV2's `Signature` and `AWSAccessKeyId`;
//! - the same names when they appear inside text, in any case, and what an
//!   error body echoes of a signature: `<SignatureProvided>`,
//!   `<StringToSign>` and `<CanonicalRequest>` (it holds signed headers'
//!   values) with their `…Bytes` twins whole, `<AWSAccessKeyId>` shortened;
//!   a session's credentials (`<SessionToken>`, `<SecretAccessKey>`,
//!   `<AccessKeyId>`).

pub const MASK: &str = "«redacted»";

const SECRET_HEADERS: &[&str] = &[
    "x-amz-security-token",
    "x-amz-s3session-token",
    "x-amz-server-side-encryption-customer-key",
    "x-amz-copy-source-server-side-encryption-customer-key",
    "cookie",
    "set-cookie",
    "proxy-authorization",
    "x-amz-content-sha256-secret",
];

const SECRET_QUERY: &[&str] = &[
    "x-amz-signature",
    "x-amz-security-token",
    "x-amz-s3session-token",
    "signature",
];

/// Shortens an access key id: `AKIAIOSFODNN7EXAMPLE` → `AKIA…LE`.
pub fn mask_key_id(id: &str) -> String {
    // (a mask is masked as it is: redacting twice changes nothing)
    if id == MASK {
        return MASK.to_string();
    }
    let chars: Vec<char> = id.chars().collect();
    if chars.len() <= 6 {
        return MASK.to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 2..].iter().collect();
    format!("{head}…{tail}")
}

/// What a header's name holds when its value is a credential of some
/// service other than S3's (a gateway's key, an app's token, a session's
/// cookie): a HAR of a browser app or a gateway in front of a store carries
/// them (41.0, D-4). Matched anywhere in the name, in any case.
const SECRET_IN_NAME: &[&str] = &[
    "api-key",
    "api_key",
    "apikey",
    "access-key",
    "private-key",
    "token",
    "secret",
    "password",
    "passwd",
    "cookie",
    "authorization",
    "credential",
    "session-id",
    "subscription-key",
    "x-auth",
];

/// Whether a header's value is a secret, whole: the S3 headers that carry
/// one ([`SECRET_HEADERS`]), and any whose name says it holds a credential
/// ([`SECRET_IN_NAME`]). `Authorization` itself is redacted in part
/// ([`redact_authorization`]).
fn secret_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SECRET_HEADERS.contains(&lower.as_str())
        || (lower != "authorization" && SECRET_IN_NAME.iter().any(|s| lower.contains(s)))
}

/// Redacts one header value given its name.
pub fn redact_header(name: &str, value: &str) -> String {
    if name.eq_ignore_ascii_case("authorization") {
        return redact_authorization(value);
    }
    if secret_header(name) {
        return MASK.to_string();
    }
    value.to_string()
}

/// Whether [`redact_header`] would leave the value as it is, without
/// making it: what a record already redacted is asked on its way to a file.
pub fn header_is_redacted(name: &str, value: &str) -> bool {
    if name.eq_ignore_ascii_case("authorization") {
        // a mask somewhere in it is no proof the signature is gone
        return redact_authorization(value) == value;
    }
    value == MASK || !secret_header(name)
}

/// Whether [`redact_query_value`] would leave the value as it is.
pub fn query_value_is_redacted(name: &str, value: &str) -> bool {
    if SECRET_QUERY.iter().any(|q| name.eq_ignore_ascii_case(q)) {
        return value == MASK;
    }
    if name.eq_ignore_ascii_case("x-amz-credential") || name.eq_ignore_ascii_case("awsaccesskeyid")
    {
        return redact_query_value(name, value) == value;
    }
    true
}

/// `AWS4-HMAC-SHA256 Credential=AKID/20150830/us-east-1/s3/aws4_request,
/// SignedHeaders=host;x-amz-date, Signature=abc` keeps everything but the
/// signature and most of the key id. Unknown schemes are masked whole.
/// Redacting what it made changes nothing: each part keeps its own mask.
pub fn redact_authorization(value: &str) -> String {
    // (the scheme ends at any white space, a tab too, or at a comma: the
    // proxy admits `AWS4-HMAC-SHA256,Signature=…`, so it is read so here)
    let Some((scheme, rest)) = value
        .split_once(|c: char| c.is_ascii_whitespace() || c == ',')
        .map(|(s, r)| {
            (
                s,
                r.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ','),
            )
        })
    else {
        return MASK.to_string();
    };
    if scheme.starts_with("AWS4-") {
        // parameters are parted by commas, or by white space alone (as the
        // proxy reads them): each word is looked at, so no signature is
        // kept for following another parameter without a comma
        let parts: Vec<String> = rest
            .split(',')
            .map(|p| {
                p.split_ascii_whitespace()
                    .map(|w| {
                        if let Some(cred) = w.strip_prefix("Credential=") {
                            let (id, scope) = cred.split_once('/').unwrap_or((cred, ""));
                            format!("Credential={}/{}", mask_key_id(id), scope)
                        } else if w.starts_with("Signature=") {
                            format!("Signature={MASK}")
                        } else {
                            w.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        format!("{scheme} {}", parts.join(", "))
    } else if scheme == "AWS" {
        // SigV2: `AWS AKID:signature`
        let id = rest.split(':').next().unwrap_or("");
        format!("AWS {}:{MASK}", mask_key_id(id))
    } else {
        format!("{scheme} {MASK}")
    }
}

/// What a credential's scope keeps encoded (`20130524/us-east-1/s3/aws4_request`
/// as it is; anything else as `%XX`).
const SCOPE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// Redacts one query parameter's value.
pub fn redact_query_value(name: &str, value: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if SECRET_QUERY.contains(&lower.as_str()) {
        return MASK.to_string();
    }
    if lower == "x-amz-credential" {
        let decoded = percent_encoding::percent_decode_str(value).decode_utf8_lossy();
        let (id, scope) = decoded.split_once('/').unwrap_or((&decoded, ""));
        // the scope written back encoded as it came: decoded, `%26` would be
        // a parameter of its own, `%3C` a tag (and redacting again would
        // change it)
        let scope = percent_encoding::utf8_percent_encode(scope, SCOPE).to_string();
        return format!("{}/{}", mask_key_id(id), scope);
    }
    if lower == "awsaccesskeyid" {
        // masked as the id it is, not its escapes (`%3C%3C…` read twice grew)
        return mask_key_id(&percent_encoding::percent_decode_str(value).decode_utf8_lossy());
    }
    value.to_string()
}

/// A URL without the password of its authority (`https://me:pw@host/…`
/// is `https://me@host/…`), as "Copy as curl" writes it.
fn without_password(raw: &str) -> std::borrow::Cow<'_, str> {
    // the authority of a URL that starts with its scheme only (`s3://…` in
    // a query value is a value)
    if let Some(i) = raw.find("://")
        && i > 0
        && raw[..i]
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'))
    {
        let rest = &raw[i + 3..];
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if let Some((info, _)) = rest[..end].rsplit_once('@')
            && let Some((user, _)) = info.split_once(':')
        {
            return format!("{}{user}{}", &raw[..i + 3], &rest[info.len()..]).into();
        }
    }
    raw.into()
}

/// Redacts the query of a URL, keeping its shape, and the password of its
/// authority.
pub fn redact_url(raw: &str) -> String {
    // to a fixpoint, as text is ([`redact_text`]): redacting what this made
    // changes nothing
    let mut out = redact_url_once(raw);
    for _ in 0..4 {
        let again = redact_url_once(&out);
        if again == out {
            break;
        }
        out = again;
    }
    out
}

fn redact_url_once(raw: &str) -> String {
    let raw = &*without_password(raw);
    let Some((base, query)) = raw.split_once('?') else {
        return raw.to_string();
    };
    let (query, fragment) = match query.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (query, None),
    };
    let parts: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => {
                let decoded_k = percent_encoding::percent_decode_str(k).decode_utf8_lossy();
                let red = redact_query_value(&decoded_k, v);
                if red == v {
                    pair.to_string()
                } else {
                    let encode = |t: &str| {
                        percent_encoding::utf8_percent_encode(t, percent_encoding::NON_ALPHANUMERIC)
                            .to_string()
                    };
                    // a credential's scope is written encoded already
                    // ([`redact_query_value`]): its key id alone is encoded
                    // here (34.5.1 encoded the scope twice, and a `%` in it
                    // grew a `25` each time it was redacted)
                    let enc = match red.split_once('/') {
                        Some((id, scope)) if decoded_k.eq_ignore_ascii_case("x-amz-credential") => {
                            format!("{}/{scope}", encode(id))
                        }
                        _ => encode(&red),
                    };
                    // keep the mask readable: it never needs to round-trip
                    let enc = if red.contains(MASK) { red.clone() } else { enc };
                    format!("{k}={enc}")
                }
            }
            None => pair.to_string(),
        })
        .collect();
    let mut out = format!("{base}?{}", parts.join("&"));
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Masks secrets that services echo in error bodies (SignatureDoesNotMatch
/// returns the string to sign, the signature provided, the key id and the
/// canonical request, which holds every signed header's value: a session
/// token, an SSE-C key), and presign parameters anywhere in the text. An
/// element cut open (a body cut at its limit) is masked to the end.
pub fn redact_text(text: &str) -> String {
    // once more until nothing changes (a few passes at most): a malformed
    // body (a tag's attribute holding `>`, an element in an element) can
    // read otherwise once part of it is masked, and redacting what this
    // made must change nothing (security.md; fuzz finds, 34.6.0)
    let mut out = redact_text_once(text);
    for _ in 0..4 {
        let again = redact_text_once(&out);
        if again == out {
            break;
        }
        out = again;
    }
    out
}

fn redact_text_once(text: &str) -> String {
    let mut out = text.to_string();
    for tag in [
        "SignatureProvided",
        "StringToSign",
        "StringToSignBytes",
        "CanonicalRequest",
        "CanonicalRequestBytes",
        "Signature",
        "SecurityToken",
        "SessionToken",
        "SecretAccessKey",
        "Token",
        "Token-0",
    ] {
        out = replace_element(&out, tag, |_| MASK.to_string());
    }
    for tag in ["AWSAccessKeyId", "AccessKeyId"] {
        out = replace_element(&out, tag, mask_key_id);
    }
    let out = redact_url_passwords(&out);
    redact_parameters(&out)
}

/// Masks `scheme://user:password@host` passwords anywhere in free text (such
/// as transport error messages echoing a configured endpoint URL).
fn redact_url_passwords(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("://") {
        let after_scheme = pos + 3;
        out.push_str(&rest[..after_scheme]);
        rest = &rest[after_scheme..];
        let auth_end = rest
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(c, '/' | '?' | '#' | '"' | '\'' | '<' | '>' | ')' | ']')
            })
            .unwrap_or(rest.len());
        let auth = &rest[..auth_end];
        if let Some(at) = auth.rfind('@')
            && let Some(colon) = auth[..at].find(':')
        {
            out.push_str(&auth[..=colon]);
            out.push_str(MASK);
            out.push_str(&auth[at..]);
            rest = &rest[auth_end..];
        }
    }
    out.push_str(rest);
    out
}

/// Presign parameters in text (a URL, a canonical query line, either in
/// XML with `&amp;`), any case: each value redacted as a query's is.
fn redact_parameters(text: &str) -> String {
    let b = text.as_bytes();
    let starts = |c: u8| c.is_ascii_whitespace() || b"?&;\"'>(".contains(&c);
    let ends = |c: u8| c.is_ascii_whitespace() || b"&#<>\"'".contains(&c);
    let mut out = String::with_capacity(text.len());
    let (mut i, mut copied) = (0, 0);
    while i < b.len() {
        if !(b[i].is_ascii_alphabetic() && (i == 0 || starts(b[i - 1]))) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-' || b[j] == b'_') {
            j += 1;
        }
        if j < b.len() && b[j] == b'=' {
            let mut k = j + 1;
            while k < b.len() && !ends(b[k]) {
                k += 1;
            }
            let (name, value) = (&text[i..j], &text[j + 1..k]);
            let mut red = redact_query_value(name, value);
            // a credential's key id is written decoded: what would end the
            // value in text (a line break, a space, `&`) or be read as an
            // escape (`%`) is written encoded, so redacting again reads the
            // same value (a fuzz find, 34.6.0)
            if name.eq_ignore_ascii_case("x-amz-credential")
                && let Some((id, scope)) = red.split_once('/')
            {
                red = format!("{}/{scope}", text_safe(id));
            } else if name.eq_ignore_ascii_case("awsaccesskeyid") {
                red = text_safe(&red);
            }
            if red != value {
                out.push_str(&text[copied..j + 1]);
                out.push_str(&red);
                copied = k;
            }
            i = k;
        } else {
            i = j;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// `t` with what would end a parameter's value in text, or start an
/// escape, as `%XX`; the rest (a mask's `…`) as it is.
fn text_safe(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if c.is_ascii_control() || c.is_ascii_whitespace() || "&#<>\"'%/".contains(c) {
            out.push_str(&format!("%{:02X}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// Each element `tag` in `text`, its content given to `f`: as written, with
/// a namespace's prefix (`<sts:SessionToken>`) or attributes
/// (`<SessionToken xmlns="…">`), and its end tag of the same name.
fn replace_element(text: &str, tag: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((start, name, open_len)) = open_tag(rest, tag) {
        let after = &rest[start + open_len..];
        out.push_str(&rest[..start + open_len]);
        let close = format!("</{name}>");
        let Some(end) = after.find(&close) else {
            // cut open: nothing after it is known not to be the secret
            // (what is there already is a mask, perhaps itself cut)
            // (a record's body cut at its limit ends with its mark)
            let kept = after
                .strip_suffix(crate::record::TRUNCATED)
                .unwrap_or(after);
            out.push_str(if MASK.starts_with(kept) { after } else { MASK });
            return out;
        };
        let inner = &after[..end];
        // (each `f` leaves its own mask as it is: a `…` in a value is no
        // proof it was redacted, a metadata value may hold one)
        out.push_str(&f(inner));
        out.push_str(&close);
        rest = &after[end + close.len()..];
    }
    out.push_str(rest);
    out
}

/// The first start tag of element `tag` in `text` that holds content (not
/// `<tag/>`): where it starts, its name as written (with any prefix), and
/// how long it is. A tag cut before its `>` is none: what follows it is
/// not yet the element's.
fn open_tag<'a>(text: &'a str, tag: &str) -> Option<(usize, &'a str, usize)> {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find('<').map(|i| from + i) {
        from = i + 1;
        let n = b[i + 1..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':'))
            .count();
        let name = &text[i + 1..i + 1 + n];
        let local = match name.rsplit_once(':') {
            Some((prefix, local)) if !prefix.is_empty() && !prefix.contains(':') => local,
            Some(_) => continue,
            None => name,
        };
        if local != tag {
            continue;
        }
        let after = i + 1 + n;
        match b.get(after) {
            Some(b'>') => return Some((i, name, n + 2)),
            Some(c) if c.is_ascii_whitespace() => {
                // the tag ends at the first `>` outside a quoted value: a
                // `/>` inside one (`note="a/>b"`) neither ends it nor makes
                // it empty; a quote left open is read up to the first `>`,
                // as an element that holds content (masked, not passed over)
                let mut quote = None;
                let unquoted = b[after..].iter().position(|&c| match quote {
                    Some(q) => {
                        if c == q {
                            quote = None;
                        }
                        false
                    }
                    None if c == b'"' || c == b'\'' => {
                        quote = Some(c);
                        false
                    }
                    None => c == b'>',
                });
                let close = match unquoted {
                    Some(k) => after + k,
                    None => text[after..].find('>')? + after,
                };
                if unquoted.is_some() && b[close - 1] == b'/' {
                    continue;
                }
                return Some((i, name, close + 1 - i));
            }
            _ => continue,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The proxy admits a comma right after the scheme: the signature and
    /// the key id after it are masked as after a space.
    #[test]
    fn an_authorization_with_a_comma_after_its_scheme_keeps_no_signature() {
        let sig = "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41";
        for value in [
            format!(
                "AWS4-HMAC-SHA256,Signature={sig}, Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host"
            ),
            format!(
                "AWS4-HMAC-SHA256,Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host, Signature={sig}"
            ),
        ] {
            let r = redact_header("Authorization", &value);
            assert!(
                !r.contains(sig) && !r.contains("AKIAIOSFODNN7EXAMPLE"),
                "{r}"
            );
            assert_eq!(redact_header("Authorization", &r), r);
        }
    }

    /// A `/>` in a quoted attribute value is not the end of the tag.
    #[test]
    fn a_quoted_end_in_an_attribute_does_not_end_the_tag() {
        let body = r#"<SessionToken note="a/>b">FQoGsecret</SessionToken><SecretAccessKey a='x/>'>wJalrXUtnFEMI</SecretAccessKey>"#;
        let r = redact_text(body);
        assert!(
            !r.contains("FQoGsecret") && !r.contains("wJalrXUtnFEMI"),
            "{r}"
        );
        assert_eq!(redact_text(&r), r);
        for benign in ["<SessionToken/>", "<SessionToken a=\"b\"/>x"] {
            assert_eq!(redact_text(benign), benign);
        }
    }

    /// A credential's scope is written back encoded: a `%26` or `%3C` in it
    /// is no parameter or tag of its own, and redacting again changes
    /// nothing (found by the redaction fuzz target).
    #[test]
    fn a_credentials_scope_stays_encoded() {
        for raw in [
            "http://h/?X-Amz-Credential=a%2F%26Signature%3Dz",
            "http://h/?X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request",
            // a `%` in the scope (the fuzz target's find on its first run, 34.6.0)
            "http+://l.s3.amazonaws.com/t/a?X-Amz-Credential=%3AKIA%E2%80%A6om%2Ft%2Fa%253FX%2DAmz&X-Amom/tz=1",
            "http://h/?X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F2013%25%2541%2Fs3",
            // a SigV2 key id of escapes (the 34.6.0 review's find)
            "http://h/?AWSAccessKeyId=%3C%3C%3C%3C%3C%3C%3C%3C",
            "http://h/?AWSAccessKeyId=<<<<<<<<",
        ] {
            let once = redact_url(raw);
            assert!(!once.contains("&Signature"), "{once}");
            assert_eq!(redact_url(&once), once);
        }
        for text in [
            "X-Amz-Credential=ab%2F%20Signature=s",
            "X-Amz-Credential=ab%2F%3CToken%3Ex",
            // a key id that decodes to a line break (the fuzz target's second find)
            "htt\u{10}\0\0\u{fffd}\0\0WS4-?X-Amz-Credential=%0A\u{1}\0\0s\u{fffd}%2-Tok\u{fffd}n-Amz-edentibl`=KAI1A%2-$F1=1",
            "x X-Amz-Credential=AK%20IA%26XYZ%25Q%2Fscope y",
            // an element whose tag's attribute holds `<` and `>` (a third find)
            "<\0\u{1}\0\u{2}<AWSAccessKeyId\n\0csMP\0\0\0\0\"SigVAWS<\0\0\0\0\0>\"\0\0\0\0'\u{fffd}\0c\0\0\0\0\0\0'%\0\0\u{7}\"SigVAW\u{fffd}4AW)\0\0\0\0\u{fffd}><AWSAccec/Cod<e>ode><AWSAccessKeyId>AE</AWSAccessKeyId>\u{fffd}AWo<AWSAcces\0ec/ec\0OOOOOOOOOOH?tp\x001\0OOO\u{fffd}OOOOOOOOOOOOOOOOOOOOOOOOOOs<Err:",
        ] {
            let once = redact_text(text);
            assert_eq!(redact_text(&once), once, "{text} -> {once}");
        }
    }

    /// A URL's password is dropped, its user and the rest kept.
    #[test]
    fn a_urls_password_is_dropped() {
        assert_eq!(
            redact_url("https://me:hunter2@lake.s3.amazonaws.com/k?prefix=a"),
            "https://me@lake.s3.amazonaws.com/k?prefix=a"
        );
        assert_eq!(redact_url("https://me:hunter2@h/k"), "https://me@h/k");
        for kept in [
            "https://h/a@b",
            "https://me@h/k",
            "/bucket/a:b@c",
            "/b/k?prefix=s3://u:p@h",
        ] {
            assert_eq!(redact_url(kept), kept);
        }
    }

    const AUTH: &str = "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41";

    #[test]
    fn authorization_keeps_scope_drops_signature() {
        let r = redact_header("Authorization", AUTH);
        assert!(!r.contains("f0e8bdb8"));
        assert!(!r.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(r.contains("AKIA…LE/20130524/us-east-1/s3/aws4_request"));
        assert!(r.contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date"));
        assert!(r.contains(&format!("Signature={MASK}")));
        // idempotent
        assert_eq!(redact_header("authorization", &r), r);
    }

    #[test]
    fn sigv2_and_unknown_schemes() {
        assert_eq!(
            redact_header(
                "Authorization",
                "AWS AKIAIOSFODNN7EXAMPLE:frJIUN8DYpKDtOLCwo//yllqDzg="
            ),
            format!("AWS AKIA…LE:{MASK}")
        );
        assert_eq!(
            redact_header("authorization", "Bearer abc.def"),
            format!("Bearer {MASK}")
        );
        assert_eq!(redact_header("authorization", "garbage"), MASK);
    }

    #[test]
    fn secret_headers() {
        for h in [
            "x-amz-security-token",
            "X-Amz-Security-Token",
            "x-amz-server-side-encryption-customer-key",
            "Cookie",
        ] {
            assert_eq!(redact_header(h, "secretvalue"), MASK, "{h}");
        }
        assert_eq!(
            redact_header("x-amz-server-side-encryption-customer-key-MD5", "md5"),
            "md5"
        );
        assert_eq!(
            redact_header("x-amz-date", "20130524T000000Z"),
            "20130524T000000Z"
        );
        // any service's credential, by what its name says (41.0, D-4)
        for h in [
            "X-Api-Key",
            "x-goog-api-key",
            "Ocp-Apim-Subscription-Key",
            "X-Auth-Token",
            "x-csrf-token",
            "X-Amzn-Remapped-Authorization",
            "x-client-secret",
            "x-db-password",
            "Set-Cookie2",
            "x-session-id",
            "X-Upstream-Credentials",
        ] {
            assert_eq!(redact_header(h, "secretvalue"), MASK, "{h}");
            assert!(!header_is_redacted(h, "secretvalue"), "{h}");
            assert!(header_is_redacted(h, MASK), "{h}");
        }
        // what an analysis reads, and the ids of a key no one can use, stay
        for (h, v) in [
            (
                "x-amz-server-side-encryption-aws-kms-key-id",
                "arn:aws:kms:k",
            ),
            ("x-amz-server-side-encryption-customer-key-MD5", "md5"),
            ("user-agent", "Boto3/1.45"),
            ("amz-sdk-invocation-id", "1-2"),
            ("x-amz-copy-source", "b/k"),
            ("range", "bytes=0-9"),
            ("x-amz-storage-class", "STANDARD"),
            ("content-md5", "abc"),
        ] {
            assert_eq!(redact_header(h, v), v, "{h}");
            assert!(header_is_redacted(h, v), "{h}");
        }
    }

    #[test]
    fn presigned_url() {
        let url = "https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&X-Amz-Expires=86400&X-Amz-SignedHeaders=host&X-Amz-Security-Token=FQoGZXIvYXdzEJr&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404";
        let r = redact_url(url);
        assert!(!r.contains("aeeed9bb"), "{r}");
        assert!(!r.contains("FQoGZXIvYXdzEJr"), "{r}");
        assert!(!r.contains("AKIAIOSFODNN7EXAMPLE"), "{r}");
        assert!(r.contains("X-Amz-Expires=86400"));
        assert!(r.contains("X-Amz-Date=20130524T000000Z"));
        assert_eq!(redact_url(&r), r, "idempotent");
        assert_eq!(redact_url("https://h/b/k"), "https://h/b/k");
        let v2 = redact_url(
            "https://h/b/k?AWSAccessKeyId=AKIAIOSFODNN7EXAMPLE&Expires=1&Signature=abc%2B",
        );
        assert!(
            !v2.contains("abc%2B") && !v2.contains("AKIAIOSFODNN7EXAMPLE"),
            "{v2}"
        );
    }

    #[test]
    fn error_bodies() {
        let body = "<Error><Code>SignatureDoesNotMatch</Code><AWSAccessKeyId>AKIAIOSFODNN7EXAMPLE</AWSAccessKeyId><StringToSign>AWS4-HMAC-SHA256\n20130524T000000Z</StringToSign><SignatureProvided>deadbeef</SignatureProvided><StringToSignBytes>41 57</StringToSignBytes><RequestId>R1</RequestId></Error>";
        let r = redact_text(body);
        assert!(!r.contains("deadbeef"));
        assert!(!r.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(r.contains("<RequestId>R1</RequestId>"));
        assert!(r.contains("<Code>SignatureDoesNotMatch</Code>"));
        assert_eq!(redact_text(&r), r);
    }

    /// S3's answer to a request signed wrong, as it comes: the canonical
    /// request echoes every signed header's value.
    const MISMATCH: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>SignatureDoesNotMatch</Code><Message>The request signature we calculated does not match the signature you provided. Check your key and signing method.</Message><AWSAccessKeyId>ASIAIOSFODNN7EXAMPLE</AWSAccessKeyId><StringToSign>AWS4-HMAC-SHA256\n20130524T000000Z\n20130524/us-east-1/s3/aws4_request\n7344ae5b7ee6c3e7e6b0fe0640412a37625d1fbfff95c48bbb2dc43964946972</StringToSign><SignatureProvided>f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41</SignatureProvided><StringToSignBytes>41 57 53 34</StringToSignBytes><CanonicalRequest>PUT\n/b/k\nX-Amz-Credential=ASIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&amp;X-Amz-Security-Token=FQoGZXIvYXdzQUERY\nhost:b.s3.amazonaws.com\nx-amz-date:20130524T000000Z\nx-amz-security-token:FQoGZXIvYXdzHEADER\nx-amz-server-side-encryption-customer-key:c3NlLWMta2V5LXNlY3JldA==\n\nhost;x-amz-date;x-amz-security-token;x-amz-server-side-encryption-customer-key\nUNSIGNED-PAYLOAD</CanonicalRequest><CanonicalRequestBytes>50 55 54 0a 2f 62 2f 6b 0a 46 51 6f 47</CanonicalRequestBytes><RequestId>R1</RequestId><HostId>H1</HostId></Error>";

    #[test]
    fn a_signature_mismatch_keeps_nothing_it_echoes() {
        let r = redact_text(MISMATCH);
        for secret in [
            "FQoGZXIvYXdz",
            "c3NlLWMta2V5LXNlY3JldA",
            "f0e8bdb8",
            "ASIAIOSFODNN7EXAMPLE",
            "50 55 54 0a",
            // the string to sign, as its bytes beside it
            "7344ae5b7ee6c3e7",
            "41 57 53 34",
        ] {
            assert!(!r.contains(secret), "{secret} in {r}");
        }
        assert!(r.contains("<Code>SignatureDoesNotMatch</Code>"), "{r}");
        assert!(r.contains("<RequestId>R1</RequestId>"), "{r}");
        assert_eq!(redact_text(&r), r, "idempotent");
    }

    #[test]
    fn presign_parameters_in_text_in_any_case_and_any_separator() {
        for text in [
            "url\thttps://h/k?x-amz-signature=deadbeef&X-Amz-Date=1",
            "<Url>https://h/k?X-Amz-Date=1&amp;X-Amz-Signature=deadbeef&amp;X-Amz-Expires=9</Url>",
            "GET\n/k\nX-Amz-Date=1&X-Amz-Security-Token=deadbeef&X-Amz-SignedHeaders=host",
            "see\nhttps://h/k?AWSAccessKeyId=AKIAIOSFODNN7EXAMPLE&Signature=deadbeef",
        ] {
            let r = redact_text(text);
            assert!(!r.contains("deadbeef"), "{r}");
            assert!(!r.contains("AKIAIOSFODNN7EXAMPLE"), "{r}");
            assert_eq!(redact_text(&r), r, "idempotent");
        }
        let r = redact_text("q: X-Amz-Date=1&amp;X-Amz-Expires=9");
        assert_eq!(r, "q: X-Amz-Date=1&amp;X-Amz-Expires=9");
    }

    #[test]
    fn an_element_cut_open_is_masked_to_the_end() {
        let at = MISMATCH.find("x-amz-security-token:").unwrap() + 30;
        let r = redact_text(&MISMATCH[..at]);
        assert!(!r.contains("FQoG"), "{r}");
        assert_eq!(redact_text(&r), r, "idempotent");
        // a record's error body, cut at its limit inside the echo
        let pad =
            crate::record::MAX_ERROR_BODY - MISMATCH.find("x-amz-security-token:").unwrap() - 25;
        let body = format!("{}{}", " ".repeat(pad), MISMATCH);
        let mut rec = crate::Record::default();
        rec.rare_mut().error_body = Some(body);
        let rec = rec.redacted();
        let got = rec.rare().error_body.clone().unwrap();
        assert!(!got.contains("FQoG"), "{}", &got[got.len() - 200..]);
        assert!(
            got.ends_with("… (truncated)"),
            "{}",
            &got[got.len() - 200..]
        );
        assert_eq!(rec.clone().redacted(), rec, "idempotent");
    }

    /// A transport error names the URL it failed on: a presigned one's
    /// signature is masked there as anywhere.
    #[test]
    fn a_transport_errors_url_is_redacted() {
        let mut rec = crate::Record::default();
        rec.rare_mut().transport_error = Some(
            "error sending request for url (https://h/b/k?X-Amz-Credential=AKIAXYZ%2F1&X-Amz-Signature=deadbeef)".into(),
        );
        let rec = rec.redacted();
        let got = rec.rare().transport_error.clone().unwrap();
        assert!(
            !got.contains("deadbeef") && !got.contains("AKIAXYZ"),
            "{got}"
        );
        assert!(got.starts_with("error sending request for url (https://h/b/k?"));
    }

    /// 33.0's review: S3 Express signs with a session's token in a header
    /// of its own, and `CreateSession` answers with the session's keys.
    #[test]
    fn an_express_sessions_token_and_keys() {
        assert_eq!(redact_header("x-amz-s3session-token", "AgAAAsecret"), MASK);
        assert_eq!(redact_header("X-Amz-S3session-Token", "AgAAAsecret"), MASK);
        let url = redact_url(
            "https://b--usw2-az1--x-s3.s3express-usw2-az1.us-west-2.amazonaws.com/k?X-Amz-S3session-Token=AgAAAsecret&X-Amz-Expires=9",
        );
        assert!(
            !url.contains("AgAAAsecret") && url.contains("X-Amz-Expires=9"),
            "{url}"
        );
        let body = "<CreateSessionResult><Credentials><SessionToken>AgAAAsecret</SessionToken><SecretAccessKey>wJalrXUtnFEMI</SecretAccessKey><AccessKeyId>ASIAIOSFODNN7EXAMPLE</AccessKeyId><Expiration>2026-01-01T00:00:00Z</Expiration></Credentials></CreateSessionResult>";
        let r = redact_text(body);
        for secret in ["AgAAAsecret", "wJalrXUtnFEMI", "ASIAIOSFODNN7EXAMPLE"] {
            assert!(!r.contains(secret), "{secret} in {r}");
        }
        assert!(
            r.contains("<Expiration>2026-01-01T00:00:00Z</Expiration>"),
            "{r}"
        );
        assert_eq!(redact_text(&r), r, "idempotent");
        let r = redact_text(
            "x-amz-s3session-token:AgAAAsecret\nhost:h\n\nGET /?x-amz-s3session-token=AgAAAsecret&a=1",
        );
        assert!(!r.contains("=AgAAAsecret"), "{r}");
    }

    /// What a record's way into a file asks ([`crate::Record::is_redacted`])
    /// is what redacting it again would find.
    #[test]
    fn a_record_says_it_is_redacted_when_redacting_it_changes_nothing() {
        use crate::{Header, Record};
        let mut records = vec![Record::default()];
        for (name, value) in [
            ("Authorization", AUTH),
            ("authorization", "Bearer abc"),
            ("x-amz-security-token", "T"),
            ("X-Amz-S3session-Token", "T"),
            ("Cookie", "a=b"),
            ("range", "bytes=0-1"),
            ("x-amz-server-side-encryption-customer-key-MD5", "md5"),
        ] {
            let mut r = Record::default();
            r.lists_mut().request_headers =
                vec![Header::new("host", "h"), Header::new(name, value)];
            records.push(r.clone());
            let mut r = Record::default();
            r.lists_mut().response_headers = vec![Header::new(name, value)];
            records.push(r);
        }
        for (name, value) in [
            ("X-Amz-Signature", "abc"),
            ("x-amz-security-token", "abc"),
            ("Signature", "abc"),
            (
                "X-Amz-Credential",
                "AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request",
            ),
            ("AWSAccessKeyId", "AKIAIOSFODNN7EXAMPLE"),
            ("prefix", "a/"),
        ] {
            let mut r = Record::default();
            r.lists_mut().query = vec![(name.into(), value.into())];
            records.push(r);
        }
        for url in [
            "https://h/b/k",
            "https://h/b/k?versionId=1",
            "https://h/b/k?X-Amz-Signature=abc&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2Fs",
        ] {
            let mut r = Record::default();
            r.rare_mut().url = url.into();
            records.push(r);
        }
        for text in ["<Error><Code>NoSuchKey</Code></Error>", MISMATCH, "plain"] {
            let mut r = Record::default();
            r.rare_mut().error_body = Some(text.into());
            records.push(r.clone());
            r.rare_mut().request_body = Some(text.into());
            r.rare_mut().transport_error = Some(format!("url (https://h/k?Signature={text})"));
            records.push(r);
        }
        let mut secret = 0;
        for r in records {
            let redacted = r.clone().redacted();
            assert_eq!(r.is_redacted(), redacted == r, "{r:?}");
            assert!(redacted.is_redacted(), "{redacted:?}");
            secret += usize::from(!r.is_redacted());
        }
        assert!(secret >= 15, "{secret}");
    }

    #[test]
    fn short_key_ids() {
        assert_eq!(mask_key_id("abc"), MASK);
        assert_eq!(mask_key_id("minioadmin"), "mini…in");
    }

    #[test]
    fn an_ellipsis_in_a_value_is_no_mask() {
        // a metadata value with `…`, signed, echoed in a canonical request
        let body = "<Error><CanonicalRequest>PUT\n/k\n\nx-amz-meta-note:to be continued…\nx-amz-security-token:FQoGSECRET\n</CanonicalRequest><SessionToken>FQoG…realtoken</SessionToken><SecretAccessKey>wJalr…XUtn</SecretAccessKey><AccessKeyId>AKIA…XAMPLEKEY</AccessKeyId></Error>";
        let red = redact_text(body);
        for secret in ["FQoGSECRET", "realtoken", "XUtn", "XAMPLEKEY"] {
            assert!(!red.contains(secret), "{secret}: {red}");
        }
        assert_eq!(redact_text(&red), red);
    }

    #[test]
    fn a_mask_in_an_authorization_is_no_proof() {
        let value = format!("{AUTH}, X={MASK}");
        assert!(!header_is_redacted("Authorization", &value));
        let red = redact_header("Authorization", &value);
        assert!(!red.contains("f0e8bdb8"), "{red}");
        assert!(header_is_redacted("Authorization", &red));
        for v in [
            AUTH,
            "AWS AKIAIOSFODNN7EXAMPLE:sig",
            "Bearer tok",
            "tok",
            MASK,
        ] {
            let once = redact_authorization(v);
            assert_eq!(redact_authorization(&once), once, "{v}");
        }
    }

    #[test]
    fn an_element_cut_open_keeps_only_a_mask() {
        assert_eq!(redact_text("<Token>«redac"), "<Token>«redac");
        assert_eq!(redact_text("<Token>«secret"), format!("<Token>{MASK}"));
    }

    /// What the proxy admits as SigV4 (parameters parted by white space
    /// alone, a tab after the scheme) keeps no signature, and redacting
    /// it again changes nothing; the usual form reads as before.
    #[test]
    fn an_authorization_parted_by_spaces_or_tabs_keeps_no_signature() {
        let sig = "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41";
        for value in [
            format!(
                "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request SignedHeaders=host Signature={sig}"
            ),
            format!(
                "AWS4-HMAC-SHA256\tCredential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,SignedHeaders=host,Signature={sig}"
            ),
            format!(
                "AWS4-HMAC-SHA256  Credential=AKIAIOSFODNN7EXAMPLE/x, SignedHeaders=host,\tSignature={sig}"
            ),
        ] {
            let r = redact_header("Authorization", &value);
            assert!(
                !r.contains(sig) && !r.contains("AKIAIOSFODNN7EXAMPLE"),
                "{r}"
            );
            assert_eq!(redact_header("Authorization", &r), r);
            assert!(!header_is_redacted("authorization", &value));
            assert!(header_is_redacted("authorization", &r));
        }
        // the form SDKs send is written as it was
        let r = redact_header("Authorization", AUTH);
        assert_eq!(
            r,
            format!(
                "AWS4-HMAC-SHA256 Credential=AKIA…LE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature={MASK}"
            )
        );
    }

    /// A session's secrets are masked in an element with a namespace's
    /// prefix or attributes too; an element of another name, or one that
    /// holds nothing, is left as it is.
    #[test]
    fn secrets_in_prefixed_or_attributed_elements_are_masked() {
        let body = "<sts:AssumeRoleResponse xmlns:sts=\"https://sts.amazonaws.com/doc/2011-06-15/\"><sts:Credentials><sts:SessionToken>FQoGsecret</sts:SessionToken><SecretAccessKey xml:space=\"preserve\">wJalrXUtnFEMI</SecretAccessKey><sts:AccessKeyId>ASIAIOSFODNN7EXAMPLE</sts:AccessKeyId></sts:Credentials></sts:AssumeRoleResponse>";
        let r = redact_text(body);
        for secret in ["FQoGsecret", "wJalrXUtnFEMI", "ASIAIOSFODNN7EXAMPLE"] {
            assert!(!r.contains(secret), "{r}");
        }
        assert!(
            r.contains(&format!("<sts:SessionToken>{MASK}</sts:SessionToken>")),
            "{r}"
        );
        assert!(
            r.contains("<sts:AccessKeyId>ASIA…LE</sts:AccessKeyId>"),
            "{r}"
        );
        assert_eq!(redact_text(&r), r);
        for benign in [
            "<TokenCount>3</TokenCount><SessionTokens>2</SessionTokens>",
            "<SessionToken/><Key>a<Token</Key>",
            "a < Token > b",
        ] {
            assert_eq!(redact_text(benign), benign);
        }
        // an element cut open after its attributes is masked to the end
        assert_eq!(
            redact_text("<SessionToken a=\"b\">FQoG"),
            format!("<SessionToken a=\"b\">{MASK}")
        );
    }
}
