//! A command as a run keeps it, scrubbed of its secrets and named: what
//! lists, notifications and a shared page show. Never a panic.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let command = String::from_utf8_lossy(data);
    let _ = sonde_analysis::program::scrub_command(&command);
    let _ = sonde_analysis::program::ci_command(&command);
    let _ = sonde_analysis::program::program_name(&command);
    let _ = sonde_analysis::program::program_key(Some(&command));
});
