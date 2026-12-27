//! S3's XML: every answer s3raw parses, an error's body, and a listing's
//! names as they are read going past, cut anywhere.
#![no_main]

use s3raw::xml;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let scan = |size: usize| {
        let mut s = reqlog::NameScan::new(data.len() % 2 == 0);
        data.chunks(size).for_each(|piece| s.feed(piece));
        s.finish()
    };
    let named = scan(data.len().max(1));
    // (as many pieces, the same names)
    assert_eq!(scan(7), named);
    for h in reqlog::Told::default().headers("b", &named) {
        reqlog::named(h.value.as_str()).for_each(drop);
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = xml::parse_error(text);
    let _ = xml::list_buckets(text);
    let _ = xml::list_objects_v2(text);
    let _ = xml::list_object_versions(text);
    let _ = xml::list_multipart_uploads(text);
    let _ = xml::list_parts(text);
    let _ = xml::initiate_multipart_upload(text);
    let _ = xml::complete_multipart_upload(text);
});
