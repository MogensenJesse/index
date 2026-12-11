//! Export: photos as JPEG or PNG files at a size, from the best rendering Index can read. A JPEG is its own pixels, a
//! PNG is decoded, a DNG gives the preview Camera Raw rendered into it, and a raw file goes through DNG Converter
//! first (into a temp folder) so its .xmp edits are in. Upright by the EXIF orientation, as exports carry no EXIF.
//! Never overwrites a file.
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use fast_image_resize::{PixelType, ResizeOptions, Resizer, images::Image};
use serde::{Deserialize, Serialize};

use crate::{bad, convert, fs, jpeg, tiff};

/// Files per DNG Converter run, as in convert.rs: progress moves after each.
const BATCH: usize = 8;

/// How big an export is: the full size, a scale, a width, a height or a long edge, in pixels.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum Size {
    Full,
    Scale(f64),
    Width(u32),
    Height(u32),
    Edge(u32),
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Jpg,
    Png,
}

/// One export setting (a row of the Export panel): every photo is written once per row.
#[derive(Clone, Debug, Deserialize)]
pub struct Row {
    pub size: Size,
    pub format: Format,
    /// Added to the photo's name: "-web" makes photo-web.jpg.
    pub suffix: String,
    /// JPEG quality, 1 to 100.
    pub quality: u8,
}

#[derive(Clone, Default, Serialize)]
pub struct Progress {
    pub total: usize,
    pub done: usize,
    /// "file name: reason" for each photo that wasn't exported.
    pub failed: Vec<String>,
    pub finished: bool,
    /// The folder the files went to.
    pub dest: String,
}

/// The output size of a `w`×`h` photo. ponytail: never larger than the source; an enlarged preview adds no detail.
pub fn target(w: u32, h: u32, size: Size) -> (u32, u32) {
    let f = match size {
        Size::Full => 1.0,
        Size::Scale(s) => s,
        Size::Width(x) => x as f64 / w as f64,
        Size::Height(x) => x as f64 / h as f64,
        Size::Edge(x) => x as f64 / w.max(h) as f64,
    }
    .clamp(0.0, 1.0);
    (((w as f64 * f).round() as u32).max(1), ((h as f64 * f).round() as u32).max(1))
}

/// RGB pixels turned upright by EXIF orientation 3 (180°), 6 (90° clockwise) or 8 (90° counter-clockwise); others
/// stay as they are (ponytail: the mirrored 2, 4, 5 and 7 too, as in the app's own views).
pub fn upright(rgb: &[u8], w: u32, h: u32, orientation: u32) -> (Vec<u8>, u32, u32) {
    let (w, h) = (w as usize, h as usize);
    let at = |x: usize, y: usize| &rgb[(y * w + x) * 3..][..3];
    let (ow, oh) = if matches!(orientation, 6 | 8) { (h, w) } else { (w, h) };
    let src = |x: usize, y: usize| match orientation {
        3 => at(w - 1 - x, h - 1 - y),
        6 => at(y, h - 1 - x),
        8 => at(w - 1 - y, x),
        _ => at(x, y),
    };
    let out = (0..oh).flat_map(|y| (0..ow).flat_map(move |x| src(x, y).iter().copied())).collect();
    (out, ow as u32, oh as u32)
}

/// `dir\stem.ext`, or `stem (2).ext`, `stem (3).ext`... when that's taken: an export never overwrites a file.
pub fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..)
        .map(|n| dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") }))
        .find(|p| !p.exists())
        .expect("a free name")
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A JPEG decoded to RGB.
fn decode_jpeg(bytes: &[u8]) -> io::Result<(Vec<u8>, u32, u32)> {
    let mut d = jpeg_decoder::Decoder::new(bytes);
    let pixels = d.decode().map_err(|e| bad(e.to_string()))?;
    let info = d.info().ok_or_else(|| bad("no JPEG header"))?;
    let channels = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => 3,
        jpeg_decoder::PixelFormat::L8 => 1,
        other => return Err(bad(format!("{other:?} JPEG"))),
    };
    Ok((jpeg::rgb(pixels, channels), info.width as u32, info.height as u32))
}

/// A PNG decoded to RGB. ponytail: transparency is dropped (photos rarely have any); blend onto a colour if needed.
fn decode_png(path: &Path) -> io::Result<(Vec<u8>, u32, u32)> {
    let mut d = png::Decoder::new(BufReader::new(std::fs::File::open(path)?));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| bad(e.to_string()))?;
    let mut buf = vec![0; r.output_buffer_size().ok_or_else(|| bad("PNG too large"))?];
    let info = r.next_frame(&mut buf).map_err(|e| bad(e.to_string()))?;
    buf.truncate(info.buffer_size());
    let rgb = match info.color_type.samples() {
        2 => buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0]]).collect(), // grey + alpha
        c => jpeg::rgb(buf, c),
    };
    Ok((rgb, info.width, info.height))
}

/// The photo's pixels (RGB, as stored) and its EXIF orientation. `temp` holds the DNGs rendered from raw files.
fn pixels(f: &Path, temp: &Path) -> Result<(Vec<u8>, u32, u32, u32), String> {
    let ext = f.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let (jpeg, orientation) = match ext.as_str() {
        "jpg" | "jpeg" => (std::fs::read(f), tiff::jpeg_file_info(f).map_or(1, |i| i.1)),
        "png" => return decode_png(f).map(|(p, w, h)| (p, w, h, 1)).map_err(|e| e.to_string()),
        "dng" => (tiff::jpeg(f, u32::MAX), tiff::info(f, false).map_or(1, |i| i.orientation)),
        _ if fs::is_raw(f) => {
            let dng = temp.join(f.file_name().unwrap_or_default()).with_extension("dng");
            if !dng.is_file() {
                return Err("DNG Converter didn't render it".into()); // it exits 0 even when it fails
            }
            let read = (tiff::jpeg(&dng, u32::MAX), tiff::info(&dng, false).map_or(1, |i| i.orientation));
            let _ = std::fs::remove_file(&dng);
            read
        }
        _ => return Err("can't export this type of file".into()),
    };
    let (rgb, w, h) = jpeg.and_then(|j| decode_jpeg(&j)).map_err(|e| e.to_string())?;
    Ok((rgb, w, h, orientation))
}

/// One photo, once per row, into `dest`.
fn export(f: &Path, rows: &[Row], dest: &Path, temp: &Path) -> Result<(), String> {
    let (rgb, w, h, orientation) = pixels(f, temp)?;
    let turned = matches!(orientation, 6 | 8);
    let src = Image::from_vec_u8(w, h, rgb, PixelType::U8x3).map_err(|e| e.to_string())?;
    let stem = f.file_stem().unwrap_or_default().to_string_lossy();
    for row in rows {
        // The size is asked of the upright photo; resize first (less to turn), then turn.
        let (tw, th) = if turned { target(h, w, row.size) } else { target(w, h, row.size) };
        let (sw, sh) = if turned { (th, tw) } else { (tw, th) };
        let mut small = Image::new(sw, sh, PixelType::U8x3);
        Resizer::new().resize(&src, &mut small, &ResizeOptions::new()).map_err(|e| e.to_string())?; // Lanczos3
        let (px, ow, oh) = upright(small.buffer(), sw, sh, orientation);
        let (bytes, ext) = match row.format {
            Format::Jpg => (jpeg::encode(&px, ow as u16, oh as u16, row.quality.clamp(1, 100)), "jpg"),
            Format::Png => (encode_png(&px, ow, oh), "png"),
        };
        let path = free_name(dest, &format!("{stem}{}", row.suffix), ext);
        bytes.and_then(|b| fs::write_atomic(&path, &b)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn encode_png(rgb: &[u8], w: u32, h: u32) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let mut writer = e.write_header().map_err(|e| bad(e.to_string()))?;
    writer.write_image_data(rgb).map_err(|e| bad(e.to_string()))?;
    writer.finish().map_err(|e| bad(e.to_string()))?;
    Ok(out)
}

/// Exports the photos into `dest` (made if missing), reporting after each photo. `exe` is DNG Converter, for raw files.
pub fn run(exe: Option<&Path>, files: &[PathBuf], rows: &[Row], dest: &Path, report: impl Fn(&Progress)) {
    let mut p = Progress { total: files.len(), dest: dest.to_string_lossy().into_owned(), ..Progress::default() };
    report(&p);
    let temp = std::env::temp_dir().join(format!("index-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp); // a DNG left from an earlier run would make DNG Converter rename the new one
    match std::fs::create_dir_all(dest) {
        Err(e) => p.failed.push(format!("{}: {e}", dest.display())),
        Ok(()) => {
            for batch in files.chunks(BATCH) {
                let raws: Vec<&PathBuf> = batch.iter().filter(|f| fs::is_raw(f)).collect();
                if let (Some(exe), false) = (exe, raws.is_empty()) {
                    if std::fs::create_dir_all(&temp).is_ok() {
                        let _ = convert::dng(exe, &temp, &raws); // each DNG is checked as it's read
                    }
                }
                for f in batch {
                    let result = if fs::is_raw(f) && exe.is_none() {
                        Err("Adobe DNG Converter wasn't found; install it (free, from adobe.com) to export raw files".into())
                    } else {
                        export(f, rows, dest, &temp)
                    };
                    if let Err(e) = result {
                        p.failed.push(format!("{}: {e}", name(f)));
                    }
                    p.done += 1;
                    report(&p);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&temp);
    p.finished = true;
    report(&p);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_the_setting_and_never_enlarge() {
        assert_eq!(target(6000, 4000, Size::Full), (6000, 4000));
        assert_eq!(target(6000, 4000, Size::Scale(0.5)), (3000, 2000));
        assert_eq!(target(6000, 4000, Size::Edge(1080)), (1080, 720));
        assert_eq!(target(4000, 6000, Size::Edge(1080)), (720, 1080));
        assert_eq!(target(6000, 4000, Size::Width(1500)), (1500, 1000));
        assert_eq!(target(6000, 4000, Size::Height(1000)), (1500, 1000));
        assert_eq!(target(800, 600, Size::Edge(1080)), (800, 600), "a small photo stays its size");
        assert_eq!(target(800, 600, Size::Scale(2.0)), (800, 600));
    }

    #[test]
    fn turns_upright_by_orientation() {
        let px = [1, 1, 1, 2, 2, 2]; // 2×1: A then B
        assert_eq!(upright(&px, 2, 1, 1), (px.to_vec(), 2, 1));
        assert_eq!(upright(&px, 2, 1, 3), (vec![2, 2, 2, 1, 1, 1], 2, 1));
        assert_eq!(upright(&px, 2, 1, 6), (vec![1, 1, 1, 2, 2, 2], 1, 2), "90° clockwise: left goes to the top");
        assert_eq!(upright(&px, 2, 1, 8), (vec![2, 2, 2, 1, 1, 1], 1, 2), "90° counter-clockwise: left goes down");
    }

    #[test]
    fn names_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("index-export-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = free_name(&dir, "a-web", "jpg");
        std::fs::write(&first, b"x").unwrap();
        let second = free_name(&dir, "a-web", "jpg");
        std::fs::write(&second, b"x").unwrap();
        let third = free_name(&dir, "a-web", "jpg");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!([first, second, third].map(|p| name(&p)), ["a-web.jpg", "a-web (2).jpg", "a-web (3).jpg"]);
    }

    /// Exports a small JPEG made here, turned by orientation 6, as a 1080px JPEG and a half-size PNG.
    #[test]
    fn exports_jpeg_rows_upright() {
        let dir = std::env::temp_dir().join(format!("index-export-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("photo.jpg");
        std::fs::write(&src, jpeg::encode(&vec![128; 400 * 300 * 3], 400, 300, 90).unwrap()).unwrap();
        let rows = [
            Row { size: Size::Edge(200), format: Format::Jpg, suffix: "-web".into(), quality: 80 },
            Row { size: Size::Scale(0.5), format: Format::Png, suffix: String::new(), quality: 90 },
        ];
        let out = dir.join("Export");
        let last = std::sync::Mutex::new(Progress::default());
        run(None, &[src.clone(), dir.join("notes.pdf")], &rows, &out, |p| *last.lock().unwrap() = p.clone());
        let p = last.into_inner().unwrap();
        let web = jpeg::size(&std::fs::read(out.join("photo-web.jpg")).unwrap());
        let png_ok = out.join("photo.png").is_file();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(p.finished && p.done == 2, "{:?}", p.failed);
        assert_eq!(p.failed.len(), 1, "the PDF is reported, not exported");
        assert_eq!(web, Some((200, 150)));
        assert!(png_ok);
    }
}
