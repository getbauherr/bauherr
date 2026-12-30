//! The pictures of the seeded mockup ticket: flat rectangles on white.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};

type Rect = (usize, usize, usize, usize, [u8; 3]);

fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) -> anyhow::Result<()> {
    out.extend(u32::try_from(data.len())?.to_be_bytes());
    let mut crc = Crc::new();
    crc.update(&kind);
    crc.update(data);
    out.extend(kind);
    out.extend(data);
    out.extend(crc.sum().to_be_bytes());
    Ok(())
}

fn drawn(width: usize, height: usize, rects: &[Rect]) -> anyhow::Result<Vec<u8>> {
    let row = width * 3 + 1;
    let mut pixels = vec![255_u8; row * height];
    for y in 0..height {
        pixels[y * row] = 0;
    }
    for &(x, y, w, h, rgb) in rects {
        for line in y..(y + h).min(height) {
            for column in x..(x + w).min(width) {
                let at = line * row + 1 + column * 3;
                pixels[at..at + 3].copy_from_slice(&rgb);
            }
        }
    }
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
    packed.write_all(&pixels)?;
    let mut header = Vec::with_capacity(13);
    header.extend(u32::try_from(width)?.to_be_bytes());
    header.extend(u32::try_from(height)?.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, *b"IHDR", &header)?;
    chunk(&mut out, *b"IDAT", &packed.finish()?)?;
    chunk(&mut out, *b"IEND", &[])?;
    Ok(out)
}

/// The export screen, with the progress bar green when the export is `done`.
pub(super) fn screen(done: bool) -> anyhow::Result<Vec<u8>> {
    let bar = if done { [34, 197, 94] } else { [37, 99, 235] };
    drawn(
        1280,
        720,
        &[
            (0, 0, 1280, 64, [30, 41, 59]),
            (0, 64, 240, 656, [226, 232, 240]),
            (280, 112, 960, 120, [241, 245, 249]),
            (280, 264, 960, 120, [241, 245, 249]),
            (280, 416, 640, 40, [203, 213, 225]),
            (280, 416, 440, 40, bar),
        ],
    )
}

pub(super) fn tall() -> anyhow::Result<Vec<u8>> {
    drawn(
        1240,
        2450,
        &[
            (0, 0, 1240, 120, [30, 41, 59]),
            (0, 2330, 1240, 120, [37, 99, 235]),
        ],
    )
}
