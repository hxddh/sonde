//! A reader for the LevelDB / RocksDB block-based table format that Pebble
//! writes (lakeFS stores its ranges and metaranges in it): the footer, the
//! index block, data blocks (uncompressed or Snappy), prefix-compressed
//! entries. Read-only and bounds-checked.

pub const ROCKSDB_MAGIC: u64 = 0x88e2_41b7_85f4_cff7;
pub const LEVELDB_MAGIC: u64 = 0xdb47_7524_8b80_fb57;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("sstable: {0}")]
pub struct SstError(pub String);

fn varint(b: &[u8], pos: &mut usize) -> Result<u64, SstError> {
    let mut v: u64 = 0;
    for shift in (0..64).step_by(7) {
        let byte = *b
            .get(*pos)
            .ok_or_else(|| SstError("varint past the end".into()))?;
        *pos += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err(SstError("varint too long".into()))
}

/// Go's `binary.Varint`: zigzag-encoded.
pub fn svarint(b: &[u8], pos: &mut usize) -> Result<i64, SstError> {
    let u = varint(b, pos)?;
    Ok(((u >> 1) as i64) ^ -((u & 1) as i64))
}

#[derive(Debug, Clone, Copy)]
struct Handle {
    offset: u64,
    size: u64,
}

fn handle(b: &[u8], pos: &mut usize) -> Result<Handle, SstError> {
    Ok(Handle {
        offset: varint(b, pos)?,
        size: varint(b, pos)?,
    })
}

/// `len` bytes of `b` from `pos`, or `None` past its end (or past any
/// address: a length read from the file may be anything).
pub fn take(b: &[u8], pos: usize, len: usize) -> Option<&[u8]> {
    b.get(pos..pos.checked_add(len)?)
}

/// Which table format the file is in.
pub fn magic(file: &[u8]) -> Option<u64> {
    let m = u64::from_le_bytes(file.get(file.len().checked_sub(8)?..)?.try_into().ok()?);
    (m == ROCKSDB_MAGIC || m == LEVELDB_MAGIC).then_some(m)
}

fn block(file: &[u8], h: Handle) -> Result<Vec<u8>, SstError> {
    let start = h.offset as usize;
    let data = take(file, start, h.size as usize)
        .ok_or_else(|| SstError(format!("block {start}+{} past the file", h.size)))?;
    let end = start + data.len();
    let kind = *file
        .get(end)
        .ok_or_else(|| SstError("block trailer missing".into()))?;
    match kind {
        0 => Ok(data.to_vec()),
        1 => {
            // Snappy makes at most ~21 bytes of each (a 3-byte copy of 64):
            // a longer length said in its header is a corrupt block, refused
            // before it is reserved
            let n =
                snap::raw::decompress_len(data).map_err(|e| SstError(format!("snappy: {e}")))?;
            if n > data.len().saturating_mul(SNAPPY_MOST) {
                return Err(SstError(format!(
                    "snappy: {n} bytes said in a block of {}",
                    data.len()
                )));
            }
            snap::raw::Decoder::new()
                .decompress_vec(data)
                .map_err(|e| SstError(format!("snappy: {e}")))
        }
        k => Err(SstError(format!(
            "block compression {k} is not supported (none and snappy are)"
        ))),
    }
}

/// How many times its size Snappy can make of a block, with room (its
/// most is ~21.3: a 3-byte copy of 64 bytes).
const SNAPPY_MOST: usize = 32;

/// The bytes of keys and values a table of `len` bytes may make: 64 times
/// its size, and at least 256 MiB. Each entry's key is whole, its shared
/// prefix copied: a block of short entries sharing one long key would make
/// a square of it (a 1 MiB block, tens of GB). Real tables restart sharing
/// every 16 entries and make a few times their size.
fn budget(len: usize) -> usize {
    len.saturating_mul(64).max(16 << 20)
}

/// Entries of one block: (key, value), their bytes taken from `left`.
fn entries(b: &[u8], left: &mut usize) -> Result<Vec<(Vec<u8>, Vec<u8>)>, SstError> {
    if b.len() < 4 {
        return Err(SstError("block too short".into()));
    }
    let restarts = u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap()) as usize;
    let footer = restarts
        .checked_mul(4)
        .and_then(|n| n.checked_add(4))
        .ok_or_else(|| SstError("bad restart count".into()))?;
    let end = b
        .len()
        .checked_sub(footer)
        .ok_or_else(|| SstError("bad restart count".into()))?;
    let mut out = vec![];
    let mut pos = 0;
    let mut key: Vec<u8> = vec![];
    while pos < end {
        let shared = varint(b, &mut pos)? as usize;
        let unshared = varint(b, &mut pos)? as usize;
        let vlen = varint(b, &mut pos)? as usize;
        if shared > key.len() {
            return Err(SstError(
                "shared prefix longer than the previous key".into(),
            ));
        }
        key.truncate(shared);
        key.extend_from_slice(
            take(b, pos, unshared).ok_or_else(|| SstError("key past the block".into()))?,
        );
        pos += unshared;
        let v = take(b, pos, vlen)
            .ok_or_else(|| SstError("value past the block".into()))?
            .to_vec();
        pos += vlen;
        let charge = key
            .len()
            .saturating_add(v.len())
            .saturating_add(std::mem::size_of::<(Vec<u8>, Vec<u8>)>());
        *left = left
            .checked_sub(charge)
            .ok_or_else(|| SstError("entries past what the table can hold".into()))?;
        out.push((key.clone(), v));
    }
    Ok(out)
}

/// Every entry of the table, in order. Internal keys keep their 8-byte
/// trailer stripped: these are user keys.
pub fn read_all(file: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>, SstError> {
    let m = magic(file).ok_or_else(|| SstError("no table magic".into()))?;
    // RocksDB format_version ≥ 1: checksum(1) handles(40) version(4) magic(8); LevelDB: handles(40) magic(8)
    let footer_len = if m == ROCKSDB_MAGIC { 53 } else { 48 };
    let footer = file
        .get(
            file.len()
                .checked_sub(footer_len)
                .ok_or_else(|| SstError("file shorter than a footer".into()))?..,
        )
        .unwrap();
    let mut pos = if m == ROCKSDB_MAGIC { 1 } else { 0 };
    let _meta = handle(footer, &mut pos)?;
    let index = handle(footer, &mut pos)?;
    let mut out = vec![];
    let mut left = budget(file.len());
    // data blocks in the order the file holds them, none twice: an index
    // naming one block again (or one inside another) would read it again
    let mut next = 0u64;
    for (_, v) in entries(&block(file, index)?, &mut left)? {
        let mut p = 0;
        let h = handle(&v, &mut p)?;
        if h.offset < next {
            return Err(SstError(format!(
                "block {} named out of order or again",
                h.offset
            )));
        }
        next = h.offset.saturating_add(h.size);
        for (k, val) in entries(&block(file, h)?, &mut left)? {
            let user = if k.len() >= 8 {
                k[..k.len() - 8].to_vec()
            } else {
                k
            };
            out.push((user, val));
        }
    }
    Ok(out)
}

/// A protobuf field: number, and its value (varint, or bytes).
#[derive(Debug, Clone, PartialEq)]
pub enum Pb {
    Varint(u64),
    Bytes(Vec<u8>),
    Fixed(u64),
}

/// Fields of one protobuf message (no schema needed).
pub fn protobuf(b: &[u8]) -> Result<Vec<(u32, Pb)>, SstError> {
    let mut out = vec![];
    let mut pos = 0;
    while pos < b.len() {
        let tag = varint(b, &mut pos)?;
        let (num, wire) = ((tag >> 3) as u32, tag & 7);
        let v = match wire {
            0 => Pb::Varint(varint(b, &mut pos)?),
            1 => {
                let x = u64::from_le_bytes(
                    b.get(pos..pos + 8)
                        .ok_or_else(|| SstError("fixed64 past the end".into()))?
                        .try_into()
                        .unwrap(),
                );
                pos += 8;
                Pb::Fixed(x)
            }
            2 => {
                let len = varint(b, &mut pos)? as usize;
                let x = take(b, pos, len)
                    .ok_or_else(|| SstError("bytes past the end".into()))?
                    .to_vec();
                pos += len;
                Pb::Bytes(x)
            }
            5 => {
                let x = u32::from_le_bytes(
                    b.get(pos..pos + 4)
                        .ok_or_else(|| SstError("fixed32 past the end".into()))?
                        .try_into()
                        .unwrap(),
                );
                pos += 4;
                Pb::Fixed(x as u64)
            }
            w => return Err(SstError(format!("protobuf wire type {w}"))),
        };
        out.push((num, v));
    }
    Ok(out)
}

pub fn pb_bytes(fields: &[(u32, Pb)], n: u32) -> Option<&[u8]> {
    fields.iter().find_map(|(k, v)| match v {
        Pb::Bytes(b) if *k == n => Some(b.as_slice()),
        _ => None,
    })
}

pub fn pb_int(fields: &[(u32, Pb)], n: u32) -> Option<u64> {
    fields.iter().find_map(|(k, v)| match v {
        Pb::Varint(x) | Pb::Fixed(x) if *k == n => Some(*x),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zigzag() {
        let mut p = 0;
        assert_eq!(svarint(&[0x80, 0x01], &mut p).unwrap(), 64);
        let mut p = 0;
        assert_eq!(svarint(&[0x4e], &mut p).unwrap(), 39);
        let mut p = 0;
        assert_eq!(svarint(&[0x01], &mut p).unwrap(), -1);
    }

    #[test]
    fn a_length_past_any_address_is_an_error() {
        let huge = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        let mut field = vec![0x0a];
        field.extend_from_slice(&huge);
        assert!(protobuf(&field).is_err());
        // an entry: shared 0, unshared huge, then the restart array
        let mut entry = vec![0x00];
        entry.extend_from_slice(&huge);
        entry.extend_from_slice(&[0x00, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut left = usize::MAX;
        assert!(entries(&entry, &mut left).is_err());
        let h = Handle {
            offset: 1,
            size: u64::MAX,
        };
        assert!(block(&[0u8; 16], h).is_err());
    }

    fn enc(mut v: u64, b: &mut Vec<u8>) {
        while v >= 0x80 {
            b.push(v as u8 | 0x80);
            v >>= 7;
        }
        b.push(v as u8);
    }

    /// A Snappy header saying 4 GiB in a block of 7 bytes is refused before
    /// anything is reserved (34.4.0 reserved it).
    #[test]
    fn a_snappy_length_the_block_cannot_hold_is_refused_unreserved() {
        let mut file = vec![0xff, 0xff, 0xff, 0xff, 0x0f, 0x00, b'x'];
        let size = file.len() as u64;
        file.extend_from_slice(&[1, 0, 0, 0, 0]);
        let e = block(&file, Handle { offset: 0, size }).unwrap_err();
        assert!(e.0.contains("said in a block"), "{e}");
    }

    /// A LevelDB table whose index names its one data block `k` times.
    fn aliased(k: usize, value: usize) -> Vec<u8> {
        let mut f = vec![];
        enc(0, &mut f);
        enc(9, &mut f);
        enc(value as u64, &mut f);
        f.extend_from_slice(b"k\0\0\0\0\0\0\0\0");
        f.resize(f.len() + value, b'v');
        f.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
        let data = f.len() as u64;
        f.extend_from_slice(&[0; 5]);
        let index_at = f.len() as u64;
        let mut h = vec![];
        enc(0, &mut h);
        enc(data, &mut h);
        for _ in 0..k {
            enc(0, &mut f);
            enc(1, &mut f);
            enc(h.len() as u64, &mut f);
            f.push(b'k');
            f.extend_from_slice(&h);
        }
        f.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
        let index_len = f.len() as u64 - index_at;
        f.extend_from_slice(&[0; 5]);
        let mut footer = vec![];
        for v in [0, 0, index_at, index_len] {
            enc(v, &mut footer);
        }
        footer.resize(40, 0);
        f.extend_from_slice(&footer);
        f.extend_from_slice(&LEVELDB_MAGIC.to_le_bytes());
        f
    }

    /// Each data block is read once: an index naming one again is refused
    /// (34.4.0 read it 10,000 times, ~40 MB from ~84 KB); named once, it reads.
    #[test]
    fn an_index_naming_one_block_again_is_refused() {
        assert_eq!(read_all(&aliased(1, 4_000)).unwrap().len(), 1);
        let e = read_all(&aliased(10_000, 4_000)).unwrap_err();
        assert!(e.0.contains("out of order or again"), "{e}");
    }

    /// Short entries sharing one long key make no square of it.
    #[test]
    fn a_shared_prefix_does_not_multiply_a_block() {
        let l = 32u64 << 10;
        let mut b = vec![];
        enc(0, &mut b);
        enc(l, &mut b);
        enc(0, &mut b);
        b.resize(b.len() + l as usize, b'k');
        for _ in 0..8192 {
            enc(l, &mut b);
            enc(0, &mut b);
            enc(0, &mut b);
        }
        b.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
        let mut left = budget(b.len()) / 4;
        assert!(entries(&b, &mut left).is_err());
        // within what a table may make, read as it is
        let mut plenty = usize::MAX;
        assert_eq!(entries(&b, &mut plenty).unwrap().len(), 8193);
    }

    #[test]
    fn protobuf_fields() {
        let f = protobuf(&[0x0a, 0x02, b'h', b'i', 0x18, 0x06]).unwrap();
        assert_eq!(pb_bytes(&f, 1), Some(&b"hi"[..]));
        assert_eq!(pb_int(&f, 3), Some(6));
    }

    #[test]
    fn zero_byte_entries_consume_per_entry_budget() {
        // Each 3-byte [0, 0, 0] entry allocates an empty (Vec<u8>, Vec<u8>).
        let mut b = vec![0u8; 3 * 10_000];
        b.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
        let mut tight = 1024;
        assert!(entries(&b, &mut tight).is_err());
    }
}
