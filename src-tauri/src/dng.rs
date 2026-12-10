//! TIFF-based photos read straight from the file: the previews Camera Raw and DNG Converter render into DNGs, the
//! camera's own JPEGs inside raw files (NEF), and EXIF (also from JPEG files, whose EXIF is a TIFF structure).
//! JPEG previews are passed through; JPEG XL ones (DNG 1.7) are decoded and re-encoded as JPEG, because WebView2
//! can't show JPEG XL.
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;

/// Raw files' camera JPEGs: offset and length in tags 513/514, the size only in the JPEG itself.
const OLD_JPEG: u32 = 6;
const JPEG: u32 = 7;
const JPEG_XL: u32 = 52546;
const XMP: u16 = 700;
const PREVIEW_DATE: u16 = 50971;

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

struct Tiff {
    f: File,
    le: bool,
    /// Where the TIFF structure starts in the file (a JPEG's EXIF segment); offsets inside it count from here.
    base: u64,
}

#[derive(Default)]
struct Ifd {
    /// SHORT and LONG values: all a preview needs.
    nums: HashMap<u16, Vec<u32>>,
    /// File position and length of byte and text values (XMP, dates), read only when wanted.
    blobs: HashMap<u16, (u64, usize)>,
    /// Position of the first RATIONAL (false) or SRATIONAL (true) value: exposure, aperture, focal length.
    rats: HashMap<u16, (u64, bool)>,
}

impl Ifd {
    fn one(&self, tag: u16) -> Option<u32> {
        self.nums.get(&tag)?.first().copied()
    }
}

impl Tiff {
    /// Opens a TIFF/DNG and returns it with the offset of its first IFD.
    fn open(path: &Path) -> io::Result<(Tiff, u64)> {
        Self::open_at(File::open(path)?, 0)
    }
    fn open_at(f: File, base: u64) -> io::Result<(Tiff, u64)> {
        let mut t = Tiff { f, le: true, base };
        let head = t.bytes(0, 8)?;
        t.le = &head[..2] == b"II";
        if !matches!(&head[..2], b"II" | b"MM") || t.u16(&head[2..]) != 42 {
            return Err(bad("not a TIFF/DNG file"));
        }
        let first = t.u32(&head[4..]) as u64;
        Ok((t, first))
    }
    fn bytes(&mut self, off: u64, len: usize) -> io::Result<Vec<u8>> {
        self.f.seek(SeekFrom::Start(self.base + off))?;
        let mut b = vec![0; len];
        self.f.read_exact(&mut b)?;
        Ok(b)
    }
    fn u16(&self, b: &[u8]) -> u16 {
        let a = [b[0], b[1]];
        if self.le { u16::from_le_bytes(a) } else { u16::from_be_bytes(a) }
    }
    fn u32(&self, b: &[u8]) -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        if self.le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }
    }
    fn ifd(&mut self, off: u64) -> io::Result<Ifd> {
        let count = self.bytes(off, 2)?;
        let n = self.u16(&count) as usize;
        let raw = self.bytes(off + 2, n * 12)?;
        let mut ifd = Ifd::default();
        for (i, e) in raw.chunks_exact(12).enumerate() {
            let (tag, typ, count) = (self.u16(&e[0..]), self.u16(&e[2..]), self.u32(&e[4..]) as usize);
            if matches!(typ, 5 | 10) {
                ifd.rats.insert(tag, (self.u32(&e[8..]) as u64, typ == 10)); // 8 bytes: always stored elsewhere
                continue;
            }
            let size = match typ {
                1 | 2 | 7 => 1,
                3 => 2,
                4 | 13 => 4,
                _ => continue,
            };
            let pos = if size * count <= 4 { off + 2 + i as u64 * 12 + 8 } else { self.u32(&e[8..]) as u64 };
            if size == 1 {
                ifd.blobs.insert(tag, (pos, count));
                continue;
            }
            // A damaged file can claim billions of values; no preview tag comes near this.
            if count > 1 << 16 {
                continue;
            }
            let data = self.bytes(pos, size * count)?;
            let values = data.chunks_exact(size).map(|c| if size == 2 { self.u16(c) as u32 } else { self.u32(c) });
            ifd.nums.insert(tag, values.collect());
        }
        Ok(ifd)
    }
    fn text(&mut self, ifd: &Ifd, tag: u16, max: usize) -> Option<String> {
        let &(pos, len) = ifd.blobs.get(&tag)?;
        if len > max {
            return None;
        }
        let b = self.bytes(pos, len).ok()?;
        Some(String::from_utf8_lossy(&b).trim_end_matches('\0').trim().to_string()).filter(|s| !s.is_empty())
    }
    fn rational(&mut self, ifd: &Ifd, tag: u16) -> Option<f64> {
        let &(pos, signed) = ifd.rats.get(&tag)?;
        let b = self.bytes(pos, 8).ok()?;
        let (n, d) = (self.u32(&b), self.u32(&b[4..]));
        let (n, d) = if signed { (n as i32 as f64, d as i32 as f64) } else { (n as f64, d as f64) };
        (d != 0.0).then(|| n / d)
    }
    /// Width and height from the frame header of the JPEG at `off`.
    fn jpeg_size(&mut self, off: u64) -> Option<(u32, u32)> {
        let head = self.bytes(off, 64 << 10).or_else(|_| self.bytes(off, 4 << 10)).ok()?;
        jpeg_size(&head)
    }
}

/// Width and height from a JPEG's frame header (SOFn), if it comes before the image data.
pub fn jpeg_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    let (_, r) = crate::xmp::jpeg_segments(jpeg)
        .into_iter()
        .find(|(m, r)| matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) && r.len() >= 5)?;
    let be = |i: usize| u16::from_be_bytes([jpeg[r.start + i], jpeg[r.start + i + 1]]) as u32;
    Some((be(3), be(1)))
}

/// What the camera recorded, as the Metadata panel shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exif {
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// Exposure time in seconds.
    pub shutter: Option<f64>,
    pub aperture: Option<f64>,
    /// Exposure compensation in EV.
    pub compensation: Option<f64>,
    pub iso: Option<u32>,
    pub focal_length: Option<f64>,
    /// DateTimeOriginal as "YYYY-MM-DD HH:MM:SS": sorting by date, stacks and rename's {date} use it.
    pub created: Option<String>,
}

fn exif(t: &mut Tiff, ifd0: &Ifd) -> Exif {
    let camera = t.text(ifd0, 272, 128);
    let Some(e) = ifd0.one(34665).and_then(|o| t.ifd(o as u64).ok()) else { return Exif { camera, ..Exif::default() } };
    Exif {
        camera,
        lens: t.text(&e, 42036, 256),
        shutter: t.rational(&e, 33434),
        aperture: t.rational(&e, 33437),
        compensation: t.rational(&e, 37380),
        iso: e.one(34855),
        focal_length: t.rational(&e, 37386),
        created: t
            .text(&e, 36867, 32)
            .filter(|s| s.len() >= 19)
            .map(|s| format!("{}-{}-{} {}", &s[0..4], &s[5..7], &s[8..10], &s[11..19])),
    }
}

/// A JPEG file's EXIF, orientation and pixel size, from its first segments.
pub fn jpeg_file_info(path: &Path) -> io::Result<(Exif, u32, Option<(u32, u32)>)> {
    let mut head = Vec::new();
    File::open(path)?.take(256 << 10).read_to_end(&mut head)?;
    let size = jpeg_size(&head);
    let app1 = crate::xmp::jpeg_segments(&head).into_iter().find(|(m, r)| *m == 0xE1 && head[r.clone()].starts_with(b"Exif\0\0"));
    let Some((_, r)) = app1 else { return Ok((Exif::default(), 1, size)) };
    let (mut t, first) = Tiff::open_at(File::open(path)?, r.start as u64 + 6)?;
    let ifd0 = t.ifd(first)?;
    Ok((exif(&mut t, &ifd0), ifd0.one(274).unwrap_or(1), size))
}

#[derive(Debug)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    jxl: bool,
    tile: (u32, u32),
    /// (offset, length) of each strip or tile.
    parts: Vec<(u64, u64)>,
}

pub struct Info {
    /// JPEG and JPEG XL previews, smallest first.
    pub previews: Vec<Preview>,
    /// EXIF orientation; previews are stored unrotated, like Bridge's.
    pub orientation: u32,
    /// When the previews were rendered (unix seconds), if the file says.
    pub rendered: Option<u64>,
    /// From the file's XMP, only read when asked for.
    pub rating: Option<i64>,
    pub label: Option<String>,
    /// Camera, exposure and capture time: a converted DNG's file date is the conversion date, so sorting by date
    /// and stacks need the EXIF one.
    pub exif: Exif,
}

/// Where IFD0's XMP value lives, so it can be replaced.
pub struct XmpAt {
    pub le: bool,
    /// File position of the 12-byte IFD entry (count at +4, offset at +8).
    pub entry: u64,
    pub pos: u64,
    pub len: usize,
}

pub fn xmp_location(path: &Path) -> io::Result<Option<XmpAt>> {
    let (mut t, first) = Tiff::open(path)?;
    let count = t.bytes(first, 2)?;
    let n = t.u16(&count) as usize;
    let raw = t.bytes(first + 2, n * 12)?;
    for (i, e) in raw.chunks_exact(12).enumerate() {
        if t.u16(&e[0..]) == XMP && matches!(t.u16(&e[2..]), 1 | 7) {
            let (len, entry) = (t.u32(&e[4..]) as usize, first + 2 + i as u64 * 12);
            let pos = if len <= 4 { entry + 8 } else { t.u32(&e[8..]) as u64 };
            return Ok(Some(XmpAt { le: t.le, entry, pos, len }));
        }
    }
    Ok(None)
}

pub fn info(path: &Path, with_xmp: bool) -> io::Result<Info> {
    let (mut t, first) = Tiff::open(path)?;
    let ifd0 = t.ifd(first)?;
    let mut ifds = Vec::new();
    for &sub in ifd0.nums.get(&330).into_iter().flatten() {
        ifds.push(t.ifd(sub as u64)?);
    }
    let mut previews: Vec<Preview> = std::iter::once(&ifd0)
        .chain(&ifds)
        // RGB or YCbCr only: Camera Raw's "fast load data" proxies are reduced-size too, but LinearRaw (34892).
        // Raw files' camera JPEGs carry no photometric tag.
        .filter(|d| {
            d.one(254) == Some(1)
                && matches!(d.one(259), Some(OLD_JPEG | JPEG | JPEG_XL))
                && d.one(262).is_none_or(|p| matches!(p, 2 | 6))
        })
        .filter_map(|d| {
            let (offs, lens) = match (d.nums.get(&513), d.nums.get(&514), d.nums.get(&324)) {
                (Some(o), Some(l), _) => (o, l),
                (_, _, Some(o)) => (o, d.nums.get(&325)?),
                _ => (d.nums.get(&273)?, d.nums.get(&279)?),
            };
            let (width, height) = match (d.one(256), d.one(257)) {
                (Some(w), Some(h)) => (w, h),
                _ => t.jpeg_size(*offs.first()? as u64)?,
            };
            let tile = (d.one(322).unwrap_or(width), d.one(323).unwrap_or(height));
            let parts = offs.iter().zip(lens).map(|(&o, &l)| (o as u64, l as u64)).collect();
            Some(Preview { width, height, jxl: d.one(259) == Some(JPEG_XL), tile, parts })
        })
        .collect();
    previews.sort_by_key(|p| p.width.max(p.height));
    let rendered = t.text(&ifd0, PREVIEW_DATE, 64).and_then(|s| unix_time(&s));
    let xmp = if with_xmp { t.text(&ifd0, XMP, 16 << 20).unwrap_or_default() } else { String::new() };
    Ok(Info {
        previews,
        orientation: ifd0.one(274).unwrap_or(1),
        rendered,
        rating: xmp_value(&xmp, "xmp:Rating").and_then(|v| v.parse::<f64>().ok()).map(|r| r as i64),
        label: xmp_value(&xmp, "xmp:Label").filter(|l| !l.is_empty()).map(str::to_string),
        exif: exif(&mut t, &ifd0),
    })
}

/// The smallest preview whose long edge is at least `edge` (the largest if none is), as JPEG bytes.
pub fn jpeg(path: &Path, edge: u32) -> io::Result<Vec<u8>> {
    let list = info(path, false)?.previews;
    let p = list.iter().find(|p| p.width.max(p.height) >= edge).or(list.last()).ok_or_else(|| bad("no preview"))?;
    let (mut t, _) = Tiff::open(path)?;
    if !p.jxl {
        // ponytail: one-strip JPEG only, which is what Camera Raw and DNG Converter write; multi-strip isn't stitched.
        let &[(off, len)] = p.parts.as_slice() else { return Err(bad("multi-part JPEG preview")) };
        return t.bytes(off, len as usize);
    }
    let (w, h) = (p.width as usize, p.height as usize);
    let across = p.width.div_ceil(p.tile.0) as usize;
    let mut rgb = vec![0u8; w * h * 3];
    for (i, &(off, len)) in p.parts.iter().enumerate() {
        let (tw, th, tile) = decode_jxl(&t.bytes(off, len as usize)?)?;
        let (x0, y0) = (i % across * p.tile.0 as usize, i / across * p.tile.1 as usize);
        // Edge tiles may be padded past the image; copy only the part inside it.
        let cols = tw.min(w.saturating_sub(x0));
        for y in 0..th.min(h.saturating_sub(y0)) {
            let dst = ((y0 + y) * w + x0) * 3;
            rgb[dst..dst + cols * 3].copy_from_slice(&tile[y * tw * 3..(y * tw + cols) * 3]);
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 90)
        .encode(&rgb, p.width as u16, p.height as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| bad(e.to_string()))?;
    Ok(out)
}

/// One JPEG XL codestream to 8-bit RGB in its own colour space (sRGB for Camera Raw previews).
fn decode_jxl(bytes: &[u8]) -> io::Result<(usize, usize, Vec<u8>)> {
    let image = jxl_oxide::JxlImage::builder().read(bytes).map_err(|e| bad(e.to_string()))?;
    let render = image.render_frame(0).map_err(|e| bad(e.to_string()))?;
    let mut stream = render.stream();
    let (w, h, c) = (stream.width() as usize, stream.height() as usize, stream.channels() as usize);
    let mut buf = vec![0u8; w * h * c];
    stream.write_to_buffer(&mut buf);
    let rgb = match c {
        3 => buf,
        1 => buf.iter().flat_map(|&v| [v, v, v]).collect(),
        _ => buf.chunks_exact(c).flat_map(|p| [p[0], p[1], p[2]]).collect(),
    };
    Ok((w, h, rgb))
}

/// `key="value"` or `<key>value</key>` from an XMP packet.
pub fn xmp_value<'a>(xmp: &'a str, key: &str) -> Option<&'a str> {
    if let Some(i) = xmp.find(&format!("{key}=\"")) {
        return xmp[i + key.len() + 2..].split('"').next();
    }
    let open = format!("<{key}>");
    let i = xmp.find(&open)?;
    xmp[i + open.len()..].split('<').next()
}

/// "2026-12-09T15:01:41+01:00" (also "Z" or no zone) to unix seconds.
fn unix_time(s: &str) -> Option<u64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi, se) = (n(11, 13)?, n(14, 16)?, n(17, 19)?);
    // Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's days_from_civil).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    let zone = match s.get(19..20) {
        Some(sign @ ("+" | "-")) => (n(20, 22)? * 3600 + n(23, 25)? * 60) * if sign == "-" { -1 } else { 1 },
        _ => 0,
    };
    u64::try_from(days * 86400 + h * 3600 + mi * 60 + se - zone).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_xmp_values() {
        assert_eq!(unix_time("2026-12-09T15:01:41+01:00"), Some(1796824901));
        assert_eq!(unix_time("2026-12-09T14:01:41Z"), Some(1796824901));
        assert_eq!(unix_time("2025-02-28T23:00:00-01:00"), unix_time("2025-03-01T00:00:00Z"));
        assert_eq!(unix_time("garbage"), None);
        let xmp = r#"<rdf:Description xmp:Rating="3" xmp:Label="Select"><xmp:CreatorTool>x</xmp:CreatorTool>"#;
        assert_eq!(xmp_value(xmp, "xmp:Rating"), Some("3"));
        assert_eq!(xmp_value(xmp, "xmp:Label"), Some("Select"));
        assert_eq!(xmp_value(xmp, "xmp:CreatorTool"), Some("x"));
        assert_eq!(xmp_value(xmp, "xmp:Nope"), None);
    }

    /// A NEF's two camera JPEGs (no size tags: read from the JPEG) and its EXIF; skipped where it isn't on this PC.
    #[test]
    fn raw_camera_jpegs_and_exif() {
        let nef = Path::new(&std::env::var("USERPROFILE").unwrap()).join(r"Pictures\test\raw\20260420_0139.NEF");
        if !std::fs::metadata(&nef).is_ok_and(|m| !crate::fs::online_only(&m)) {
            return eprintln!("skipped: {} not on this PC", nef.display());
        }
        let i = info(&nef, false).unwrap();
        let sizes: Vec<_> = i.previews.iter().map(|p| (p.width, p.height, p.jxl)).collect();
        assert_eq!(sizes, [(1620, 1080, false), (6016, 4016, false)]);
        let e = &i.exif;
        assert_eq!(e.camera.as_deref(), Some("NIKON D750"));
        assert!(e.shutter.is_some_and(|s| s > 0.0) && e.aperture.is_some_and(|a| a >= 1.0), "{e:?}");
        assert!(e.iso.is_some() && e.focal_length.is_some() && e.compensation.is_some(), "{e:?}");
        assert!(e.created.as_deref().is_some_and(|c| c.starts_with("2026-04-20 ")), "{e:?}");
        assert_eq!(jpeg_size(&jpeg(&nef, 512).unwrap()), Some((1620, 1080)));
    }

    /// EXIF inside a JPEG file (an APP1 segment holding a TIFF structure); skipped where the folder is absent.
    #[test]
    fn jpeg_file_exif() {
        let dir = Path::new(&std::env::var("USERPROFILE").unwrap()).join(r"Pictures\test\jpeg");
        let Some(jpg) = std::fs::read_dir(&dir).ok().and_then(|d| {
            d.flatten().map(|e| e.path()).find(|p| {
                p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg"))
                    && std::fs::metadata(p).is_ok_and(|m| !crate::fs::online_only(&m))
            })
        }) else {
            return eprintln!("skipped: no local JPEG in {}", dir.display());
        };
        let (exif, orientation, size) = jpeg_file_info(&jpg).unwrap();
        assert!(exif.created.is_some() && exif.camera.is_some(), "{exif:?}");
        assert!((1..=8).contains(&orientation));
        assert!(size.is_some_and(|(w, h)| w > 100 && h > 100), "{size:?}");
    }

    /// Runs against the HDR merges in Downloads\test (Camera Raw 17, JPEG XL previews); skipped where they're absent.
    #[test]
    fn previews_decode_from_a_camera_raw_dng() {
        let dng = Path::new(&std::env::var("USERPROFILE").unwrap()).join(r"Downloads\test\20250710_0005-HDR.dng");
        if !dng.exists() {
            return eprintln!("skipped: {} not found", dng.display());
        }
        let i = info(&dng, true).unwrap();
        let sizes: Vec<_> = i.previews.iter().map(|p| (p.width, p.jxl)).collect();
        // A 256 px JPEG and a 1024 px JPEG XL ("Medium" previews); the fast-load-data proxies are left out.
        assert_eq!(sizes, [(256, false), (1024, true)], "{:?}", i.previews);
        assert_eq!((i.orientation, i.rendered), (1, unix_time("2025-08-04T11:16:31+02:00")));
        assert_eq!(i.label.as_deref(), Some("Review"));
        for (edge, name) in [(256, "256"), (2048, "largest")] {
            let jpg = jpeg(&dng, edge).unwrap();
            assert_eq!(&jpg[..2], [0xFF, 0xD8], "not a JPEG");
            let out = std::env::temp_dir().join(format!("dng-preview-{name}.jpg"));
            std::fs::write(&out, jpg).unwrap();
            eprintln!("wrote {}", out.display());
        }
    }
}
