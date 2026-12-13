//! My Style: learns your Camera Raw look from photos you edited and writes it into unedited ones. Learning keeps, per
//! edited photo, what's in it (the CLIP model's 512 numbers, from its preview) and its settings minus the parts that
//! belong to that one photo (crop, healing, brushed masks...). Apply gives an unedited photo the settings of the most
//! similar one learned. Works on DNGs (their own XMP) and raw files (their .xmp sidecar); never on online-only files,
//! which reading would download. The memory is `style.json` in the app's settings folder.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::xmp::{self, Prop};
use crate::{clip, fs, tiff};

static RUNNING: AtomicBool = AtomicBool::new(false);
const DENOISE: &str = "needs-denoise";
/// Marks photos whose copied AI masks Camera Raw must recompute (Update on each mask).
const AI_MASK: &str = "update-ai-mask";
const LENS_PROFILE: &[&str] = &["crs:LensProfileName", "crs:LensProfileFilename", "crs:LensProfileDigest", "crs:LensProfileIsEmbedded"];
/// Photos fingerprinted at once.
const BATCH: usize = 16;

/// Where My Style keeps things: its memory file, and the folder the image model downloads into.
pub struct Dirs {
    pub memory: PathBuf,
    pub models: PathBuf,
}

#[derive(Default, Serialize, Deserialize)]
struct Memory {
    /// By photo key.
    photos: BTreeMap<String, Learned>,
    /// Photos Apply wrote into, by key: a hash of the settings written. Unchanged since, they aren't your style yet.
    applied: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Learned {
    path: String,
    camera: Option<String>,
    lens: Option<String>,
    denoise: bool,
    clip: Vec<f32>,
    settings: Vec<Prop>,
}

/// What the panel shows.
#[derive(Serialize)]
pub struct Info {
    pub learned: usize,
    /// The image model is on this PC; otherwise the first Learn or Apply downloads it.
    pub model: bool,
}

pub fn info(dirs: &Dirs) -> Result<Info, String> {
    Ok(Info { learned: load(&dirs.memory)?.photos.len(), model: clip::find(&dirs.models).is_some() })
}

/// Runs `learn` (folders or photos), `apply`, `clean` (photos) or `reset`, and returns its report: a line per photo
/// worth mentioning, then a summary. One run at a time; `progress` hears what's going on.
pub fn run(cmd: &str, paths: &[String], dirs: &Dirs, progress: &dyn Fn(&str)) -> Result<String, String> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("My Style is already running.".into());
    }
    let mut report = Vec::new();
    let result = match cmd {
        "learn" => learn(paths, dirs, progress, &mut report),
        "apply" => apply(paths, dirs, progress, &mut report),
        "clean" => clean(paths, &mut report),
        "reset" => reset(dirs, &mut report),
        _ => Err(format!("unknown style command {cmd}")),
    };
    RUNNING.store(false, Ordering::SeqCst);
    result.map(|()| report.join("\n"))
}

fn learn(paths: &[String], dirs: &Dirs, progress: &dyn Fn(&str), report: &mut Vec<String>) -> Result<(), String> {
    let mut mem = load(&dirs.memory)?;
    let mut todo = Vec::new();
    let found: Vec<PathBuf> = paths.iter().flat_map(|p| photos(Path::new(p), true, report)).collect();
    for photo in found {
        let Some(xmp) = readable(&photo, report) else { continue };
        if !xmp::is_edited(&xmp) {
            continue;
        }
        let settings = match xmp::develop(&xmp).and_then(|all| Ok((xmp::style_only(&all)?, all))) {
            Ok(s) => s,
            Err(e) => {
                report.push(format!("skip {}: {e}", name(&photo)));
                continue;
            }
        };
        if mem.applied.get(&key(&photo)) == Some(&hash(&settings.1)) {
            continue; // still exactly what Apply wrote: not reviewed, so not your style yet
        }
        todo.push((photo, settings));
    }
    let mut learned = 0;
    if !todo.is_empty() {
        let model = model(dirs, progress)?;
        for chunk in todo.chunks(BATCH) {
            progress(&format!("Learning · {} of {}", learned, todo.len()));
            let photos: Vec<PathBuf> = chunk.iter().map(|(p, _)| p.clone()).collect();
            for ((photo, (style, all)), print) in chunk.iter().zip(fingerprints(&model, &photos, report)) {
                let Some((clip, camera, lens)) = print else { continue };
                let learned_photo = Learned {
                    path: photo.to_string_lossy().into_owned(),
                    camera,
                    lens,
                    denoise: xmp::denoised(all),
                    clip,
                    settings: style.clone(),
                };
                mem.photos.insert(key(photo), learned_photo);
                learned += 1;
            }
        }
        save(&dirs.memory, &mem)?;
    }
    report.push(format!("Learned {learned} edited photo(s) ({} in memory).", mem.photos.len()));
    Ok(())
}

fn apply(paths: &[String], dirs: &Dirs, progress: &dyn Fn(&str), report: &mut Vec<String>) -> Result<(), String> {
    let mut mem = load(&dirs.memory)?;
    if mem.photos.is_empty() {
        return Err("Nothing learned yet: open a folder of edited photos and click This folder.".into());
    }
    let mut todo = Vec::new();
    let found: Vec<PathBuf> = paths.iter().flat_map(|p| photos(Path::new(p), false, report)).collect();
    for photo in found {
        let Some(xmp) = readable(&photo, report) else { continue };
        if xmp::is_edited(&xmp) {
            report.push(format!("skip {}: already edited", name(&photo)));
        } else {
            todo.push(photo);
        }
    }
    let learned: Vec<&Learned> = mem.photos.values().collect();
    let (mut done, mut ai, mut applied) = (0, 0, Vec::new());
    if !todo.is_empty() {
        let model = model(dirs, progress)?;
        for chunk in todo.chunks(BATCH) {
            progress(&format!("Applying · {} of {}", done, todo.len()));
            for (photo, print) in chunk.iter().zip(fingerprints(&model, chunk, report)) {
                let Some((clip, camera, lens)) = print else { continue };
                let like = nearest(&learned, &clip);
                let mut settings = like.settings.clone();
                if like.camera != camera {
                    settings.retain(|p| p.name() != "crs:CameraProfileDigest"); // digests are per camera model
                }
                if like.lens != lens && settings.iter().any(|p| p.name() == "crs:LensProfileSetup") {
                    settings.retain(|p| !LENS_PROFILE.contains(&p.name()) && p.name() != "crs:LensProfileSetup");
                    settings.push(Prop::Attr("crs:LensProfileSetup".into(), "LensDefaults".into())); // Camera Raw picks this lens's
                }
                let mut tags = Vec::new();
                if like.denoise {
                    tags.push(DENOISE);
                }
                if xmp::has_ai_mask(&settings) {
                    tags.push(AI_MASK);
                }
                let mut written = None;
                backup(photo);
                let wrote = xmp::update(photo, |x| {
                    let out = xmp::apply_style(x, &settings, &tags)?;
                    written = Some(hash(&xmp::develop(&out)?));
                    Ok(out)
                });
                match wrote {
                    Ok(()) => {
                        applied.push((key(photo), written.unwrap_or_default()));
                        done += 1;
                        ai += tags.contains(&AI_MASK) as usize;
                        let tags: String = tags.iter().map(|t| format!("  [{t}]")).collect();
                        report.push(format!("{}: styled like {}{tags}", name(photo), name(Path::new(&like.path))));
                    }
                    Err(e) => report.push(format!("skip {}: {e}", name(photo))),
                }
            }
        }
    }
    if !applied.is_empty() {
        mem.applied.extend(applied);
        save(&dirs.memory, &mem)?;
    }
    report.push(format!("Applied your style to {done} photo(s)."));
    if ai > 0 {
        report.push(format!("{ai} of them have AI masks to update: click AI-mask updates in My Style, then Update on each mask."));
    }
    Ok(())
}

fn clean(paths: &[String], report: &mut Vec<String>) -> Result<(), String> {
    let mut cleaned = 0;
    let found: Vec<PathBuf> = paths.iter().flat_map(|p| photos(Path::new(p), false, report)).collect();
    for photo in found {
        let Some(xmp) = readable(&photo, report) else { continue };
        if xmp::keywords_changed(&xmp, &[], &[DENOISE, AI_MASK]).is_ok_and(|x| x == xmp) {
            continue; // none to remove; an unreadable XMP is reported by the update below
        }
        backup(&photo);
        match xmp::update(&photo, |x| xmp::keywords_changed(x, &[], &[DENOISE, AI_MASK])) {
            Ok(()) => cleaned += 1,
            Err(e) => report.push(format!("skip {}: {e}", name(&photo))),
        }
    }
    report.push(format!("Removed helper keywords from {cleaned} photo(s)."));
    Ok(())
}

fn reset(dirs: &Dirs, report: &mut Vec<String>) -> Result<(), String> {
    let mut mem = load(&dirs.memory)?;
    if dirs.memory.is_file() {
        std::fs::copy(&dirs.memory, dirs.memory.with_extension("json.bak")).map_err(|e| format!("couldn't back up the memory: {e}"))?;
    }
    let forgot = std::mem::take(&mut mem.photos).len(); // keeps `applied`, so unreviewed output stays unlearnable
    save(&dirs.memory, &mem)?;
    report.push(format!("Forgot {forgot} learned photo(s). The previous memory is saved as style.json.bak."));
    Ok(())
}

/// The photos among `path` (itself, or what's in a folder and, with `deep`, its subfolders) that My Style works on.
fn photos(path: &Path, deep: bool, report: &mut Vec<String>) -> Vec<PathBuf> {
    if !path.is_dir() {
        if styleable(path) {
            return vec![path.to_path_buf()];
        }
        report.push(format!("skip {}: not a DNG or raw file", name(path)));
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            // Originals holds the raw files converted to DNG, with the same edits as their DNGs: learning both doubles them.
            if deep && !name(&p).starts_with('.') && name(&p) != crate::convert::ORIGINALS {
                out.extend(photos(&p, deep, report));
            }
        } else if styleable(&p) {
            out.push(p);
        }
    }
    out
}

fn styleable(path: &Path) -> bool {
    fs::is_raw(path) || fs::ext(path) == "dng"
}

/// The photo's XMP when it and its sidecar (for a raw file) are on this PC; None, reported, otherwise.
fn readable(photo: &Path, report: &mut Vec<String>) -> Option<String> {
    let sidecar = photo.with_extension("xmp");
    if !fs::is_local(photo) || (fs::is_raw(photo) && sidecar.exists() && !fs::is_local(&sidecar)) {
        report.push(format!("skip {}: online-only", name(photo)));
        return None;
    }
    match xmp::read(photo) {
        Ok(Some(x)) => Some(x),
        Ok(None) if fs::is_raw(photo) => Some(String::new()), // no sidecar yet: unedited
        Ok(None) => {
            report.push(format!("skip {}: no XMP", name(photo)));
            None
        }
        Err(e) => {
            report.push(format!("skip {}: {e}", name(photo)));
            None
        }
    }
}

/// What's in each photo (from its preview, upright), and its camera and lens; None, reported, when unreadable.
#[allow(clippy::type_complexity)]
fn fingerprints(model: &clip::Model, photos: &[PathBuf], report: &mut Vec<String>) -> Vec<Option<(Vec<f32>, Option<String>, Option<String>)>> {
    let read: Vec<Option<(Vec<u8>, tiff::Exif)>> = photos
        .iter()
        .map(|p| {
            let picture = tiff::info(p, false).map_err(|e| e.to_string()).and_then(|i| {
                let jpeg = tiff::jpeg(p, clip::SIDE as u32).map_err(|e| e.to_string())?;
                Ok((clip::input(&jpeg, i.orientation)?, i.exif))
            });
            picture.map_err(|e| report.push(format!("skip {}: no usable preview ({e})", name(p)))).ok()
        })
        .collect();
    let pictures: Vec<Vec<u8>> = read.iter().flatten().map(|(px, _)| px.clone()).collect();
    let mut prints = model.embed(&pictures).into_iter();
    read.into_iter().map(|r| r.map(|(_, exif)| (prints.next().unwrap_or_default(), exif.camera, exif.lens))).collect()
}

/// The learned photo most like `clip` (fingerprints have length 1, so the largest dot product).
fn nearest<'a>(learned: &[&'a Learned], clip: &[f32]) -> &'a Learned {
    let dot = |l: &Learned| l.clip.iter().zip(clip).map(|(a, b)| a * b).sum::<f32>();
    learned.iter().copied().max_by(|a, b| dot(a).total_cmp(&dot(b))).expect("something learned")
}

/// The image model, downloaded first when it isn't on this PC.
fn model(dirs: &Dirs, progress: &dyn Fn(&str)) -> Result<clip::Model, String> {
    let path = match clip::find(&dirs.models) {
        Some(p) => p,
        None => clip::download(&dirs.models, |share| progress(&format!("Downloading the image model · {}%", (share * 100.0) as u32)))?,
    };
    progress("Loading the image model…");
    clip::Model::load(&path)
}

/// Saves the XMP a write replaces: `photo.xmp.bak` for a raw file's sidecar, `photo.dng.xmp.bak` for a DNG.
fn backup(photo: &Path) {
    let to = if fs::is_raw(photo) { photo.with_extension("xmp.bak") } else { PathBuf::from(format!("{}.xmp.bak", photo.display())) };
    if let Ok(Some(x)) = xmp::read(photo) {
        let _ = std::fs::write(to, x);
    }
}

fn load(memory: &Path) -> Result<Memory, String> {
    match std::fs::read(memory) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("My Style's memory ({}) is unreadable: {e}", memory.display())),
        Err(_) => Ok(Memory::default()),
    }
}

fn save(memory: &Path, mem: &Memory) -> Result<(), String> {
    let json = serde_json::to_vec(mem).map_err(|e| e.to_string())?;
    if let Some(dir) = memory.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    fs::write_atomic(memory, &json).map_err(|e| format!("couldn't save My Style's memory: {e}"))
}

fn key(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().to_lowercase()
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// FNV-1a over the settings: the same on every run and version, unlike std's hasher.
fn hash(settings: &[Prop]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in settings {
        let (Prop::Attr(n, v) | Prop::Elem(n, v)) = p;
        for b in n.bytes().chain([0]).chain(v.bytes()).chain([0]) {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// The raw files and DNGs among `paths` that Apply marked for an AI mask update; online-only ones are skipped.
pub fn ai_masks(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|p| {
            let p = Path::new(p);
            let sidecar = p.with_extension("xmp");
            let local = if fs::is_raw(p) { fs::is_local(&sidecar) } else { fs::is_local(p) };
            styleable(p) && local && xmp::read(p).ok().flatten().is_some_and(|x| x.contains(&format!(">{AI_MASK}<")))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Learn, Apply, Clean and Reset on copies of a real DNG and raw file, with the image model; skipped where either
    /// is missing.
    #[test]
    fn learns_applies_and_forgets_on_copies() {
        let home = PathBuf::from(std::env::var("USERPROFILE").unwrap());
        let dng = home.join(r"Pictures\test\dng\20260818_0018.dng");
        let nef = home.join(r"Pictures\test\raw\20260420_0139.NEF");
        let dir = std::env::temp_dir().join(format!("index-style-{}", std::process::id()));
        let dirs = Dirs { memory: dir.join("settings").join("style.json"), models: dir.join("models") };
        if clip::find(&dirs.models).is_none() || ![&dng, &nef].iter().all(|p| p.is_file() && fs::is_local(p)) {
            return eprintln!("skipped: needs the image model and both photos on this PC");
        }
        std::fs::create_dir_all(dir.join("photos")).unwrap();
        let (dng, nef) = (dir.join("photos").join(dng.file_name().unwrap()), {
            std::fs::copy(&dng, dir.join("photos").join(dng.file_name().unwrap())).unwrap();
            std::fs::copy(&nef, dir.join("photos").join(nef.file_name().unwrap())).unwrap();
            dir.join("photos").join(nef.file_name().unwrap())
        });
        // The DNG becomes an edit with a look of its own; the NEF has no sidecar, so it's unedited.
        let look = vec![Prop::Attr("crs:Exposure2012".into(), "+0.85".into()), Prop::Attr("crs:CropTop".into(), "0.2".into())];
        xmp::update(&dng, |x| xmp::paste(x, &look, &["Basic tone".into(), "Crop".into()])).unwrap();
        let s = |cmd: &str, paths: &[&Path]| {
            let paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            run(cmd, &paths, &dirs, &|_| ()).unwrap()
        };
        let photos = dir.join("photos");

        assert!(s("learn", &[&photos]).ends_with("Learned 1 edited photo(s) (1 in memory)."));
        let applied = s("apply", &[&nef]);
        assert!(applied.contains("20260420_0139.NEF: styled like 20260818_0018.dng"), "{applied}");
        let sidecar = std::fs::read_to_string(nef.with_extension("xmp")).unwrap();
        assert!(xmp::is_edited(&sidecar) && sidecar.contains("crs:Exposure2012=\"+0.85\""), "{sidecar}");
        assert!(!sidecar.contains("CropTop") && sidecar.contains("crs:HasCrop=\"False\""), "the crop stays with its photo");

        assert!(s("apply", &[&nef]).contains("skip 20260420_0139.NEF: already edited"), "never overwrites an edit");
        assert!(s("learn", &[&photos]).ends_with("(1 in memory)."), "unreviewed output isn't learned");
        xmp::update(&nef, |x| xmp::keywords_changed(x, &[DENOISE], &[])).unwrap();
        assert!(s("clean", &[&nef, &dng]).ends_with("Removed helper keywords from 1 photo(s)."));
        assert!(!std::fs::read_to_string(nef.with_extension("xmp")).unwrap().contains(DENOISE));
        assert_eq!(info(&dirs).unwrap().learned, 1);
        assert!(s("reset", &[]).starts_with("Forgot 1 learned photo(s)."));
        assert_eq!((info(&dirs).unwrap().learned, load(&dirs.memory).unwrap().applied.len()), (0, 1));
        assert!(dirs.memory.with_extension("json.bak").is_file());
        assert!(run("apply", &[nef.to_string_lossy().into_owned()], &dirs, &|_| ()).unwrap_err().starts_with("Nothing learned yet"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Learns `$STYLE_LEARN` (a folder, read only) into a temp memory and applies it to the photos in `$STYLE_APPLY`
    /// (copies), printing the report and times. `cargo test real_folders -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_folders() {
        let (Some(learn), Some(apply)) = (std::env::var_os("STYLE_LEARN"), std::env::var_os("STYLE_APPLY")) else { return };
        let dir = std::env::temp_dir().join(format!("index-style-real-{}", std::process::id()));
        let dirs = Dirs { memory: dir.join("style.json"), models: dir.join("models") };
        for (cmd, path) in [("learn", learn), ("apply", apply)] {
            let start = std::time::Instant::now();
            let report = run(cmd, &[path.to_string_lossy().into_owned()], &dirs, &|_| ()).unwrap();
            eprintln!("{report}\n{cmd}: {:.1} s", start.elapsed().as_secs_f64());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_hash_tells_settings_apart() {
        let a = |v: &str| vec![Prop::Attr("crs:Exposure2012".into(), v.into())];
        assert_eq!((hash(&a("+1")), hash(&a("+1")).len()), (hash(&a("+1")), 16));
        assert_ne!(hash(&a("+1")), hash(&a("+2")));
        assert_ne!(hash(&[Prop::Attr("a".into(), "bc".into())]), hash(&[Prop::Attr("ab".into(), "c".into())]));
    }
}
