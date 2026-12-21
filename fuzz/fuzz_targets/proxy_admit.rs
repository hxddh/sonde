//! What the proxy checks of a request before it signs it again: its Host
//! (loopback, unless remote requests are taken), its SigV4 or SigV2
//! signature in a header or a presigned query, the bucket and key its Host
//! and path name, its query and a rename's source. Never a panic.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    sonde_proxy::check_request_bytes(data);
});
