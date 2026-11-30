//! What the recording policy reads of a request: its operation, from its
//! method, path, query and headers, and a batch of deletes' document,
//! read strictly. Never a panic.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let mut lines = text.lines();
    let method = lines.next().unwrap_or("");
    let path = lines.next().unwrap_or("");
    let (bucket, key) = match path.trim_start_matches('/').split_once('/') {
        Some((b, k)) => (Some(b), Some(k)),
        None if path.is_empty() => (None, None),
        None => (Some(path), None),
    };
    let query: Vec<(String, String)> = lines
        .next()
        .unwrap_or("")
        .split('&')
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (p.to_string(), String::new()),
        })
        .collect();
    let headers: Vec<(String, String)> = lines
        .by_ref()
        .take(8)
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.to_string(), v.trim().to_string()))
        .collect();
    let _ = sonde_proxy::op::classify(method, bucket, key, &query, &headers);
    let _ = reqlog::deleted_objects_strict(&lines.collect::<Vec<_>>().join("\n"));
});
