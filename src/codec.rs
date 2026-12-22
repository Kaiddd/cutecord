//! Gateway transport compression, both directions. The client picks zstd-stream or zlib-stream.
use anyhow::{bail, Result};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress};
use zstd::stream::raw::{Decoder, Encoder, InBuffer, Operation, OutBuffer};

pub enum Codec { Plain, Zstd(Box<(Decoder<'static>, Encoder<'static>)>), Zlib(Box<(Decompress, Compress, Vec<u8>)>) }

impl Codec {
    pub fn new(name: Option<&str>) -> Result<Self> {
        Ok(match name {
            Some("zstd-stream") => Self::Zstd(Box::new((Decoder::new()?, Encoder::new(1)?))),
            Some("zlib-stream") => Self::Zlib(Box::new((Decompress::new(true), Compress::new(Compression::fast(), true), vec![]))),
            None | Some("") => Self::Plain,
            Some(o) => bail!("unknown gateway compression {o}"),
        })
    }
    pub fn is_plain(&self) -> bool { matches!(self, Self::Plain) }

    /// One websocket message from Discord to plain bytes; `None` while a zlib message is incomplete.
    pub fn inflate(&mut self, data: &[u8]) -> Result<Option<Vec<u8>>> {
        let mut out = Vec::with_capacity(data.len() * 6);
        match self {
            // Without transport compression, a binary frame is a self-contained zlib payload.
            Self::Plain if data.first() == Some(&0x78) => { use std::io::Read; flate2::read::ZlibDecoder::new(data).read_to_end(&mut out)?; }
            Self::Plain => out.extend_from_slice(data),
            Self::Zstd(z) => {
                let mut input = InBuffer::around(data);
                let mut buf = vec![0u8; 1 << 17];
                loop {
                    let mut o = OutBuffer::around(&mut buf[..]);
                    z.0.run(&mut input, &mut o)?;
                    let n = o.pos();
                    out.extend_from_slice(&buf[..n]);
                    if input.pos() == data.len() && n < buf.len() { break }
                }
            }
            Self::Zlib(z) => {
                z.2.extend_from_slice(data);
                if !z.2.ends_with(&[0, 0, 0xff, 0xff]) { return Ok(None) }
                let input = std::mem::take(&mut z.2);
                let start = z.0.total_in();
                loop {
                    out.reserve(1 << 16);
                    let used = (z.0.total_in() - start) as usize;
                    z.0.decompress_vec(&input[used..], &mut out, FlushDecompress::Sync)?;
                    if (z.0.total_in() - start) as usize == input.len() && out.len() < out.capacity() { break }
                }
            }
        }
        Ok(Some(out))
    }

    pub fn deflate(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(data.len() / 3 + 64);
        match self {
            Self::Plain => out.extend_from_slice(data),
            Self::Zstd(z) => {
                let mut buf = vec![0u8; 1 << 16];
                let mut input = InBuffer::around(data);
                while input.pos() < data.len() {
                    let mut o = OutBuffer::around(&mut buf[..]);
                    z.1.run(&mut input, &mut o)?;
                    let n = o.pos(); out.extend_from_slice(&buf[..n]);
                }
                loop {
                    let mut o = OutBuffer::around(&mut buf[..]);
                    let left = z.1.flush(&mut o)?;
                    let n = o.pos(); out.extend_from_slice(&buf[..n]);
                    if left == 0 { break }
                }
            }
            Self::Zlib(z) => {
                let start = z.1.total_in();
                loop {
                    out.reserve(1 << 16);
                    let used = (z.1.total_in() - start) as usize;
                    z.1.compress_vec(&data[used..], &mut out, FlushCompress::Sync)?;
                    if (z.1.total_in() - start) as usize == data.len() && out.len() < out.capacity() { break }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streams_survive_many_messages_of_every_size() {
        for name in ["zstd-stream", "zlib-stream"] {
            let (mut a, mut b) = (Codec::new(Some(name)).unwrap(), Codec::new(Some(name)).unwrap());
            for n in [0usize, 1, 50, 65_536, 131_072, 3_000_000, 7] {
                let msg: Vec<u8> = (0..n).map(|i| (i * i % 251) as u8).collect();
                let wire = a.deflate(&msg).unwrap();
                assert_eq!(b.inflate(&wire).unwrap().unwrap(), msg, "{name} {n}");
            }
        }
    }
}
