use super::*;

/// Checksums a store that is not AWS refused (`obs.checksum`): the AWS
/// SDKs of 2025 on (boto3 1.36, Java 2.30, Go v2, JS v3) add a CRC to every
/// upload unasked, which a store that does not know the header, or the
/// trailer it is sent in, answers 400 or 501. Only an upload's
/// ([`upload`]): an operation that requires a checksum (DeleteObjects, a
/// bucket's lifecycle) sends one whatever the setting, and a 501 of one is
/// the store not having the operation (37.0: a warning whose fix changed
/// nothing). Not a request sonde answered in the store's place, nor one to
/// AWS.
pub(super) fn checksum(ctx: &Ctx, _: &mut Claims, out: &mut Vec<Observation>) {
    let refused: Vec<&Record> = ctx
        .records
        .iter()
        .filter(|r| matches!(r.status, Some(400) | Some(501)) && !sondes_fault(r))
        .filter(|r| upload(r))
        .filter(|r| !crate::profile::is_aws(&r.rare().url))
        .filter(|r| crate::profile::checksums_of(r).next().is_some())
        .filter(|r| r.status == Some(501) || about_checksums(r))
        .collect();
    let Some(first) = refused.first() else {
        return;
    };
    let n = refused.len();
    let alg = crate::profile::checksums_of(first)
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let code = crate::episode::code_of(first)
        .map(str::to_string)
        .unwrap_or_else(|| first.status.unwrap_or_default().to_string());
    out.push(
        warn(
            p(
                "obs.checksum",
                &[
                    ("n", n.to_string()),
                    ("s", plural(n)),
                    ("alg", alg),
                    ("code", code),
                ],
            ),
            ctx.of_records(&mut refused.iter().map(|r| r.id)),
        )
        .weigh(n, 0, ctx.total),
    );
}

/// Whether a request uploads a body the SDK checksums unasked (its
/// `when_supported` setting): a PUT of an object or of a part, an upload's
/// completion, a browser form's POST.
fn upload(r: &Record) -> bool {
    matches!(
        r.kind.as_str(),
        "PutObject" | "UploadPart" | "CompleteMultipartUpload" | "PostObject"
    )
}

/// Whether a 400's answer is about what carries a checksum: a code that
/// only a checksum or the body's digest earns, or one any bad request may
/// earn (`InvalidArgument`, `InvalidRequest`) with its message naming the
/// checksum, the trailer, the chunked body, the CRC or the content's
/// SHA-256; any other answer whose message names them.
fn about_checksums(r: &Record) -> bool {
    const CODES: &[&str] = &[
        "NotImplemented",
        "BadDigest",
        "InvalidDigest",
        "XAmzContentSHA256Mismatch",
    ];
    if crate::episode::code_of(r).is_some_and(|c| CODES.contains(&c)) {
        return true;
    }
    r.rare().error_body.as_deref().is_some_and(|b| {
        let b = b.to_ascii_lowercase();
        [
            "checksum",
            "trailer",
            "chunked",
            "crc",
            "content-sha256",
            "contentsha256",
        ]
        .iter()
        .any(|w| b.contains(w))
    })
}
