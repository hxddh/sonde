//! Redaction of what others wrote (an imported HAR's bodies and headers, a
//! store's error, a program's code and output): never a panic, and redacting what it made changes
//! nothing, the one proof a value was redacted (security.md).
#![no_main]

use reqlog::redact::{redact_header, redact_text, redact_url};
use reqlog::secrets::masked;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let once = redact_text(&text);
    assert_eq!(redact_text(&once), once, "a body redacted twice");
    let once = redact_url(&text);
    assert_eq!(redact_url(&once), once, "a URL redacted twice");
    let (out, _) = masked(&text);
    let lines = |t: &str| t.matches('\n').count();
    assert_eq!(lines(&out), lines(&text), "a line lost or made");
    for name in ["authorization", "x-amz-security-token", "cookie"] {
        let once = redact_header(name, &text);
        assert_eq!(redact_header(name, &once), once, "{name} redacted twice");
    }
});
