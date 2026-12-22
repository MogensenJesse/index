//! Export: photos as JPEG, PNG, WebP or AVIF files at a size, through the libvips pipeline Index shares with Image
//! Optimizer (the vips-pipeline crate: mozjpeg, libwebp, AV1, colour profiles). A JPEG or other image file is read by
//! libvips, a DNG gives the preview Camera Raw rendered into it, and a raw file, or a DNG whose settings changed since
//! that preview, goes through DNG Converter first (into a temp folder) so its edits are in. Upright by the EXIF orientation, as exports carry no EXIF. Several photos
//! at once; never overwrites a file.
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use vips_pipeline::{Fit, ImageFormat, Output, Profile, Source};

use crate::fs::{self, name};
use crate::{convert, tiff};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Jpg,
    Png,
    Webp,
    Avif,
}

impl Format {
    fn image(self) -> ImageFormat {
        match self {
            Format::Jpg => ImageFormat::Jpeg,
            Format::Png => ImageFormat::Png,
            Format::Webp => ImageFormat::WebP,
            Format::Avif => ImageFormat::Avif,
        }
    }
}

/// One export setting (a row of the Export panel): every photo is written once per row.
#[derive(Clone, Debug, Deserialize)]
pub struct Row {
    /// The full size, a scale, a width, a height or a long edge; never larger than the photo.
    pub size: Fit,
    pub format: Format,
    /// Added to the photo's name: "-web" makes photo-web.jpg.
    pub suffix: String,
    /// 1 to 100, for JPEG, WebP and AVIF. PNG is always lossless.
    pub quality: u8,
    /// sRGB, Display P3 or the photo's own; rows saved before there was a choice are sRGB.
    #[serde(default)]
    pub profile: Profile,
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

/// `dir\stem.ext`, or `stem (2).ext`, `stem (3).ext`... when that's on disk or `taken` by another file of this export
/// (kept in lower case, as Windows names ignore case): an export never overwrites a file, nor writes one twice.
pub fn free_name(dir: &Path, stem: &str, ext: &str, taken: &mut HashSet<String>) -> PathBuf {
    (1..)
        .map(|n| dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") }))
        .find(|p| !p.exists() && taken.insert(p.to_string_lossy().to_lowercase()))
        .expect("a free name")
}

/// Every file of the export, per photo and row, named before any is written: photos exported side by side then never
/// pick the same name (photo.NEF and photo.jpg would both want photo.jpg).
fn names(files: &[PathBuf], rows: &[Row], dest: &Path) -> Vec<Vec<PathBuf>> {
    let mut taken = HashSet::new();
    let name = |f: &PathBuf, r: &Row, taken: &mut HashSet<String>| {
        let stem = f.file_stem().unwrap_or_default().to_string_lossy();
        free_name(dest, &format!("{stem}{}", r.suffix), r.format.image().extension(), taken)
    };
    files.iter().map(|f| rows.iter().map(|r| name(f, r, &mut taken)).collect()).collect()
}

/// A DNG's preview JPEG and the DNG's orientation, which the preview itself doesn't carry.
fn preview(dng: &Path) -> io::Result<(Vec<u8>, u32)> {
    tiff::preview(dng, u32::MAX).map(|p| (p.jpeg, p.orientation))
}

/// One photo, once per row, into the files named for it. `temp` holds the DNGs `rendered` for this export.
fn export(f: &Path, rendered: bool, rows: &[Row], names: &[PathBuf], temp: &Path) -> Result<(), String> {
    let dng = if rendered {
        let dng = temp.join(f.file_name().unwrap_or_default()).with_extension("dng");
        if !dng.is_file() {
            return Err("DNG Converter didn't render it".into()); // it exits 0 even when it fails
        }
        let read = preview(&dng);
        let _ = std::fs::remove_file(&dng);
        Some(read)
    } else if fs::ext(f) == "dng" {
        Some(preview(f))
    } else {
        None
    };
    let dng = dng.transpose().map_err(|e| e.to_string())?;
    let path = f.to_string_lossy();
    let src = match &dng {
        Some((jpeg, _)) => Source::Bytes(jpeg),
        None => Source::File(&path), // libvips reads it, EXIF orientation included
    };
    for (row, name) in rows.iter().zip(names) {
        let quality = if matches!(row.format, Format::Png) { 100 } else { row.quality.clamp(1, 100) }; // below 100 PNG is a 256-colour palette
        let out = Output { fit: row.size, format: row.format.image(), quality, profile: row.profile };
        fs::save_atomic(name, |tmp| {
            vips_pipeline::export(&src, dng.as_ref().map(|d| d.1), &out, &tmp.to_string_lossy()).map_err(io::Error::other)
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Exports the photos into `dest` (made if missing), several at once, reporting after each photo, until `stop` is set. `exe` is DNG
/// Converter, for raw files and the `outdated` DNGs, whose own preview is older than their settings.
pub fn run(exe: Option<&Path>, files: &[PathBuf], outdated: &HashSet<PathBuf>, rows: &[Row], dest: &Path, stop: &AtomicBool, report: impl Fn(&Progress) + Sync) {
    let renders = |f: &PathBuf| fs::is_raw(f) || outdated.contains(f);
    crate::start_vips();
    let p = Mutex::new(Progress { total: files.len(), dest: dest.to_string_lossy().into_owned(), ..Progress::default() });
    report(&p.lock().unwrap());
    let temp = std::env::temp_dir().join(format!("index-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp); // a DNG left from an earlier run would make DNG Converter rename the new one
    if let Err(e) = std::fs::create_dir_all(dest) {
        p.lock().unwrap().failed.push(format!("{}: {e}", dest.display()));
    } else {
        let names = names(files, rows, dest);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        // A photo per thread (the encoders are single-threaded), each with a share of the cores for libvips' own.
        let pool = |work: &[(&PathBuf, &Vec<PathBuf>)]| {
            let workers = cores.min(work.len());
            vips_pipeline::set_concurrency(cores / workers.max(1));
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                for _ in 0..workers {
                    s.spawn(|| {
                        while let Some(&(f, names)) = work.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| !stop.load(Ordering::SeqCst)) {
                            let result = if renders(f) && exe.is_none() {
                                Err(convert::MISSING.into())
                            } else {
                                export(f, renders(f), rows, names, &temp)
                            };
                            let mut p = p.lock().unwrap();
                            if let Err(e) = result {
                                p.failed.push(format!("{}: {e}", name(f)));
                            }
                            p.done += 1;
                            report(&p);
                        }
                    });
                }
            });
        };
        // What DNG Converter renders goes through it a batch at a time; everything else in one go, so no thread waits for the
        // slowest photo of a batch.
        let (raws, others): (Vec<_>, Vec<_>) = files.iter().zip(&names).partition(|(f, _)| renders(f));
        pool(&others);
        // As many as Convert runs at once; two of the same name (from two folders) never in one run: their DNGs would
        // share a name in the temp folder.
        let stem = |f: &PathBuf| f.file_stem().map(|s| s.to_string_lossy().to_lowercase());
        let mut batches: Vec<Vec<_>> = Vec::new();
        for r in raws {
            match batches.last_mut() {
                Some(b) if b.len() < convert::BATCH && !b.iter().any(|&(f, _)| stem(f) == stem(r.0)) => b.push(r),
                _ => batches.push(vec![r]),
            }
        }
        for batch in batches.iter().take_while(|_| !stop.load(Ordering::SeqCst)) {
            if let Some(exe) = exe
                && std::fs::create_dir_all(&temp).is_ok()
            {
                let _ = convert::dng(exe, &temp, &batch.iter().map(|(f, _)| *f).collect::<Vec<_>>()); // each DNG is checked as it's read
            }
            pool(batch);
        }
        vips_pipeline::set_concurrency(cores); // My Style and previews use libvips too
    }
    let _ = std::fs::remove_dir_all(&temp);
    let mut p = p.into_inner().unwrap();
    p.finished = true;
    report(&p);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg;
    use vips_pipeline::libvips::VipsImage;

    #[test]
    fn names_never_overwrite_nor_repeat() {
        let dir = std::env::temp_dir().join(format!("index-export-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.jpg"), b"x").unwrap();
        let mut taken = HashSet::new();
        let picked = [("a", "jpg"), ("A", "jpg"), ("b", "png")].map(|(stem, ext)| free_name(&dir, stem, ext, &mut taken));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(picked.map(|p| name(&p)), ["a (2).jpg", "A (3).jpg", "b.png"], "on disk, then taken in any case");
    }

    /// Two photos with the same name and a missing PDF, as a 200px JPEG and a half-size Display P3 WebP each.
    #[test]
    fn exports_rows_side_by_side() {
        let dir = std::env::temp_dir().join(format!("index-export-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let jpg = jpeg::encode(&vec![128; 400 * 300 * 3], 400, 300, 90).unwrap();
        let photos = [dir.join("photo.jpg"), dir.join("b").join("photo.jpg")];
        photos.iter().for_each(|f| std::fs::write(f, &jpg).unwrap());
        let rows = [
            Row { size: Fit::Edge(200), format: Format::Jpg, suffix: "-web".into(), quality: 80, profile: Profile::Srgb },
            Row { size: Fit::Scale(0.5), format: Format::Webp, suffix: String::new(), quality: 90, profile: Profile::P3 },
        ];
        let out = dir.join("Export");
        let last = Mutex::new(Progress::default());
        run(None, &[photos[0].clone(), photos[1].clone(), dir.join("notes.pdf")], &HashSet::new(), &rows, &out, &AtomicBool::new(false), |p| *last.lock().unwrap() = p.clone());
        let p = last.into_inner().unwrap();
        let stopped = Mutex::new(Progress::default());
        run(None, &photos, &HashSet::new(), &rows, &dir.join("Stopped"), &AtomicBool::new(true), |p| *stopped.lock().unwrap() = p.clone());
        let stopped = stopped.into_inner().unwrap();
        assert_eq!((stopped.finished, stopped.done, std::fs::read_dir(dir.join("Stopped")).unwrap().count()), (true, 0, 0));
        let size = |n: &str| {
            let img = VipsImage::new_from_file(out.join(n).to_str().unwrap()).unwrap();
            (img.get_width(), img.get_height())
        };
        let sizes = ["photo-web.jpg", "photo-web (2).jpg", "photo.webp", "photo (2).webp"].map(size);
        let webp = std::fs::read(out.join("photo.webp")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(p.finished && p.done == 3, "{:?}", p.failed);
        assert_eq!(p.failed.len(), 1, "the PDF is reported, not exported");
        assert_eq!(sizes, [(200, 150); 4]);
        assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
        assert!(webp.windows(4).any(|w| w == b"ICCP"), "the P3 profile is embedded");
    }

    /// A copy of a DNG, 3 stops darker since its preview was rendered, exports dark: DNG Converter renders a DNG's
    /// settings as they are now, and its own preview is only right without the change.
    #[test]
    #[ignore = "needs DNG Converter and the test photos (INDEX_TEST_DNG)"]
    fn outdated_dngs_export_with_their_settings() {
        let Some(exe) = convert::converter() else { return eprintln!("skipped: no DNG Converter") };
        let dngs = std::fs::read_dir(crate::test_photos("INDEX_TEST_DNG")).into_iter().flatten().flatten().map(|e| e.path());
        let Some(photo) = dngs.into_iter().find(|p| fs::ext(p) == "dng" && fs::is_local(p)) else { return eprintln!("skipped: no DNG on this PC") };
        let dir = std::env::temp_dir().join(format!("index-export-outdated-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("photo.dng");
        std::fs::copy(&photo, &copy).unwrap();
        let darker = crate::xmp::sliders(&[("Exposure2012".into(), -4.0)]).unwrap();
        crate::xmp::update(&copy, |x| crate::xmp::set_develop(x, &darker)).unwrap();
        let rows = [Row { size: Fit::Edge(400), format: Format::Png, suffix: String::new(), quality: 100, profile: Profile::Srgb }];
        let brightness = |outdated: HashSet<PathBuf>, to: &str| {
            let failed = Mutex::new(Vec::new());
            run(Some(&exe), std::slice::from_ref(&copy), &outdated, &rows, &dir.join(to), &AtomicBool::new(false), |p| *failed.lock().unwrap() = p.failed.clone());
            assert!(failed.lock().unwrap().is_empty(), "{failed:?}");
            let img = VipsImage::new_from_file(dir.join(to).join("photo.png").to_str().unwrap()).unwrap();
            vips_pipeline::libvips::ops::avg(&img).unwrap()
        };
        let (old, new) = (brightness(HashSet::new(), "old"), brightness([copy.clone()].into(), "new"));
        std::fs::remove_dir_all(&dir).unwrap();
        eprintln!("brightness: {old:.0} from its preview, {new:.0} rendered");
        assert!(new < old * 0.6, "{old} then {new}");
    }

    /// Times exporting the first `$INDEX_BENCH_N` (default 20) DNG and JPEG files of `$INDEX_BENCH` (read only) as
    /// full-size JPEGs and 2048 px WebPs, into a temporary folder. `cargo test --release --lib bench_export -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_export() {
        let Some(folder) = std::env::var_os("INDEX_BENCH") else { return };
        let n = std::env::var("INDEX_BENCH_N").ok().and_then(|n| n.parse().ok()).unwrap_or(20);
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path()).filter(|p| matches!(fs::ext(p).as_str(), "dng" | "jpg") && fs::is_local(p)).collect();
        files.sort();
        files.truncate(n);
        let dir = std::env::temp_dir().join(format!("index-export-bench-{}", std::process::id()));
        let rows = [
            Row { size: Fit::Full, format: Format::Jpg, suffix: String::new(), quality: 90, profile: Profile::Srgb },
            Row { size: Fit::Edge(2048), format: Format::Webp, suffix: String::new(), quality: 80, profile: Profile::Srgb },
        ];
        let start = std::time::Instant::now();
        let last = Mutex::new(Progress::default());
        run(None, &files, &HashSet::new(), &rows, &dir, &AtomicBool::new(false), |p| *last.lock().unwrap() = p.clone());
        let p = last.into_inner().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("export {} photos: {:.2?} ({} failed)", p.done, start.elapsed(), p.failed.len());
    }
}
