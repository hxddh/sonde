//! `aws-chunked` bodies whose chunks are signed with the client's key. The
//! proxy cannot re-sign chunks it did not produce the seed signature for, so
//! it decodes them as they arrive ([`Decoder`]) and forwards the payload
//! unsigned: as it is, or (with a trailing checksum) framed again as an
//! unsigned `aws-chunked` body that carries the client's checksum to the
//! store ([`Encoder`]). Neither holds more than a chunk.

/// The `x-amz-content-sha256` values whose body carries chunk signatures.
pub fn is_signed_streaming(content_sha256: &str) -> bool {
    content_sha256.starts_with("STREAMING-AWS4-HMAC-SHA256-PAYLOAD")
        || content_sha256.starts_with("STREAMING-AWS4-ECDSA-P256-SHA256-PAYLOAD")
}

/// A decoded body: the payload and the trailing headers (without the
/// trailer signature).
#[derive(Debug, PartialEq, Eq)]
pub struct Decoded {
    pub payload: Vec<u8>,
    pub trailers: Vec<(String, String)>,
    /// [`Decoder::chunk`].
    pub chunk: Option<usize>,
}

/// Decodes an `aws-chunked` body held whole.
pub fn decode(body: &[u8]) -> Result<Decoded, String> {
    let mut d = Decoder::default();
    let mut payload = Vec::with_capacity(body.len());
    d.feed(body, &mut payload)?;
    d.finish()?;
    Ok(Decoded {
        payload,
        chunk: d.chunk(),
        trailers: d.trailers,
    })
}

/// An `aws-chunked` body decoded a piece at a time, as it arrives.
#[derive(Debug, Default)]
pub struct Decoder {
    /// What arrived and is not read yet: part of a chunk's header, its
    /// CRLF or a trailing line (data is passed on as it comes).
    held: Vec<u8>,
    state: State,
    /// The payload's bytes read so far: what `x-amz-decoded-content-length`
    /// said they would come to, once the body has ended.
    pub decoded: u64,
    /// The trailing headers (lower-case, without the trailer signature),
    /// once the body has ended.
    pub trailers: Vec<(String, String)>,
    /// The payload its first chunk said it holds.
    first: Option<usize>,
    /// Whether another came after it.
    more: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Head,
    /// Data of the chunk still to come.
    Data(usize),
    /// The CRLF after a chunk's data.
    DataEnd,
    Trailers,
    Done,
}

/// The longest line a chunk header or a trailer may be.
const LINE_MAX: usize = 8 << 10;

impl Decoder {
    /// Reads `input`, appending the payload in it to `out`.
    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<(), String> {
        self.take(input, Some(out))
    }

    /// Reads `input` for its framing alone: the payload in it is counted
    /// ([`Decoder::decoded`]) and not kept (a body that goes on as sent).
    pub fn measure(&mut self, input: &[u8]) -> Result<(), String> {
        self.take(input, None)
    }

    fn take(&mut self, input: &[u8], mut out: Option<&mut Vec<u8>>) -> Result<(), String> {
        const AFTER: &str = "aws-chunked: bytes after its last chunk";
        // the body has ended: anything past it is no part of it, and is
        // neither kept nor sent on (a body longer than its framing says)
        if self.state == State::Done && !input.is_empty() {
            return Err(AFTER.into());
        }
        let mut buf = std::mem::take(&mut self.held);
        buf.extend_from_slice(input);
        let mut at = 0;
        let read = self.read(&buf, &mut at, &mut out);
        buf.drain(..at);
        self.held = buf;
        read?;
        if self.state == State::Done && !self.held.is_empty() {
            self.held = Vec::new();
            return Err(AFTER.into());
        }
        // (a line of LINE_MAX may be held with its CR, its LF to come)
        if self.held.len() > LINE_MAX + 1 && matches!(self.state, State::Head | State::Trailers) {
            return Err("aws-chunked: a line without CRLF".into());
        }
        Ok(())
    }

    /// Reads `buf` from `at` as far as it goes, moving `at` past what is read.
    fn read(
        &mut self,
        buf: &[u8],
        at: &mut usize,
        out: &mut Option<&mut Vec<u8>>,
    ) -> Result<(), String> {
        loop {
            let rest = &buf[*at..];
            match self.state {
                State::Done => return Ok(()),
                State::Data(left) => {
                    let n = left.min(rest.len());
                    if n == 0 {
                        return Ok(());
                    }
                    if let Some(out) = out {
                        out.extend_from_slice(&rest[..n]);
                    }
                    self.decoded += n as u64;
                    *at += n;
                    self.state = if n == left {
                        State::DataEnd
                    } else {
                        State::Data(left - n)
                    };
                }
                State::DataEnd => {
                    if rest.len() < 2 {
                        return Ok(());
                    }
                    if &rest[..2] != b"\r\n" {
                        return Err("aws-chunked: a chunk without its CRLF".into());
                    }
                    *at += 2;
                    self.state = State::Head;
                }
                State::Head | State::Trailers => {
                    const TRAILERS_MAX: usize = 64;
                    let Some(end) = rest.windows(2).position(|w| w == b"\r\n") else {
                        return Ok(());
                    };
                    // as long a line is refused whole as in pieces
                    if end > LINE_MAX {
                        return Err("aws-chunked: a line without CRLF".into());
                    }
                    let line = &rest[..end];
                    *at += end + 2;
                    if self.state == State::Trailers {
                        if line.is_empty() {
                            self.state = State::Done;
                            continue;
                        }
                        if line.contains(&b'\r') || line.contains(&b'\n') {
                            return Err("aws-chunked: bare CR or LF in trailer".into());
                        }
                        let l = String::from_utf8_lossy(line);
                        if let Some((k, v)) = l.split_once(':') {
                            let k = k.trim().to_ascii_lowercase();
                            if k != "x-amz-trailer-signature" {
                                if self.trailers.len() >= TRAILERS_MAX {
                                    return Err("aws-chunked: too many trailers".into());
                                }
                                self.trailers.push((k, v.trim().to_string()));
                            }
                        }
                        continue;
                    }
                    let head = std::str::from_utf8(line)
                        .map_err(|_| "aws-chunked: chunk header not UTF-8")?;
                    let size_hex = head.split(';').next().unwrap_or("").trim();
                    if size_hex.is_empty() || !size_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(format!("aws-chunked: chunk size {size_hex:?}"));
                    }
                    let size = usize::from_str_radix(size_hex, 16)
                        .map_err(|_| format!("aws-chunked: chunk size {size_hex:?}"))?;
                    self.state = if size == 0 {
                        State::Trailers
                    } else {
                        self.more = self.first.is_some();
                        self.first.get_or_insert(size);
                        State::Data(size)
                    };
                }
            }
        }
    }

    /// The payload each of its chunks holds (the last is as short as it
    /// comes out): what its client frames by. 0: all of it was one chunk.
    pub fn chunk(&self) -> Option<usize> {
        self.first.map(|n| if self.more { n } else { 0 })
    }

    /// Whether the body ended where it should: its last chunk read, and
    /// its trailers (or none) to their blank line.
    pub fn finish(&self) -> Result<(), String> {
        match self.state {
            State::Done => Ok(()),
            // no trailer: the last chunk is followed by one blank line, or
            // by nothing at all
            State::Trailers if self.held.is_empty() => Ok(()),
            _ => Err("aws-chunked: the body stops before its last chunk".into()),
        }
    }
}

/// A payload framed as an unsigned `aws-chunked` body
/// (`STREAMING-UNSIGNED-PAYLOAD-TRAILER`): chunks of one size, the last
/// shorter, then the trailing headers.
#[derive(Debug)]
pub struct Encoder {
    chunk: usize,
    pending: Vec<u8>,
}

impl Encoder {
    pub fn new(chunk: usize) -> Encoder {
        let chunk = chunk.max(1);
        Encoder {
            chunk,
            pending: Vec::with_capacity(chunk),
        }
    }

    fn frame(out: &mut Vec<u8>, data: &[u8]) {
        out.extend_from_slice(format!("{:x}\r\n", data.len()).as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }

    /// The whole chunks `data` completes, framed.
    pub fn push(&mut self, data: &[u8]) -> Vec<u8> {
        self.pending.extend_from_slice(data);
        let mut out = Vec::new();
        let whole = self.pending.len() / self.chunk * self.chunk;
        for c in self.pending[..whole].chunks(self.chunk) {
            Encoder::frame(&mut out, c);
        }
        self.pending.drain(..whole);
        out
    }

    /// The rest: the last chunk, the empty one, and `trailers`.
    pub fn finish(&mut self, trailers: &[(String, String)]) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.pending.is_empty() {
            Encoder::frame(&mut out, &self.pending);
            self.pending.clear();
        }
        out.extend_from_slice(b"0\r\n");
        for (k, v) in trailers {
            out.extend_from_slice(format!("{k}:{v}\r\n").as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        out
    }

    /// Checked variant of [`Encoder::len`]: `None` on overflow or `chunk == 0`.
    pub fn checked_len(decoded: u64, chunk: u64, trailers: &[(usize, usize)]) -> Option<u64> {
        if chunk == 0 {
            return None;
        }
        let framed = |n: u64| -> Option<u64> {
            (format!("{n:x}").len() as u64)
                .checked_add(2)?
                .checked_add(n)?
                .checked_add(2)
        };
        let (whole, rest) = (decoded / chunk, decoded % chunk);
        let mut total = whole.checked_mul(framed(chunk)?)?;
        if rest > 0 {
            total = total.checked_add(framed(rest)?)?;
        }
        total = total.checked_add(3)?;
        for &(k, v) in trailers {
            let line = (k as u64)
                .checked_add(1)?
                .checked_add(v as u64)?
                .checked_add(2)?;
            total = total.checked_add(line)?;
        }
        total.checked_add(2)
    }

    /// The length of a payload of `decoded` bytes framed in chunks of
    /// `chunk`, with trailers of these name and value lengths.
    pub fn len(decoded: u64, chunk: u64, trailers: &[(usize, usize)]) -> u64 {
        Self::checked_len(decoded, chunk, trailers).unwrap_or(u64::MAX)
    }
}

/// How long a checksum header's value is (base64 of the digest), by its
/// name: what an [`Encoder`]'s length needs before the value arrives.
pub fn checksum_len(name: &str) -> Option<usize> {
    s3raw::checksum::Algorithm::from_header(name).map(|a| a.header_len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_chunks_and_trailer() {
        let sig = "a".repeat(64);
        let body = format!(
            "5;chunk-signature={sig}\r\nhello\r\n6;chunk-signature={sig}\r\n world\r\n0;chunk-signature={sig}\r\nx-amz-checksum-crc32:AAAAAA==\r\nx-amz-trailer-signature:{sig}\r\n\r\n"
        );
        let d = decode(body.as_bytes()).unwrap();
        assert_eq!(d.payload, b"hello world");
        assert_eq!(
            d.trailers,
            vec![("x-amz-checksum-crc32".into(), "AAAAAA==".into())]
        );
    }

    #[test]
    fn without_trailer() {
        let d = decode(b"3;chunk-signature=x\r\nabc\r\n0;chunk-signature=y\r\n\r\n").unwrap();
        assert_eq!(d.payload, b"abc");
        assert!(d.trailers.is_empty());
    }

    #[test]
    fn a_chunk_size_near_the_largest_number_is_an_error_not_a_panic() {
        for size in ["ffffffffffffffff", "fffffffffffffffe", "7fffffffffffffff"] {
            let body = format!("{size};chunk-signature=x\r\nabc\r\n0\r\n\r\n");
            assert!(decode(body.as_bytes()).is_err(), "{size}");
        }
    }

    /// Read a byte at a time or whole, a body decodes the same.
    #[test]
    fn decoded_as_it_arrives_in_pieces_of_any_size() {
        let sig = "a".repeat(64);
        let body = format!(
            "5;chunk-signature={sig}\r\nhello\r\n6;chunk-signature={sig}\r\n world\r\n0;chunk-signature={sig}\r\nx-amz-checksum-crc32:AAAAAA==\r\nx-amz-trailer-signature:{sig}\r\n\r\n"
        );
        for piece in [1, 2, 3, 7, 64, body.len()] {
            let mut d = Decoder::default();
            let mut out = Vec::new();
            for p in body.as_bytes().chunks(piece) {
                d.feed(p, &mut out).unwrap();
            }
            d.finish().unwrap();
            assert_eq!(out, b"hello world", "pieces of {piece}");
            assert_eq!(
                d.trailers,
                vec![("x-amz-checksum-crc32".into(), "AAAAAA==".into())]
            );
        }
        // without a trailer, and cut short
        let mut d = Decoder::default();
        let mut out = Vec::new();
        d.feed(
            b"3;chunk-signature=x\r\nabc\r\n0;chunk-signature=y\r\n\r\n",
            &mut out,
        )
        .unwrap();
        assert!(d.finish().is_ok() && out == b"abc");
        let mut d = Decoder::default();
        d.feed(b"10;chunk-signature=x\r\nabc", &mut out).unwrap();
        assert!(d.finish().is_err());
        assert!(
            Decoder::default()
                .feed(b"3;chunk-signature=x\r\nabcXY", &mut out)
                .is_err()
        );
    }

    /// The framed body is as long as said before it was made, and decodes
    /// to what went in.
    #[test]
    fn framed_again_unsigned_its_length_known_before() {
        let payload: Vec<u8> = (0..100_000u32).map(|i| i as u8).collect();
        let trailers = vec![(
            "x-amz-checksum-crc64nvme".to_string(),
            "AAAAAAAAAAA=".to_string(),
        )];
        for chunk in [1000usize, 4096, 65536, 100_000, 1 << 20] {
            let mut e = Encoder::new(chunk);
            let mut framed = Vec::new();
            for p in payload.chunks(777) {
                framed.extend(e.push(p));
            }
            framed.extend(e.finish(&trailers));
            let said = Encoder::len(payload.len() as u64, chunk as u64, &[(24, 12)]);
            assert_eq!(framed.len() as u64, said, "chunks of {chunk}");
            let d = decode(&framed).unwrap();
            assert_eq!((d.payload, d.trailers), (payload.clone(), trailers.clone()));
        }
        assert_eq!(checksum_len("x-amz-checksum-crc64nvme"), Some(12));
        assert_eq!(checksum_len("x-amz-checksum-sha256"), Some(44));
        // the newer ones, which boto3 sends as trailers too
        assert_eq!(checksum_len("x-amz-checksum-xxhash128"), Some(24));
        assert_eq!(checksum_len("x-amz-checksum-sha512"), Some(88));
        assert_eq!(checksum_len("x-amz-meta-other"), None);
    }

    /// A body measured is read as one decoded, and its payload counted
    /// either way: what its headers said it would come to is checked
    /// against it.
    #[test]
    fn a_body_measured_counts_the_payload_it_does_not_keep() {
        let body = b"5\r\nhello\r\n6;chunk-signature=x\r\n world\r\n0\r\nx-amz-checksum-crc32:AAAAAA==\r\n\r\n";
        for piece in [1, 4, body.len()] {
            let (mut kept, mut measured) = (Decoder::default(), Decoder::default());
            let mut out = Vec::new();
            for p in body.chunks(piece) {
                kept.feed(p, &mut out).unwrap();
                measured.measure(p).unwrap();
            }
            assert_eq!((kept.decoded, measured.decoded), (11, 11));
            assert!(kept.finish().is_ok() && measured.finish().is_ok());
            assert_eq!(kept.trailers, measured.trailers);
        }
        // cut before its last chunk: counted as far as it went, not ended
        let mut d = Decoder::default();
        d.measure(b"5\r\nhello\r\n").unwrap();
        assert_eq!(d.decoded, 5);
        assert!(d.finish().is_err());
        assert!(d.measure(b"zz\r\n").is_err());
    }

    /// A line past [`LINE_MAX`] is refused whether it comes whole or in
    /// pieces, and one of `LINE_MAX` read either way: the fuzzer's
    /// (`fuzz/fuzz_targets/chunked.rs`) first find.
    #[test]
    fn a_long_line_reads_the_same_whole_and_in_pieces() {
        for (n, ok) in [
            (LINE_MAX, true),
            (LINE_MAX + 1, false),
            (LINE_MAX * 2, false),
        ] {
            let body = format!("0;{}\r\n\r\n", "x".repeat(n - 2)).into_bytes();
            assert_eq!(decode(&body).is_ok(), ok, "whole, {n}");
            for piece in [1, 7, 4096] {
                let mut d = Decoder::default();
                let mut out = Vec::new();
                let read = body
                    .chunks(piece)
                    .try_for_each(|p| d.feed(p, &mut out))
                    .and_then(|()| d.finish());
                assert_eq!(read.is_ok(), ok, "in pieces of {piece}, {n}");
            }
        }
    }

    #[test]
    fn truncated() {
        assert!(decode(b"10;chunk-signature=x\r\nabc").is_err());
        assert!(is_signed_streaming(
            "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER"
        ));
        assert!(!is_signed_streaming("STREAMING-UNSIGNED-PAYLOAD-TRAILER"));
    }

    /// A body is over at its last chunk's blank line: bytes after it are
    /// an error, at once (never held however many come), whole or in
    /// pieces; the last chunk with no blank line after it still ends one.
    #[test]
    fn bytes_after_the_last_chunk_are_an_error_and_never_held() {
        let body = b"3;chunk-signature=x\r\nabc\r\n0;chunk-signature=y\r\n\r\nmore";
        assert!(decode(body).is_err());
        let mut d = Decoder::default();
        let mut out = Vec::new();
        d.feed(&body[..body.len() - 4], &mut out).unwrap();
        assert!(d.finish().is_ok());
        assert!(d.feed(&vec![b'x'; 1 << 20], &mut out).is_err());
        assert!(d.held.is_empty());
        for piece in [1, 5, body.len()] {
            let mut m = Decoder::default();
            let failed = body.chunks(piece).any(|p| m.measure(p).is_err());
            assert!(failed && m.held.is_empty(), "pieces of {piece}");
        }
        assert!(decode(b"3\r\nabc\r\n0\r\n").is_ok());
    }

    #[test]
    fn rejects_excess_trailers_bare_crlf_plus_prefix_and_overflow() {
        // +5 must be rejected (ASCII hex digits only)
        assert!(decode(b"+5\r\nhello\r\n0\r\n\r\n").is_err());
        // bare LF inside trailer line
        assert!(decode(b"0\r\nx-amz-checksum-crc32:AA\nBB\r\n\r\n").is_err());
        // more than TRAILERS_MAX trailers
        let mut many = b"0\r\n".to_vec();
        for i in 0..70 {
            many.extend_from_slice(format!("x-amz-t-{i}:v\r\n").as_bytes());
        }
        many.extend_from_slice(b"\r\n");
        assert!(decode(&many).is_err());
        // checked_len detects overflow instead of wrapping
        assert!(Encoder::checked_len(u64::MAX, 1, &[(24, 12)]).is_none());
        // chunk size 0 is clamped to 1 rather than panicking
        let mut enc = Encoder::new(0);
        let mut out = enc.push(b"ab");
        out.extend(enc.finish(&[]));
        assert_eq!(decode(&out).unwrap().payload, b"ab");
    }
}
