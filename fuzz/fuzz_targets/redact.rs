//! Redaction of what others wrote (an imported HAR's bodies and headers, a
//! store's error): never a panic, and redacting what it made changes
//! nothing, the one proof a value was redacted (security.md).
#![no_main]

use reqlog::redact::{redact_header, redact_text, redact_url};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let once = redact_text(&text);
    assert_eq!(redact_text(&once), once, "a body redacted twice");
    let once = redact_url(&text);
    assert_eq!(redact_url(&once), once, "a URL redacted twice");
    for name in ["authorization", "x-amz-security-token", "cookie"] {
        let once = redact_header(name, &text);
        assert_eq!(redact_header(name, &once), once, "{name} redacted twice");
    }
});
