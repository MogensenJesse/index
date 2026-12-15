//! TIFF-based photos read straight from the file: the previews Camera Raw and DNG Converter render into DNGs, the
//! camera's own JPEGs inside raw files (NEF), and EXIF (also from JPEG files, whose EXIF is a TIFF structure).
//! JPEG previews are passed through; JPEG XL ones (DNG 1.7) are decoded and re-encoded as JPEG, because WebView2
//! can't show JPEG XL.
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::fs::{open_random, read_up_to};
use crate::{bad, dates, jpeg, xmp};

/// Raw files' camera JPEGs: offset and length in tags 513/514, the size only in the JPEG itself.
const OLD_JPEG: u32 = 6;
const JPEG: u32 = 7;
const JPEG_XL: u32 = 52546;
const XMP: u16 = 700;
const PREVIEW_DATE: u16 = 50971;

/// How much of a file is read at once when it's opened: its IFDs and EXIF are nearly always in it, so reading them
/// takes one read instead of dozens (each a round trip on a network drive or a cold disk).
const HEAD: u64 = 64 << 10;

struct Tiff {
    /// None for a TIFF structure held in memory (a JPEG's EXIF segment).
    f: Option<File>,
    /// The first HEAD bytes from `base`.
    head: Vec<u8>,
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
    /// File position and type of each of those values' 12-byte entry, so it can be pointed at a new value.
    entries: HashMap<u16, (u64, u16)>,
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
        Self::open_at(open_random(path)?, 0)
    }
    fn open_at(mut f: File, base: u64) -> io::Result<(Tiff, u64)> {
        f.seek(SeekFrom::Start(base))?;
        let head = read_up_to(&mut f, HEAD as usize)?;
        Self::start(Tiff { f: Some(f), head, le: true, base })
    }
    /// A TIFF structure that is all in `bytes`.
    fn in_memory(bytes: Vec<u8>) -> io::Result<(Tiff, u64)> {
        Self::start(Tiff { f: None, head: bytes, le: true, base: 0 })
    }
    fn start(mut t: Tiff) -> io::Result<(Tiff, u64)> {
        let head = t.bytes(0, 8)?;
        t.le = &head[..2] == b"II";
        if !matches!(&head[..2], b"II" | b"MM") || t.u16(&head[2..]) != 42 {
            return Err(bad("not a TIFF/DNG file"));
        }
        let first = t.u32(&head[4..]) as u64;
        Ok((t, first))
    }
    fn bytes(&mut self, off: u64, len: usize) -> io::Result<Vec<u8>> {
        if let Some(b) = usize::try_from(off).ok().and_then(|o| self.head.get(o..o.checked_add(len)?)) {
            return Ok(b.to_vec());
        }
        let f = self.f.as_mut().ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        f.seek(SeekFrom::Start(self.base + off))?;
        let mut b = vec![0; len];
        f.read_exact(&mut b)?;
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
                ifd.entries.insert(tag, (off + 2 + i as u64 * 12, typ));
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
    /// The first `n` RATIONAL values of a tag.
    fn rationals(&mut self, ifd: &Ifd, tag: u16, n: usize) -> Option<Vec<f64>> {
        let &(pos, signed) = ifd.rats.get(&tag)?;
        let b = self.bytes(pos, 8 * n).ok()?;
        let v = b.chunks_exact(8).map(|r| {
            let (n, d) = (self.u32(r), self.u32(&r[4..]));
            let (n, d) = if signed { (n as i32 as f64, d as i32 as f64) } else { (n as f64, d as f64) };
            if d == 0.0 { f64::NAN } else { n / d }
        });
        Some(v.collect())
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
        // The frame header is nearly always in the first 4 KB; a big EXIF segment can push it further.
        [4 << 10, 64 << 10].into_iter().find_map(|n| self.bytes(off, n).ok().and_then(|b| jpeg::size(&b)))
    }
}

/// What the camera recorded, as the Metadata panel shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
        created: t.text(&e, 36867, 32).and_then(|s| exif_date(&s)),
    }
}

/// EXIF's "YYYY:MM:DD HH:MM:SS" as "YYYY-MM-DD HH:MM:SS"; None for anything else. Read by character boundaries: a
/// broken byte from the camera arrives as a several-byte character.
fn exif_date(s: &str) -> Option<String> {
    Some(format!("{}-{}-{} {}", s.get(0..4)?, s.get(5..7)?, s.get(8..10)?, s.get(11..19)?))
}

/// What the camera measured besides the picture, for My Style: whether the flash fired, and the white balance it shot
/// with as red and blue gains (green is 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shot {
    pub flash: bool,
    pub wb: Option<(f64, f64)>,
}

pub fn shot(path: &Path) -> io::Result<Shot> {
    let (mut t, first) = Tiff::open(path)?;
    let ifd0 = t.ifd(first)?;
    let mut shot = Shot::default();
    // A DNG's AsShotNeutral: a grey's colour in camera terms, so the gains are its inverse.
    if let Some(n) = t.rationals(&ifd0, 50728, 3).filter(|n| n.iter().all(|v| *v > 0.0)) {
        shot.wb = Some((n[1] / n[0], n[1] / n[2]));
    }
    let Some(e) = ifd0.one(34665).and_then(|o| t.ifd(o as u64).ok()) else { return Ok(shot) };
    shot.flash = e.one(37385).is_some_and(|f| f & 1 == 1);
    if shot.wb.is_none() {
        shot.wb = nikon_wb(&mut t, &e);
    }
    Ok(shot)
}

/// A Nikon raw file's white balance gains: WB_RBLevels in its maker note, a TIFF of its own after "Nikon\0" and
/// 4 bytes.
fn nikon_wb(t: &mut Tiff, exif: &Ifd) -> Option<(f64, f64)> {
    let &(pos, len) = exif.blobs.get(&37500)?;
    if len < 18 || t.bytes(pos, 6).ok()? != b"Nikon\0" {
        return None;
    }
    let (mut note, first) = match &t.f {
        Some(f) => Tiff::open_at(f.try_clone().ok()?, t.base + pos + 10).ok()?,
        None => Tiff::in_memory(t.head.get(pos as usize + 10..)?.to_vec()).ok()?,
    };
    let ifd = note.ifd(first).ok()?;
    let rb = note.rationals(&ifd, 0x000C, 2)?;
    (rb[0] > 0.0 && rb[1] > 0.0).then(|| (rb[0], rb[1]))
}

/// A JPEG's EXIF, orientation and pixel size, from its first segments (`jpeg::head`).
pub fn jpeg_info(head: &[u8]) -> io::Result<(Exif, u32, Option<(u32, u32)>)> {
    let size = jpeg::size(head);
    let Some(r) = jpeg::app1(head, b"Exif\0\0") else { return Ok((Exif::default(), 1, size)) };
    let (mut t, first) = Tiff::in_memory(head[r].to_vec())?;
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
    /// From the file's XMP, only read when asked for (else 0 and none).
    pub rating: i64,
    pub label: Option<String>,
    /// Marked for Camera Raw to update its AI edits (see style::needs_ai_update).
    pub ai_update: bool,
    /// Camera, exposure and capture time: a converted DNG's file date is the conversion date, so sorting by date
    /// and stacks need the EXIF one.
    pub exif: Exif,
}

/// Where IFD0's XMP tag is, so it can be pointed at a new packet.
pub struct XmpAt {
    pub le: bool,
    /// File position of the 12-byte IFD entry (count at +4, offset at +8).
    pub entry: u64,
}

/// The XMP packet inside a DNG or TIFF, if it has one.
pub fn xmp(path: &Path) -> io::Result<Option<String>> {
    let (mut t, first) = Tiff::open(path)?;
    let ifd0 = t.ifd(first)?;
    Ok(t.text(&ifd0, XMP, 16 << 20))
}

/// IFD0's XMP tag, when it holds BYTE or UNDEFINED values.
pub fn xmp_location(path: &Path) -> io::Result<Option<XmpAt>> {
    let (mut t, first) = Tiff::open(path)?;
    let ifd0 = t.ifd(first)?;
    Ok(ifd0.entries.get(&XMP).filter(|(_, typ)| matches!(typ, 1 | 7)).map(|&(entry, _)| XmpAt { le: t.le, entry }))
}

/// The reduced-size previews, smallest first: a DNG's rendered ones, a raw file's camera JPEGs.
fn previews(t: &mut Tiff, ifd0: &Ifd) -> io::Result<Vec<Preview>> {
    let mut ifds = Vec::new();
    for &sub in ifd0.nums.get(&330).into_iter().flatten() {
        ifds.push(t.ifd(sub as u64)?);
    }
    let mut previews: Vec<Preview> = std::iter::once(ifd0)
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
    Ok(previews)
}

pub fn info(path: &Path, with_xmp: bool) -> io::Result<Info> {
    let (mut t, first) = Tiff::open(path)?;
    let ifd0 = t.ifd(first)?;
    let previews = previews(&mut t, &ifd0)?;
    let rendered = t.text(&ifd0, PREVIEW_DATE, 64).and_then(|s| dates::parse_iso(&s));
    let xmp = if with_xmp { t.text(&ifd0, XMP, 16 << 20).unwrap_or_default() } else { String::new() };
    let (rating, label) = xmp::rating_label(&xmp);
    let ai_update = crate::style::needs_ai_update(&xmp);
    Ok(Info { previews, orientation: ifd0.one(274).unwrap_or(1), rendered, rating, label, ai_update, exif: exif(&mut t, &ifd0) })
}

/// A photo's preview to show: the smallest whose long edge is at least `edge` (the largest if none is).
pub struct Shown {
    pub jpeg: Vec<u8>,
    /// It was JPEG XL, so decoded and encoded again: worth keeping.
    pub jxl: bool,
    /// EXIF orientation, which the preview itself doesn't carry.
    pub orientation: u32,
}

/// The preview for `edge`, from one read of the file's structure (no EXIF, no XMP).
pub fn preview(path: &Path, edge: u32) -> io::Result<Shown> {
    let (mut t, first) = Tiff::open(path)?;
    let ifd0 = t.ifd(first)?;
    let list = previews(&mut t, &ifd0)?;
    let p = pick(&list, edge).ok_or_else(|| bad("no preview"))?;
    Ok(Shown { jpeg: as_jpeg(&mut t, p)?, jxl: p.jxl, orientation: ifd0.one(274).unwrap_or(1) })
}

/// The preview for `edge` as JPEG bytes (see `preview`).
pub fn jpeg(path: &Path, edge: u32) -> io::Result<Vec<u8>> {
    preview(path, edge).map(|s| s.jpeg)
}

/// A preview's bytes: a JPEG as it is, JPEG XL tiles decoded and encoded as one JPEG.
fn as_jpeg(t: &mut Tiff, p: &Preview) -> io::Result<Vec<u8>> {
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
    jpeg::encode(&rgb, p.width as u16, p.height as u16, 90)
}

/// The smallest preview at least `edge` px long, else the largest.
fn pick(list: &[Preview], edge: u32) -> Option<&Preview> {
    list.iter().find(|p| p.width.max(p.height) >= edge).or(list.last())
}

/// One JPEG XL codestream to 8-bit RGB in its own colour space (sRGB for Camera Raw previews).
fn decode_jxl(bytes: &[u8]) -> io::Result<(usize, usize, Vec<u8>)> {
    let image = jxl_oxide::JxlImage::builder().read(bytes).map_err(|e| bad(e.to_string()))?;
    let render = image.render_frame(0).map_err(|e| bad(e.to_string()))?;
    let mut stream = render.stream();
    let (w, h, c) = (stream.width() as usize, stream.height() as usize, stream.channels() as usize);
    let mut buf = vec![0u8; w * h * c];
    stream.write_to_buffer(&mut buf);
    Ok((w, h, jpeg::rgb(buf, c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_dates() {
        assert_eq!(exif_date("2026:08:18 20:57:31").as_deref(), Some("2026-08-18 20:57:31"));
        assert_eq!(exif_date("20\u{FFFD}6:08:18 20:57:31"), None, "a broken byte, no crash");
        assert_eq!(exif_date("2026:08"), None);
    }

    /// A NEF's two camera JPEGs (no size tags: read from the JPEG) and its EXIF; skipped where it isn't on this PC.
    #[test]
    #[ignore = "needs the test photos (INDEX_TEST_RAW)"]
    fn raw_camera_jpegs_and_exif() {
        let nef = crate::test_photos("INDEX_TEST_RAW").join("20260420_0139.NEF");
        if !crate::fs::is_local(&nef) {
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
        assert_eq!(jpeg::size(&jpeg(&nef, 512).unwrap()), Some((1620, 1080)));
    }

    /// EXIF inside a JPEG file (an APP1 segment holding a TIFF structure); skipped where the folder is absent.
    #[test]
    #[ignore = "needs a folder of JPEGs (INDEX_TEST_JPEG)"]
    fn jpeg_file_exif() {
        let dir = crate::test_photos("INDEX_TEST_JPEG");
        let Some(jpg) = std::fs::read_dir(&dir).ok().and_then(|d| {
            d.flatten().map(|e| e.path()).find(|p| {
                p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg"))
                    && crate::fs::is_local(p)
            })
        }) else {
            return eprintln!("skipped: no local JPEG in {}", dir.display());
        };
        let (exif, orientation, size) = jpeg_info(&jpeg::head(&jpg).unwrap()).unwrap();
        assert!(exif.created.is_some() && exif.camera.is_some(), "{exif:?}");
        assert!((1..=8).contains(&orientation));
        assert!(size.is_some_and(|(w, h)| w > 100 && h > 100), "{size:?}");
    }

    /// Runs against an HDR merge from Camera Raw 17 (JPEG XL previews); skipped where they're absent.
    #[test]
    #[ignore = "needs an HDR DNG (INDEX_TEST_HDR_DNG)"]
    fn previews_decode_from_a_camera_raw_dng() {
        let dng = crate::test_photos("INDEX_TEST_HDR_DNG");
        if !dng.exists() {
            return eprintln!("skipped: {} not found", dng.display());
        }
        let i = info(&dng, true).unwrap();
        let sizes: Vec<_> = i.previews.iter().map(|p| (p.width, p.jxl)).collect();
        // A 256 px JPEG and a 1024 px JPEG XL ("Medium" previews); the fast-load-data proxies are left out.
        assert_eq!(sizes, [(256, false), (1024, true)], "{:?}", i.previews);
        assert_eq!((i.orientation, i.rendered), (1, dates::parse_iso("2025-08-04T11:16:31+02:00")));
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
