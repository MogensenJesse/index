//! Raw files to DNG with Adobe DNG Converter's command line. By default in two passes: uncompressed DNGs into a temp
//! folder, whose raw data quantize.rs rounds under its noise, then those as lossless JPEG XL DNGs (about half the size
//! of lossless JPEG). The other `Compression`s take one pass. Each DNG gets a full-size preview rendered with the raw's
//! .xmp edits. Once a DNG checks out, the raw file, its .xmp and its .acr (Camera Raw's AI data) move to `Originals`.
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::fs::name;
use crate::{quantize, tiff};

/// Subfolder the converted raw files and their sidecars move to.
pub(crate) const ORIGINALS: &str = "Originals";
/// Files per DNG Converter run: progress moves after each run. With -mp a run converts its files in parallel.
/// Measured on 8 local NEFs (8-core PC): 6 per run without -mp 12.5 s, 8 per run with -mp 7.4 s, two -mp runs of 4
/// at once 6.6 s. ponytail: run two batches at once (threads + shared progress) if the last ~10% matters.
pub(crate) const BATCH: usize = 8;

/// What the app says when a job needs DNG Converter and `converter` finds none.
pub const MISSING: &str = "Adobe DNG Converter wasn't found. Install it (free, from adobe.com), then try again.";

pub fn converter() -> Option<PathBuf> {
    let exe = PathBuf::from(std::env::var_os("ProgramFiles")?).join(r"Adobe\Adobe DNG Converter\Adobe DNG Converter.exe");
    exe.is_file().then_some(exe)
}

#[derive(Clone, Default, Serialize)]
pub struct Progress {
    pub total: usize,
    pub done: usize,
    /// "file name: reason" for each file that wasn't converted, or whose original stayed where it was.
    pub failed: Vec<String>,
    /// New DNGs whose raw file had AI edits (an .acr): DNG Converter doesn't carry those over, so Camera Raw has to
    /// recompute them ("Update AI edits").
    pub ai: Vec<String>,
    pub finished: bool,
}

/// How the DNGs are compressed: the Convert button's and Get photos' choice. On three D750 NEFs: Rounded 33% of the
/// NEFs' size in 17 s, Lossless 64% in 17 s, Classic 76% in 3 s. DNG Converter's lossy JPEG XL (-lossyMosaicJXL)
/// came out at 36%, so it isn't offered.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Compression {
    /// Raw values rounded under the sensor's noise (quantize.rs), then lossless JPEG XL.
    #[default]
    Rounded,
    /// Lossless JPEG XL: every raw value as the camera wrote it.
    Lossless,
    /// Lossless JPEG, DNG's compression before JPEG XL: older apps open it.
    Classic,
}

/// Runs DNG Converter on `files` with `flags`, writing their DNGs into `dir`; -mp converts them in parallel.
fn adobe(exe: &Path, flags: &[&str], dir: &Path, files: &[impl AsRef<OsStr>]) -> io::Result<ExitStatus> {
    Command::new(exe).args(flags).args(["-mp", "-d"]).arg(dir).args(files).stdout(Stdio::null()).stderr(Stdio::null()).status()
}

/// One pass for export, into a temp folder: -c lossless compression, -p2 a full-size JPEG preview rendered with the
/// raw's .xmp edits.
pub fn dng(exe: &Path, dir: &Path, files: &[impl AsRef<OsStr>]) -> io::Result<ExitStatus> {
    adobe(exe, &["-c", "-p2"], dir, files)
}

/// Converts `files` into `dir` through `temp`: uncompressed (-u; -p0 no preview, the second pass renders it), rounded
/// by quantize.rs, then lossless JPEG XL with a full-size preview (-p2). A DNG quantize leaves alone or fails on goes
/// through as it is, so it ends up plain lossless.
fn shrunk(exe: &Path, temp: &Path, dir: &Path, files: &[&PathBuf]) -> io::Result<()> {
    let _ = fs::remove_dir_all(temp); // a DNG left from an earlier batch would make DNG Converter rename the new one
    fs::create_dir_all(temp)?;
    adobe(exe, &["-u", "-p0"], temp, files)?;
    let dngs: Vec<PathBuf> =
        files.iter().filter_map(|f| Some(temp.join(f.file_name()?).with_extension("dng"))).filter(|d| d.is_file()).collect();
    for d in &dngs {
        if let Err(e) = quantize::quantize(d) {
            eprintln!("{}: not rounded, stays lossless ({e})", d.display());
        }
    }
    // With no files DNG Converter would open its window and wait; finish() reports the missing DNGs instead.
    let done = if dngs.is_empty() { Ok(()) } else { adobe(exe, &["-losslessJXL", "-p2"], dir, &dngs).map(drop) };
    let _ = fs::remove_dir_all(temp);
    done
}

/// Converts raw files of one folder, reporting after each batch, until `stop` is set. Never overwrites a file.
pub fn run(exe: &Path, files: &[PathBuf], compression: Compression, stop: &AtomicBool, report: impl Fn(&Progress)) {
    let mut p = Progress { total: files.len(), ..Progress::default() };
    report(&p);
    let temp = std::env::temp_dir().join(format!("index-dng-{}", crate::fs::unique())); // its own, emptied per batch
    for batch in files.chunks(BATCH) {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        // DNG Converter would write a renamed copy next to an existing DNG; leave those files alone.
        let (todo, taken): (Vec<&PathBuf>, Vec<&PathBuf>) = batch.iter().partition(|f| !f.with_extension("dng").exists());
        p.failed.extend(taken.iter().map(|f| format!("{}: a DNG with this name already exists", name(f))));
        if let Some(dir) = todo.first().and_then(|f| f.parent()) {
            // Into the raw files' own folder. Its output is only Camera Raw's startup noise (missing AI models, GPU
            // off); the DNG check below is what tells success from failure.
            let one_pass = |flag| adobe(exe, &[flag, "-p2"], dir, &todo).map(drop);
            let converted = match compression {
                Compression::Rounded => shrunk(exe, &temp, dir, &todo),
                Compression::Lossless => one_pass("-losslessJXL"),
                Compression::Classic => one_pass("-c"),
            };
            match converted {
                Ok(_) => {
                    for f in &todo {
                        match finish(f) {
                            Ok(true) => {
                                let dng = f.with_extension("dng");
                                let _ = crate::xmp::update(&dng, crate::style::mark_ai_update); // listed under AI edits to update
                                p.ai.push(dng.to_string_lossy().into_owned());
                            }
                            Ok(false) => {}
                            Err(e) => p.failed.push(format!("{}: {e}", name(f))),
                        }
                    }
                }
                Err(e) => p.failed.extend(todo.iter().map(|f| format!("{}: not converted ({e})", name(f)))),
            }
        }
        p.done += batch.len();
        report(&p);
    }
    p.finished = true;
    report(&p);
}

/// Checks the raw file's new DNG and moves the raw file and its sidecars (.xmp, .acr, .xmp.bak) into `Originals`.
/// Returns whether it had AI edits (an .acr).
fn finish(raw: &Path) -> Result<bool, String> {
    // DNG Converter exits 0 even when it fails, so the DNG itself is the only proof.
    let dng = raw.with_extension("dng");
    if !tiff::info(&dng, false).is_ok_and(|i| !i.previews.is_empty()) {
        return Err("DNG Converter made no DNG with a preview".into());
    }
    let dir = raw.parent().ok_or("no folder")?.join(ORIGINALS);
    let acr = raw.with_extension("acr");
    let ai = acr.is_file();
    let moves: Vec<(PathBuf, PathBuf)> = std::iter::once(raw.to_path_buf())
        .chain(crate::fs::sidecars(raw))
        .filter(|f| f.is_file())
        .map(|from| {
            let to = dir.join(from.file_name().unwrap_or_default());
            (from, to)
        })
        .collect();
    // Check every target first, so a raw file never moves without its sidecars.
    if let Some((_, to)) = moves.iter().find(|(_, to)| to.exists()) {
        return Err(format!("converted, but {ORIGINALS}\\{} already exists, so the original stayed", name(to)));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("converted, but {ORIGINALS} couldn't be made ({e})"))?;
    for (from, to) in &moves {
        fs::rename(from, to).map_err(|e| format!("converted, but moving {} failed ({e})", name(from)))?;
    }
    Ok(ai)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Converts copies of up to two edited raw files from the user's photo folder in a temp folder; skipped when
    /// DNG Converter or the photos aren't there. Never touches the originals.
    #[test]
    #[ignore = "needs DNG Converter and the test photos (INDEX_TEST_RAW)"]
    fn converts_and_moves_originals_aside() {
        let Some(exe) = converter() else { return eprintln!("skipped: no DNG Converter") };
        let src = crate::test_photos("INDEX_TEST_RAW");
        let raws: Vec<PathBuf> = ["20260420_0139", "20260419_0233"].iter().map(|n| src.join(format!("{n}.NEF"))).collect();
        if !raws.iter().all(|r| r.is_file()) {
            return eprintln!("skipped: test photos not found");
        }
        let dir = std::env::temp_dir().join(format!("index-convert-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut copies = Vec::new();
        for r in &raws {
            for f in [r.clone(), r.with_extension("xmp")] {
                fs::copy(&f, dir.join(f.file_name().unwrap())).unwrap();
            }
            copies.push(dir.join(r.file_name().unwrap()));
        }
        // A DNG already there blocks the second file, which must then stay untouched.
        fs::write(copies[1].with_extension("dng"), b"not a dng").unwrap();
        fs::write(copies[0].with_extension("acr"), b"ACR\0 AI data").unwrap(); // the first has AI edits
        let last = std::sync::Mutex::new(Progress::default());
        run(&exe, &copies, Compression::Rounded, &AtomicBool::new(false), |p| *last.lock().unwrap() = p.clone());
        let p = last.into_inner().unwrap();
        let first = &copies[0];
        let i = tiff::info(&first.with_extension("dng"), true).unwrap();
        let sizes = (fs::metadata(first.with_extension("dng")).map_or(0, |m| m.len()), fs::metadata(&raws[0]).unwrap().len());
        let moved = ["20260420_0139.NEF", "20260420_0139.xmp", "20260420_0139.acr"].map(|n| dir.join(ORIGINALS).join(n));
        let result = (p.finished, p.done, p.failed.len(), moved.iter().all(|m| m.is_file()), first.exists(), copies[1].exists());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result, (true, 2, 1, true, false, true), "{:?}", p.failed);
        assert_eq!(p.ai, [first.with_extension("dng").to_string_lossy()], "the photo with AI edits is listed");
        assert!(i.previews.last().is_some_and(|p| p.width.max(p.height) > 2048), "no full-size preview");
        assert_eq!(crate::xmp::rating_label(&i.xmp).1.as_deref(), Some("Approved"), "sidecar label carried into the DNG");
        // Rounded under the noise: under half the NEF (lossless JPEG XL alone stays near 70%).
        assert!(sizes.0 < sizes.1 / 2, "DNG {} bytes for a {} byte NEF", sizes.0, sizes.1);
    }

    /// DNG_SAMPLES=<folder of raw files>: each compression's size and time on copies of them (the folder is only read).
    #[test]
    #[ignore]
    fn compressions() {
        let exe = converter().expect("DNG Converter");
        let src = PathBuf::from(std::env::var("DNG_SAMPLES").expect("DNG_SAMPLES"));
        let raws: Vec<PathBuf> = fs::read_dir(&src).unwrap().flatten().map(|e| e.path()).filter(|p| crate::fs::is_raw(p)).collect();
        let raw: u64 = raws.iter().map(|r| fs::metadata(r).unwrap().len()).sum();
        for c in [Compression::Rounded, Compression::Lossless, Compression::Classic] {
            let dir = std::env::temp_dir().join(format!("index-dng-{c:?}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            let copies: Vec<PathBuf> = raws.iter().map(|r| dir.join(r.file_name().unwrap())).collect();
            for (r, c) in raws.iter().zip(&copies) {
                fs::copy(r, c).unwrap();
            }
            let t = std::time::Instant::now();
            let last = std::sync::Mutex::new(Progress::default());
            run(&exe, &copies, c, &AtomicBool::new(false), |p| *last.lock().unwrap() = p.clone());
            let dngs: u64 = copies.iter().map(|f| fs::metadata(f.with_extension("dng")).map_or(0, |m| m.len())).sum();
            let previews = copies.iter().all(|f| tiff::info(&f.with_extension("dng"), true).is_ok_and(|i| !i.previews.is_empty()));
            println!("{c:?}: {:.0}% of the raw files in {:?}; previews {previews}; failed {:?}", 100.0 * dngs as f64 / raw as f64, t.elapsed(), last.into_inner().unwrap().failed);
            fs::remove_dir_all(&dir).unwrap();
        }
    }
}
