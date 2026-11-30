//! A file imported as the CLI and the app import it: streamed through a
//! spool (its JSON visitors, its line cap, its UTF-8 repair), sealed and
//! written as a run.
#![no_main]

use sonde_analysis::import::Spool;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let dir = std::env::temp_dir().join(format!("sonde-fuzz-stream-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut spool) = Spool::create(&dir)
        && spool.add_bytes(data).is_ok()
        && let Ok(sealed) = spool.seal("fuzz")
    {
        let _ = sealed.save(&dir.join("fuzz.sonde"));
    }
    let _ = std::fs::remove_dir_all(&dir);
});
