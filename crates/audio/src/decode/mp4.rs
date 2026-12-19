//! A repair for MP4 files whose `mdat` atom declares itself shorter than it
//! is, so that bytes of sample data sit between its declared end and the next
//! atom.
//!
//! Some audiobook tools write chapter-title samples after the audio and leave
//! the `mdat` size counting the audio alone. Symphonia walks the top-level
//! atoms by their sizes, reads a header out of those stray bytes, finds one
//! that runs past the end of the file, and stops there without the `moov`
//! that follows: "missing moov atom". Players built on ffmpeg scan past the
//! junk, so the file plays everywhere else.
//!
//! [`mend`] walks the same atoms first. When the header after an `mdat` is
//! junk and a `moov` follows close behind it, the source is wrapped so the
//! `mdat`'s size field reads as reaching that `moov`. Nothing else changes:
//! sample offsets in the `moov` are absolute, and every other file (not MP4,
//! or MP4 that walks cleanly) is handed back as it came.

use std::io::{Read, Seek, SeekFrom};
use symphonia::core::io::MediaSource;

/// How many top-level atoms the walk reads before giving up on a file. Real
/// files have a handful; this only bounds a pathological one.
const MAX_ATOMS: usize = 64;

/// How far past a short `mdat` the search for its `moov` looks. The files seen
/// had a few hundred bytes of chapter titles there.
const SEARCH: u64 = 64 * 1024;

/// The source, wrapped if its `mdat` needs mending, positioned at the start.
pub(super) fn mend(mut src: Box<dyn MediaSource>) -> std::io::Result<Box<dyn MediaSource>> {
    let Some(len) = src.byte_len().filter(|_| src.is_seekable()) else { return Ok(src) };
    // A read that fails here fails the same way in the probe, which says so.
    let patch = short_mdat(&mut src, len).ok().flatten();
    src.seek(SeekFrom::Start(0))?;
    Ok(match patch {
        Some(patch) => {
            tracing::info!("mp4: mdat size is short by {} bytes; reading it as reaching the moov", patch.short_by);
            Box::new(Patched { inner: src, pos: 0, patch })
        }
        None => src,
    })
}

/// New bytes for an `mdat`'s size field.
struct Patch {
    at: u64,
    bytes: [u8; 8],
    width: usize,
    short_by: u64,
}

fn short_mdat(r: &mut impl ReadAt, len: u64) -> std::io::Result<Option<Patch>> {
    let mut pos = 0;
    for _ in 0..MAX_ATOMS {
        let Some(header) = Header::at(r, pos, len)? else { return Ok(None) };
        if pos == 0 && &header.kind != b"ftyp" {
            return Ok(None);
        }
        let Some(end) = header.end else { return Ok(None) };
        if end > len {
            return Ok(None);
        }
        if &header.kind == b"mdat" && end < len && !Header::at(r, end, len)?.is_some_and(|h| h.plausible()) {
            return Ok(moov_after(r, end, len)?.and_then(|moov| header.resized(moov - pos, moov - end)));
        }
        pos = end;
    }
    Ok(None)
}

/// Where the `moov` starts that lies within [`SEARCH`] of `from` and ends at
/// the file's end or where another plausible header starts.
fn moov_after(r: &mut impl ReadAt, from: u64, len: u64) -> std::io::Result<Option<u64>> {
    let mut window = vec![0; (len - from).min(SEARCH) as usize];
    r.read_at(from, &mut window)?;
    for i in window.windows(8).enumerate().filter(|(_, w)| &w[4..] == b"moov").map(|(i, _)| i as u64) {
        if let Some(header) = Header::at(r, from + i, len)?
            && let Some(end) = header.end
            && (end == len || Header::at(r, end, len)?.is_some_and(|h| h.plausible()))
        {
            return Ok(Some(from + i));
        }
    }
    Ok(None)
}

/// A top-level atom header as it reads, sound or not.
struct Header {
    kind: [u8; 4],
    /// Where the size field is and how wide (4, or 8 for a 64-bit size).
    size_at: u64,
    width: usize,
    /// `None` for an atom that runs to the end of the file (size 0).
    end: Option<u64>,
    len: u64,
}

impl Header {
    fn at(r: &mut impl ReadAt, pos: u64, len: u64) -> std::io::Result<Option<Header>> {
        if len.saturating_sub(pos) < 8 {
            return Ok(None);
        }
        let mut h = [0; 8];
        r.read_at(pos, &mut h)?;
        let kind = [h[4], h[5], h[6], h[7]];
        let (size, size_at, width, header_len) = match u32::from_be_bytes([h[0], h[1], h[2], h[3]]) {
            0 => return Ok(Some(Header { kind, size_at: pos, width: 4, end: None, len })),
            1 if len - pos >= 16 => {
                let mut big = [0; 8];
                r.read_at(pos + 8, &mut big)?;
                (u64::from_be_bytes(big), pos + 8, 8, 16)
            }
            1 => return Ok(None),
            size => (u64::from(size), pos, 4, 8),
        };
        if size < header_len {
            return Ok(None);
        }
        Ok(Some(Header { kind, size_at, width, end: pos.checked_add(size), len }))
    }

    /// Looks like an atom: a printable four-letter type and an end inside the file.
    fn plausible(&self) -> bool {
        self.kind.iter().all(|b| b.is_ascii_alphanumeric() || *b == b' ' || *b == 0xa9) && self.end.is_none_or(|end| end <= self.len)
    }

    fn resized(&self, size: u64, short_by: u64) -> Option<Patch> {
        let mut bytes = [0; 8];
        match self.width {
            4 => bytes[..4].copy_from_slice(&u32::try_from(size).ok()?.to_be_bytes()),
            _ => bytes = size.to_be_bytes(),
        }
        Some(Patch { at: self.size_at, bytes, width: self.width, short_by })
    }
}

trait ReadAt {
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> std::io::Result<()>;
}

impl<T: Read + Seek + ?Sized> ReadAt for T {
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.seek(SeekFrom::Start(pos))?;
        self.read_exact(buf)
    }
}

/// The source with the patched size field laid over what it reads.
struct Patched {
    inner: Box<dyn MediaSource>,
    pos: u64,
    patch: Patch,
}

impl Read for Patched {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let got = self.inner.read(buf)?;
        let (start, end) = (self.pos, self.pos + got as u64);
        for (i, byte) in self.patch.bytes[..self.patch.width].iter().enumerate() {
            let at = self.patch.at + i as u64;
            if (start..end).contains(&at) {
                buf[(at - start) as usize] = *byte;
            }
        }
        self.pos = end;
        Ok(got)
    }
}

impl Seek for Patched {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        self.pos = self.inner.seek(from)?;
        Ok(self.pos)
    }
}

impl MediaSource for Patched {
    fn is_seekable(&self) -> bool {
        self.inner.is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.inner.byte_len()
    }
}
