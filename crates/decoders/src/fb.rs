//! A minimal, bounds-checked FlatBuffers reader: tables, scalars,
//! vectors, strings. Enough to decode SlateDB manifests from their schema
//! without generated code; every access is checked so a corrupt manifest
//! is an error, never a panic.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("flatbuffer: {0}")]
pub struct FbError(pub String);

type R<T> = Result<T, FbError>;

/// A buffer, and what a decode of it may still read out ([`budget`]).
#[derive(Clone, Copy)]
pub struct Buf<'a>(pub &'a [u8], pub &'a std::cell::Cell<usize>);

/// What one decode of `len` bytes may read out: eight times them. Tables
/// and strings may be named by offset any number of times (a DAG): a run
/// of 166 offsets to one run of 166 offsets to one SST, 1.4 KiB, read out
/// as 27,556 SSTs. Named once each, as a writer writes them, vectors and
/// strings take at most the buffer's bytes; the eightfold is room for a
/// writer that shares a string.
pub fn budget(len: usize) -> std::cell::Cell<usize> {
    std::cell::Cell::new(len.saturating_mul(8))
}

impl<'a> Buf<'a> {
    /// Takes `n` bytes from what the decode may read out.
    fn spend(&self, n: usize) -> R<()> {
        let left = self.1.get().checked_sub(n).ok_or_else(|| {
            FbError("offsets name the same tables past what the buffer holds".into())
        })?;
        self.1.set(left);
        Ok(())
    }
    fn read<const N: usize>(&self, at: usize) -> R<[u8; N]> {
        at.checked_add(N)
            .and_then(|end| self.0.get(at..end))
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| FbError(format!("read of {N} bytes at {at} past {}", self.0.len())))
    }
    pub fn u8(&self, at: usize) -> R<u8> {
        Ok(self.read::<1>(at)?[0])
    }
    pub fn u16(&self, at: usize) -> R<u16> {
        Ok(u16::from_le_bytes(self.read(at)?))
    }
    pub fn u32(&self, at: usize) -> R<u32> {
        Ok(u32::from_le_bytes(self.read(at)?))
    }
    pub fn i32(&self, at: usize) -> R<i32> {
        Ok(i32::from_le_bytes(self.read(at)?))
    }
    pub fn u64(&self, at: usize) -> R<u64> {
        Ok(u64::from_le_bytes(self.read(at)?))
    }
    /// The root table.
    pub fn root(self) -> R<Table<'a>> {
        let off = self.u32(0)? as usize;
        Table::at(self, off)
    }
}

#[derive(Clone, Copy)]
pub struct Table<'a> {
    buf: Buf<'a>,
    pos: usize,
    vtable: usize,
    vlen: u16,
}

impl<'a> Table<'a> {
    pub fn at(buf: Buf<'a>, pos: usize) -> R<Table<'a>> {
        let soff = buf.i32(pos)? as i64;
        let vtable = i64::try_from(pos)
            .ok()
            .and_then(|p| p.checked_sub(soff))
            .and_then(|v| usize::try_from(v).ok())
            .filter(|&v| v < buf.0.len())
            .ok_or_else(|| FbError(format!("vtable out of range at {pos}")))?;
        let vlen = buf.u16(vtable)?;
        if vlen < 4 {
            return Err(FbError("vtable too short".into()));
        }
        Ok(Table {
            buf,
            pos,
            vtable,
            vlen,
        })
    }

    /// The field's absolute position, if present.
    fn field(&self, id: usize) -> R<Option<usize>> {
        let Some(entry) = id.checked_mul(2).and_then(|x| x.checked_add(4)) else {
            return Ok(None);
        };
        if entry
            .checked_add(2)
            .is_none_or(|end| end > self.vlen as usize)
        {
            return Ok(None);
        }
        let vt_at = self
            .vtable
            .checked_add(entry)
            .ok_or_else(|| FbError("vtable offset overflow".into()))?;
        let off = self.buf.u16(vt_at)? as usize;
        if off == 0 {
            return Ok(None);
        }
        self.pos
            .checked_add(off)
            .map(Some)
            .ok_or_else(|| FbError("field offset overflow".into()))
    }

    pub fn u64(&self, id: usize, default: u64) -> R<u64> {
        self.field(id)?.map_or(Ok(default), |p| self.buf.u64(p))
    }
    pub fn i64(&self, id: usize, default: i64) -> R<i64> {
        Ok(self.u64(id, default as u64)? as i64)
    }
    pub fn u32(&self, id: usize, default: u32) -> R<u32> {
        self.field(id)?.map_or(Ok(default), |p| self.buf.u32(p))
    }
    pub fn u16(&self, id: usize) -> R<Option<u16>> {
        self.field(id)?.map(|p| self.buf.u16(p)).transpose()
    }
    pub fn u8(&self, id: usize, default: u8) -> R<u8> {
        self.field(id)?.map_or(Ok(default), |p| self.buf.u8(p))
    }
    pub fn bool(&self, id: usize) -> R<bool> {
        Ok(self.u8(id, 0)? != 0)
    }

    fn indirect(&self, id: usize) -> R<Option<usize>> {
        match self.field(id)? {
            None => Ok(None),
            Some(p) => {
                let rel = self.buf.u32(p)? as usize;
                p.checked_add(rel)
                    .map(Some)
                    .ok_or_else(|| FbError("indirect offset overflow".into()))
            }
        }
    }

    pub fn table(&self, id: usize) -> R<Option<Table<'a>>> {
        self.indirect(id)?
            .map(|p| Table::at(self.buf, p))
            .transpose()
    }

    pub fn bytes(&self, id: usize) -> R<Option<&'a [u8]>> {
        match self.indirect(id)? {
            None => Ok(None),
            Some(p) => {
                let len = self.buf.u32(p)? as usize;
                self.buf.spend(len)?;
                let start = p
                    .checked_add(4)
                    .ok_or_else(|| FbError("vector past the end".into()))?;
                let end = start
                    .checked_add(len)
                    .ok_or_else(|| FbError("vector past the end".into()))?;
                self.buf
                    .0
                    .get(start..end)
                    .map(Some)
                    .ok_or_else(|| FbError("vector past the end".into()))
            }
        }
    }

    pub fn string(&self, id: usize) -> R<Option<String>> {
        Ok(self
            .bytes(id)?
            .map(|b| String::from_utf8_lossy(b).to_string()))
    }

    /// A vector of tables.
    pub fn tables(&self, id: usize) -> R<Vec<Table<'a>>> {
        let Some(p) = self.indirect(id)? else {
            return Ok(vec![]);
        };
        let len = self.buf.u32(p)? as usize;
        if len > self.buf.0.len() / 4 {
            return Err(FbError(format!("vector length {len} too large")));
        }
        let base = p
            .checked_add(4)
            .ok_or_else(|| FbError("vector past the end".into()))?;
        self.buf.spend(4 * len)?;
        (0..len)
            .map(|i| {
                let e = base
                    .checked_add(4 * i)
                    .ok_or_else(|| FbError("vector past the end".into()))?;
                let rel = self.buf.u32(e)? as usize;
                let target = e
                    .checked_add(rel)
                    .ok_or_else(|| FbError("table offset overflow".into()))?;
                Table::at(self.buf, target)
            })
            .collect()
    }
}
