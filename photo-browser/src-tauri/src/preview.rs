//! The `bv` image protocol: `http://bv.localhost/<256|1024|full>/<encoded path>?v=<date>`. Every preview comes from
//! the photo itself: a DNG's rendered previews, a raw file's camera JPEG, a JPEG or PNG as it is. "256" for raw and
//! JPEG files is a small JPEG made once and kept in the app's cache folder, so a grid never decodes 24 MP images.
use std::hash::{Hash, Hasher};
use std::io;
use std::path::Path;

use crate::{convert, dng, fs};

/// Long edge a grid thumbnail is decoded to at least (tiles are up to 320 px, on high-DPI screens).
const EDGE: u32 = 512;

/// The image bytes and their content type, or None for anything that isn't a local photo Index previews.
pub fn serve(thumbs: &Path, url_path: &str) -> Option<(Vec<u8>, &'static str)> {
    let (size, file) = url_path.trim_start_matches('/').split_once('/')?;
    let file = std::path::PathBuf::from(percent_encoding::percent_decode_str(file).decode_utf8().ok()?.as_ref());
    let meta = std::fs::metadata(&file).ok()?;
    // Never a file that would download (online-only), never a folder.
    if !meta.is_file() || fs::online_only(&meta) {
        return None;
    }
    let ext = file.extension()?.to_string_lossy().to_lowercase();
    let raw = convert::is_raw(&file);
    let jpeg = |b: Vec<u8>| Some((b, "image/jpeg"));
    match (ext.as_str(), size) {
        ("png", _) => Some((std::fs::read(&file).ok()?, "image/png")),
        ("gif", _) => Some((std::fs::read(&file).ok()?, "image/gif")),
        ("webp", _) => Some((std::fs::read(&file).ok()?, "image/webp")),
        ("avif", _) => Some((std::fs::read(&file).ok()?, "image/avif")),
        ("dng", "256") => jpeg(dng::jpeg(&file, EDGE).ok()?),
        ("dng", "1024") => jpeg(dng::jpeg(&file, 1024).ok()?),
        ("dng", "full") => jpeg(dng::jpeg(&file, u32::MAX).ok()?),
        ("jpg" | "jpeg", "1024" | "full") => jpeg(std::fs::read(&file).ok()?),
        // NEF: the camera's medium JPEG (1620 px) for "1024", its full-size one for "full".
        (_, "1024") if raw => jpeg(dng::jpeg(&file, 1024).ok()?),
        (_, "full") if raw => jpeg(dng::jpeg(&file, u32::MAX).ok()?),
        ("jpg" | "jpeg", "256") => jpeg(thumb(thumbs, &file, &meta, || std::fs::read(&file))?),
        (_, "256") if raw => jpeg(thumb(thumbs, &file, &meta, || dng::jpeg(&file, EDGE))?),
        _ => None,
    }
}

/// The cached thumbnail of `file`, made from `source` (a JPEG) the first time. Keyed by path, size and modified
/// time, so an edited file gets a new one.
// ponytail: the cache is never pruned (about 80 KB a photo); clear old files on start if it grows too large.
fn thumb(dir: &Path, file: &Path, meta: &std::fs::Metadata, source: impl FnOnce() -> io::Result<Vec<u8>>) -> Option<Vec<u8>> {
    let mut h = std::hash::DefaultHasher::new(); // fixed keys: the same file maps to the same name every run
    (file.to_string_lossy().to_lowercase(), meta.len(), meta.modified().ok()).hash(&mut h);
    let cached = dir.join(format!("{:016x}.jpg", h.finish()));
    if let Ok(b) = std::fs::read(&cached) {
        return Some(b);
    }
    let source = source().ok()?;
    // A JPEG the decoder can't handle (CMYK, damaged) is shown as it is.
    let Ok(small) = scale(&source, EDGE) else { return Some(source) };
    // Written under a unique name and renamed, so a request in parallel never reads half a file.
    let tmp = dir.join(format!("{:016x}-{}.tmp", h.finish(), std::process::id() as u64 ^ small.len() as u64));
    if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&tmp, &small).is_ok() && std::fs::rename(&tmp, &cached).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Some(small)
}

/// A JPEG decoded at the smallest scale (1/2, 1/4, 1/8) that keeps its long edge at least `edge`, re-encoded.
pub fn scale(jpeg: &[u8], edge: u32) -> io::Result<Vec<u8>> {
    let bad = |e: String| io::Error::new(io::ErrorKind::InvalidData, e);
    let mut d = jpeg_decoder::Decoder::new(jpeg);
    d.read_info().map_err(|e| bad(e.to_string()))?;
    let info = d.info().ok_or_else(|| bad("no JPEG header".into()))?;
    let long = info.width.max(info.height) as f64;
    if long > edge as f64 {
        let f = edge as f64 / long;
        d.scale((info.width as f64 * f).ceil() as u16, (info.height as f64 * f).ceil() as u16).map_err(|e| bad(e.to_string()))?;
    }
    let pixels = d.decode().map_err(|e| bad(e.to_string()))?;
    let info = d.info().ok_or_else(|| bad("no JPEG header".into()))?;
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => pixels,
        jpeg_decoder::PixelFormat::L8 => pixels.iter().flat_map(|&v| [v, v, v]).collect(),
        other => return Err(bad(format!("{other:?} JPEG"))),
    };
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85)
        .encode(&rgb, info.width, info.height, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| bad(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera JPEG from a NEF becomes a small thumbnail once, then comes from the cache; skipped where absent.
    #[test]
    fn raw_thumbnails_are_made_once() {
        let nef = Path::new(&std::env::var("USERPROFILE").unwrap()).join(r"Pictures\test\raw\20260420_0139.NEF");
        if !std::fs::metadata(&nef).is_ok_and(|m| !fs::online_only(&m)) {
            return eprintln!("skipped: {} not on this PC", nef.display());
        }
        let dir = std::env::temp_dir().join(format!("index-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let url = format!("/256/{}", percent_encoding::utf8_percent_encode(&nef.to_string_lossy(), percent_encoding::NON_ALPHANUMERIC));
        let (first, kind) = serve(&dir, &url).unwrap();
        let files = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
        let (again, _) = serve(&dir, &url).unwrap();
        let (full, _) = serve(&dir, &url.replacen("/256/", "/full/", 1)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kind, "image/jpeg");
        let (w, h) = dng::jpeg_size(&first).unwrap();
        assert!(w.max(h) >= EDGE && w.max(h) < 1620, "thumbnail {w}x{h}");
        assert_eq!((files, first), (1, again), "one cached file, served again");
        assert_eq!(dng::jpeg_size(&full), Some((6016, 4016)), "full is the camera's own JPEG");
        assert!(serve(&dir, "/256/C%3A%5CWindows%5Cwin.ini").is_none(), "only photos");
    }
}
