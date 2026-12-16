//! JPEG bytes: the segments before the image data (EXIF, XMP, frame size), and decoding smaller and encoding.
use std::io;
use std::ops::Range;
use std::path::Path;

use crate::bad;
use crate::fs::{open_random, read_up_to};

/// The first 256 KB of a JPEG file: enough for its EXIF (with thumbnail), XMP and frame header.
pub fn head(path: &Path) -> io::Result<Vec<u8>> {
    read_up_to(&mut open_random(path)?, 256 << 10)
}

/// (marker, payload range) of each segment before the image data.
pub fn segments(b: &[u8]) -> Vec<(u8, Range<usize>)> {
    let mut out = Vec::new();
    if !b.starts_with(&[0xFF, 0xD8]) {
        return out;
    }
    let mut i = 2;
    while i + 4 <= b.len() && b[i] == 0xFF {
        let marker = b[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            break; // start of scan / end of image
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 || i + 2 + len > b.len() {
            break;
        }
        out.push((marker, i + 4..i + 2 + len));
        i += 2 + len;
    }
    out
}

/// The payload after `prefix` of the first APP1 segment that starts with it ("Exif\0\0", or XMP's namespace).
pub fn app1(b: &[u8], prefix: &[u8]) -> Option<Range<usize>> {
    segments(b).into_iter().find_map(|(m, r)| (m == 0xE1 && b[r.clone()].starts_with(prefix)).then(|| r.start + prefix.len()..r.end))
}

/// The JPEG without its EXIF: the page would turn it by the EXIF orientation (it can't be told not to, for a picture
/// from another origin), on top of the turn Index gives every preview.
pub fn without_exif(mut b: Vec<u8>) -> Vec<u8> {
    for (m, r) in segments(&b).into_iter().rev() {
        if m == 0xE1 && b[r.clone()].starts_with(b"Exif\0\0") {
            b.drain(r.start - 4..r.end);
        }
    }
    b
}

/// Width and height from the frame header (SOFn), if it comes before the image data.
pub fn size(jpeg: &[u8]) -> Option<(u32, u32)> {
    let (_, r) = segments(jpeg)
        .into_iter()
        .find(|(m, r)| matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) && r.len() >= 5)?;
    let be = |i: usize| u16::from_be_bytes([jpeg[r.start + i], jpeg[r.start + i + 1]]) as u32;
    Some((be(3), be(1)))
}

/// 8-bit pixels with `channels` per pixel as RGB: grey is copied into all three, extra channels (alpha) dropped.
pub fn rgb(pixels: Vec<u8>, channels: usize) -> Vec<u8> {
    match channels {
        3 => pixels,
        1 | 2 => pixels.chunks_exact(channels).flat_map(|p| [p[0]; 3]).collect(),
        c if c > 3 => pixels.chunks_exact(c).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        _ => Vec::new(),
    }
}

pub fn encode(rgb: &[u8], width: u16, height: u16, quality: u8) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality)
        .encode(rgb, width, height, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| bad(e.to_string()))?;
    Ok(out)
}

/// The JPEG decoded at the smallest scale (1/2, 1/4, 1/8) that keeps its long edge at least `edge`, re-encoded.
pub fn scale(jpeg: &[u8], edge: u32) -> io::Result<Vec<u8>> {
    let mut d = jpeg_decoder::Decoder::new(jpeg);
    d.read_info().map_err(|e| bad(e.to_string()))?;
    let info = d.info().ok_or_else(|| bad("no JPEG header"))?;
    let long = info.width.max(info.height) as f64;
    if long > edge as f64 {
        let f = edge as f64 / long;
        d.scale((info.width as f64 * f).ceil() as u16, (info.height as f64 * f).ceil() as u16).map_err(|e| bad(e.to_string()))?;
    }
    let pixels = d.decode().map_err(|e| bad(e.to_string()))?;
    let info = d.info().ok_or_else(|| bad("no JPEG header"))?;
    let channels = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => 3,
        jpeg_decoder::PixelFormat::L8 => 1,
        other => return Err(bad(format!("{other:?} JPEG"))),
    };
    encode(&rgb(pixels, channels), info.width, info.height, 85)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG made here: its frame size reads back, scaling keeps the long edge at least the asked size, and an
    /// APP1 segment is found by its prefix.
    #[test]
    fn size_scale_and_app1() {
        let big = encode(&vec![128; 400 * 300 * 3], 400, 300, 80).unwrap();
        assert_eq!(size(&big), Some((400, 300)));
        let small = scale(&big, 100).unwrap();
        assert!(size(&small).is_some_and(|(w, h)| w.max(h) >= 100 && w < 400 && h < 300), "{:?}", size(&small));
        let mut with_app1 = big[..2].to_vec();
        with_app1.extend([0xFF, 0xE1, 0, 8]);
        with_app1.extend(b"Exif\0\0");
        with_app1.extend(&big[2..]);
        assert_eq!(app1(&with_app1, b"Exif\0\0"), Some(12..12));
        assert_eq!(app1(&big, b"Exif\0\0"), None);
        assert_eq!(without_exif(with_app1), big);
        assert_eq!(rgb(vec![1, 2], 1), [1, 1, 1, 2, 2, 2]);
        assert_eq!(rgb(vec![1, 255, 2, 255], 2), [1, 1, 1, 2, 2, 2], "grey with alpha");
        assert_eq!(rgb(vec![1, 2, 3, 255], 4), [1, 2, 3]);
    }
}
