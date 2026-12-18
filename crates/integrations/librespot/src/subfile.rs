//! Pogled na deo fajla od `offset`-a (Spotify Ogg fajlovi imaju zaglavlje od 0xa7
//! bajtova ispred pravog Ogg toka). Isto kao interni `Subfile` u librespot-playback.

use std::io::{self, Read, Seek, SeekFrom};
use symphonia::core::io::MediaSource;

pub(crate) struct Subfile<T: Read + Seek> {
    stream: T,
    offset: u64,
    length: u64,
}

impl<T: Read + Seek> Subfile<T> {
    pub(crate) fn new(mut stream: T, offset: u64, length: u64) -> io::Result<Self> {
        stream.seek(SeekFrom::Start(offset))?;
        Ok(Self {
            stream,
            offset,
            length,
        })
    }
}

impl<T: Read + Seek> Read for Subfile<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buf)
    }
}

impl<T: Read + Seek> Seek for Subfile<T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let pos = match pos {
            SeekFrom::Start(o) => SeekFrom::Start(o + self.offset),
            SeekFrom::End(o) => {
                if (self.length as i64 - o) < self.offset as i64 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "position before start",
                    ));
                }
                pos
            }
            SeekFrom::Current(_) => pos,
        };
        let new = self.stream.seek(pos)?;
        Ok(new.saturating_sub(self.offset))
    }
}

impl<T: Read + Seek + Send + Sync> MediaSource for Subfile<T> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.length.saturating_sub(self.offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn offsets_reads_and_seeks() {
        let data: Vec<u8> = (0u8..20).collect();
        let mut s = Subfile::new(Cursor::new(data), 5, 20).unwrap();
        let mut b = [0u8; 3];
        s.read_exact(&mut b).unwrap();
        assert_eq!(b, [5, 6, 7]);
        assert_eq!(s.seek(SeekFrom::Start(2)).unwrap(), 2);
        s.read_exact(&mut b).unwrap();
        assert_eq!(b, [7, 8, 9]);
        assert_eq!(s.byte_len(), Some(15));
    }
}
