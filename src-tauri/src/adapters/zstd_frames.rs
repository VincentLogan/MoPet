use std::io::{self, BufRead, Read, Seek, SeekFrom};

use ruzstd::decoding::StreamingDecoder;

const MAGIC: u32 = 0xfd2f_b528;
const MAX_FRAME: u64 = 64 * 1024 * 1024;

fn read_u32(source: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    source.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn frame_content_size(source: &mut impl Read) -> io::Result<Option<u64>> {
    // Check the window and advertised size before letting the decoder allocate.
    let mut descriptor = [0];
    source.read_exact(&mut descriptor)?;
    let flags = descriptor[0];
    let single_segment = flags & 0x20 != 0;
    if !single_segment {
        let mut window = [0];
        source.read_exact(&mut window)?;
        let base = 1_u64 << (10 + (window[0] >> 3));
        if base + (base / 8) * u64::from(window[0] & 7) > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Zstd window exceeds limit",
            ));
        }
    }
    let mut scratch = [0; 8];
    let dictionary_bytes = [0, 1, 2, 4][usize::from(flags & 3)];
    source.read_exact(&mut scratch[..dictionary_bytes])?;
    let size_bytes = [usize::from(single_segment), 2, 4, 8][usize::from(flags >> 6)];
    scratch.fill(0);
    source.read_exact(&mut scratch[..size_bytes])?;
    let size = u64::from_le_bytes(scratch) + if size_bytes == 2 { 256 } else { 0 };
    if size > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Zstd frame exceeds limit",
        ));
    }
    Ok((size_bytes != 0).then_some(size))
}

pub fn read(
    reader: &mut (impl BufRead + Seek),
    offset: u64,
    len: u64,
) -> io::Result<Option<(u64, Vec<u8>)>> {
    if len.saturating_sub(offset) < 4 {
        return Ok(None);
    }
    reader.seek(SeekFrom::Start(offset))?;
    let available = len - offset;
    let mut prefix = (&mut *reader).take(available);
    let magic = match read_u32(&mut prefix) {
        Ok(magic) => magic,
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    };
    if magic & !0xf == 0x184d_2a50 {
        return Ok(read_u32(&mut prefix)
            .ok()
            .map(|size| 8 + u64::from(size))
            .filter(|&size| size <= available)
            .map(|size| (offset + size, vec![])));
    }
    if magic != MAGIC {
        return Ok(None);
    }
    let Ok(advertised_size) = frame_content_size(&mut prefix) else {
        return Ok(None);
    };
    reader.seek(SeekFrom::Start(offset))?;
    let Ok(mut stream) = StreamingDecoder::new((&mut *reader).take(available)) else {
        return Ok(None);
    };
    let mut lines = Vec::new();
    if (&mut stream)
        .take(MAX_FRAME + 1)
        .read_to_end(&mut lines)
        .is_err()
    {
        return Ok(None);
    }
    let (source, frame) = stream.into_parts();
    if !frame.is_finished()
        || lines.len() as u64 > MAX_FRAME
        || advertised_size.is_some_and(|size| size != lines.len() as u64)
        || frame
            .get_checksum_from_data()
            .is_some_and(|sum| Some(sum) != frame.get_calculated_checksum())
    {
        // A torn or corrupt tail contributes neither state nor a committed offset.
        return Ok(None);
    }
    Ok(Some((len - source.limit(), lines)))
}

#[cfg(test)]
pub fn fixture_frame(bytes: &[u8]) -> Vec<u8> {
    use ruzstd::encoding::{compress_to_vec, CompressionLevel};
    let mut frame = compress_to_vec(bytes, CompressionLevel::Fastest);
    if frame[4] & 4 != 0 {
        return frame;
    }
    let mut stream = StreamingDecoder::new(frame.as_slice()).unwrap();
    io::copy(&mut stream, &mut io::sink()).unwrap();
    let checksum = stream
        .into_frame_decoder()
        .get_calculated_checksum()
        .unwrap();
    frame[4] |= 4;
    frame.extend_from_slice(&checksum.to_le_bytes());
    frame
}
