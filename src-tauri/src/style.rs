//! My Style: learns your Camera Raw editing from photos you edited and edits unedited ones the same way. Learning
//! keeps, per edited photo, how its unedited picture measures (`features`), what's in it (the CLIP model's 512
//! numbers), and its settings minus the parts that belong to that one photo (crop, healing, brushed masks...). Apply
//! takes the look (profile, curves, colour, masks) of the most fitting learned photo and predicts each slider and
//! named mask's strength for each photo (`predict`), from the photos you already edited in its folder ("key photos")
//! when there are enough, else from your other work. Works on DNGs (their own XMP) and raw files (their .xmp
//! sidecar); never on online-only files, which reading would download. The memory is `style.json` in the app's
//! settings folder.
mod clip;
mod features;
mod model;
mod predict;
mod rules;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs::name;
use crate::xmp::{self, Prop};
use crate::{dates, fs, tiff};
pub use rules::{mark_ai_update, needs_ai_update, unmark, unmark_ai_update};
use model::{Model, Seen, as_shot, fit_as_shot, guess, key_photos, look, typical_miss, with_predictions};

/// How a report line ends for a photo Apply wrote before and you haven't touched since.
const REDONE: &str = ", redone";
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
    /// What's in the unedited picture.
    clip: Vec<f32>,
    settings: Vec<Prop>,
    /// How the unedited picture measures (`features::read`); empty for photos learned before Index read those.
    #[serde(default)]
    features: Vec<f32>,
    /// Capture time, "YYYY-MM-DD HH:MM:SS".
    #[serde(default)]
    time: Option<String>,
    /// Of all its settings when learned: while they're unchanged, Learn needn't read the photo again.
    #[serde(default)]
    hash: String,
}

impl Learned {
    /// Measured as Learn now does.
    fn measured(&self) -> bool {
        self.features.len() == features::LEN
    }
    /// Your style: measured, and more than an exposure change. A photo only brightened to judge it is kept for its
    /// as-shot white balance alone.
    fn usable(&self) -> bool {
        self.measured() && !rules::exposure_only(&self.settings)
    }
    fn folder(&self) -> &Path {
        Path::new(&self.path).parent().unwrap_or(Path::new(""))
    }
    fn secs(&self) -> Option<u64> {
        dates::parse_iso(self.time.as_deref()?)
    }
}

/// How far a run is, for the panel's progress bar: `done` of `total`, or no count when `total` is 0.
#[derive(Serialize, Clone, Debug)]
pub struct Progress {
    pub text: String,
    pub done: usize,
    pub total: usize,
}

/// What the panel shows.
#[derive(Serialize)]
pub struct Info {
    pub learned: usize,
    /// The image model is on this PC; otherwise the first Learn or Apply downloads it.
    pub model: bool,
}

pub fn info(dirs: &Dirs) -> Result<Info, String> {
    let learned = load(&dirs.memory)?.photos.values().filter(|l| l.usable()).count();
    Ok(Info { learned, model: clip::find(&dirs.models).is_some() })
}

/// Runs `learn` (folders or photos), `apply`, `clean` (photos) or `reset`, and returns its report: a line per photo
/// worth mentioning, then a summary. One run at a time: the caller sees to that. `progress` hears what's going on.
pub fn run(cmd: &str, paths: &[String], dirs: &Dirs, progress: &dyn Fn(Progress)) -> Result<String, String> {
    let mut report = Vec::new();
    match cmd {
        "learn" => learn(paths, dirs, progress, &mut report),
        "apply" => apply(paths, dirs, progress, &mut report),
        "clean" => clean(paths, &mut report),
        "reset" => reset(dirs, &mut report),
        _ => Err(format!("unknown style command {cmd}")),
    }?;
    Ok(report.join("\n"))
}

fn learn(paths: &[String], dirs: &Dirs, progress: &dyn Fn(Progress), report: &mut Vec<String>) -> Result<(), String> {
    let mut mem = load(&dirs.memory)?;
    let found: Vec<PathBuf> = paths.iter().flat_map(|p| photos(Path::new(p), true, report)).collect();
    let learned = learn_into(&mut mem, found, dirs, &mut None, progress, "Learning", report)?;
    report.push(format!("Learned {learned} edited photo(s){} ({} in memory).", stopped(), mem.photos.values().filter(|l| l.usable()).count()));
    if let Some(line) = typical_miss(&mem) {
        report.push(line);
    }
    Ok(())
}

/// For a summary: what's done before Stop stays.
fn stopped() -> &'static str {
    if crate::STYLING.stopped() { ", then stopped" } else { "" }
}

/// Learns the edited photos among `found` into `mem` (and saves it); returns how many are your style (`usable`).
/// Photos only brightened to judge them are read too: Camera Raw saved their as-shot white balance, which is what
/// white balance is predicted from. `doing` starts the progress line. The image model is loaded into `loaded` when
/// needed, so a run that goes on to apply loads it once.
fn learn_into(
    mem: &mut Memory,
    found: Vec<PathBuf>,
    dirs: &Dirs,
    loaded: &mut Option<clip::Model>,
    progress: &dyn Fn(Progress),
    doing: &str,
    report: &mut Vec<String>,
) -> Result<usize, String> {
    let mut todo = Vec::new();
    for photo in found {
        let Some(xmp) = readable(&photo, report) else { continue };
        if !rules::is_edited(&xmp) {
            continue;
        }
        let settings = match xmp::develop(&xmp).and_then(|all| Ok((rules::style_only(&all)?, all))) {
            Ok(s) => s,
            Err(e) => {
                report.push(format!("skip {}: {e}", name(&photo)));
                continue;
            }
        };
        let h = hash(&settings.1);
        if mem.applied.get(&key(&photo)) == Some(&h) {
            continue; // still exactly what Apply wrote: not reviewed, so not your style yet
        }
        if mem.photos.get(&key(&photo)).is_some_and(|l| l.measured() && l.hash == h) {
            continue; // learned as it is
        }
        todo.push((photo, settings, h));
    }
    if todo.is_empty() {
        return Ok(0);
    }
    let model = loaded_model(loaded, dirs, progress)?;
    let mut learned = 0;
    for (n, chunk) in todo.chunks(BATCH).enumerate() {
        if crate::STYLING.stopped() {
            break;
        }
        let (done, total) = (n * BATCH, todo.len());
        progress(Progress { text: format!("{doing} · {done} of {total}"), done, total });
        let photos: Vec<PathBuf> = chunk.iter().map(|(p, ..)| p.clone()).collect();
        for ((photo, (style, all), h), before) in chunk.iter().zip(befores(model, &photos, true, report)) {
            let Some(b) = before else { continue };
            let learned_photo = Learned {
                path: photo.to_string_lossy().into_owned(),
                camera: b.exif.camera,
                lens: b.exif.lens,
                denoise: rules::denoised(all),
                clip: b.clip,
                settings: style.clone(),
                features: b.features,
                time: b.exif.created,
                hash: h.clone(),
            };
            learned += usize::from(learned_photo.usable());
            mem.photos.insert(key(photo), learned_photo);
        }
    }
    save(&dirs.memory, mem)?;
    Ok(learned)
}

fn apply(paths: &[String], dirs: &Dirs, progress: &dyn Fn(Progress), report: &mut Vec<String>) -> Result<(), String> {
    let mut mem = load(&dirs.memory)?;
    let mut todo = Vec::new();
    let found: Vec<PathBuf> = paths.iter().flat_map(|p| photos(Path::new(p), false, report)).collect();
    for photo in found {
        let Some(xmp) = readable(&photo, report) else { continue };
        let redo = unreviewed(&mem, &photo, &xmp);
        if rules::has_edit(&xmp) && !redo {
            report.push(format!("skip {}: already edited", name(&photo)));
        } else {
            let why = if redo { REDONE } else if rules::is_edited(&xmp) { ", replacing its exposure-only edit" } else { "" };
            todo.push((photo, why));
        }
    }
    // The photos you edited in these folders are key photos: learn them first, so editing a few and applying to the
    // rest is one step.
    let folders: BTreeSet<PathBuf> = todo.iter().filter_map(|(p, _)| p.parent().map(Path::to_path_buf)).collect();
    let mut loaded = None;
    let (todo, why): (Vec<PathBuf>, BTreeMap<PathBuf, &str>) = (todo.iter().map(|(p, _)| p.clone()).collect(), todo.into_iter().collect());
    if !todo.is_empty() {
        let mut quiet = Vec::new();
        // Not those just found unedited or Apply's own: they'd be read again only to be skipped.
        let again = |p: &PathBuf| matches!(why.get(p), Some(&"" | &REDONE));
        let edited: Vec<PathBuf> = folders.iter().flat_map(|f| photos(f, false, &mut quiet)).filter(|p| !again(p)).collect();
        let first = learn_into(&mut mem, edited, dirs, &mut loaded, progress, "Reading the photos you edited in this folder", &mut quiet)?;
        if first > 0 {
            report.push(format!("First read the {first} photo(s) you edited in this folder: they guide the rest."));
        }
    }
    let all: Vec<&Learned> = mem.photos.values().filter(|l| l.usable()).collect();
    if all.is_empty() {
        return Err(if mem.photos.is_empty() {
            "Nothing learned yet: open a folder of edited photos and click This folder.".into()
        } else {
            "My Style now learns from how photos looked before you edited them: click This folder again on your edited folders.".into()
        });
    }
    let in_folders = |l: &Learned| folders.iter().any(|f| l.folder().to_string_lossy().eq_ignore_ascii_case(&f.to_string_lossy()));
    let keys: Vec<&Learned> = all.iter().copied().filter(|l| in_folders(l)).collect();
    // Trained without the key photos, so their misses show how this shoot differs from the rest of your work.
    let others: Vec<&Learned> = all.iter().copied().filter(|l| !in_folders(l)).collect();
    // With too little else learned, the model learns from them directly.
    let here = keys.len();
    let (train, keys) = if others.len() >= predict::MIN_EXAMPLES { (others, keys) } else { (all.clone(), Vec::new()) };
    let m = Model::train(&train, fit_as_shot(&mem.photos.values().collect::<Vec<_>>()));
    let keyed = key_photos(&m, &keys);
    if here > 0 {
        report.push(format!("Uses {here} edited photo(s) here as key photos."));
    }

    let (mut done, mut ai, mut applied) = (0, 0, Vec::new());
    if !todo.is_empty() {
        let model = loaded_model(&mut loaded, dirs, progress)?;
        for (n, chunk) in todo.chunks(BATCH).enumerate() {
            if crate::STYLING.stopped() {
                break;
            }
            let (read, total) = (n * BATCH, todo.len());
            progress(Progress { text: format!("Applying · {read} of {total}"), done: read, total });
            for (photo, before) in chunk.iter().zip(befores(model, chunk, false, report)) {
                let Some(b) = before else { continue };
                let secs = b.exif.created.as_deref().and_then(dates::parse_iso);
                let hours = |k: &Learned| match (secs, k.secs()) {
                    (Some(a), Some(b)) => a.abs_diff(b) as f32 / 3600.0,
                    _ => 24.0,
                };
                let like = look(&all, &keys, &b.clip, &hours);
                let predicted = guess(&m, &Seen::new(&m, &b.features, &b.clip, &b.exif.camera), &keyed, &m.values(like));
                let shot = as_shot(&m.as_shot, &b.exif.camera, &b.features);
                let mut settings = like.settings.clone();
                if like.camera != b.exif.camera {
                    settings.retain(|p| p.name() != "crs:CameraProfileDigest"); // digests are per camera model
                }
                if like.lens != b.exif.lens && settings.iter().any(|p| p.name() == "crs:LensProfileSetup") {
                    settings.retain(|p| !LENS_PROFILE.contains(&p.name()) && p.name() != "crs:LensProfileSetup");
                    settings.push(Prop::Attr("crs:LensProfileSetup".into(), "LensDefaults".into())); // Camera Raw picks this lens's
                }
                let said = with_predictions(&mut settings, &predicted, &m, shot)?;
                let mut tags = Vec::new();
                if like.denoise {
                    tags.push(rules::DENOISE);
                }
                if rules::has_ai_mask(&settings) {
                    tags.push(rules::AI_UPDATE);
                }
                let mut written = None;
                let wrote = xmp::update(photo, |x| {
                    let redo = unreviewed(&mem, photo, x);
                    let x = if redo { unmark(x)? } else { x.to_string() };
                    let out = rules::apply_style(&x, &settings, &tags, redo)?;
                    written = Some(hash(&xmp::develop(&out)?));
                    Ok(out)
                });
                match wrote {
                    Ok(()) => {
                        applied.push((key(photo), written.unwrap_or_default()));
                        done += 1;
                        ai += tags.contains(&rules::AI_UPDATE) as usize;
                        let tags: String = tags.iter().map(|t| format!("  [{t}]")).collect();
                        report.push(format!("{}: {said}, look of {}{}{tags}", name(photo), name(Path::new(&like.path)), why[photo]));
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
    report.push(format!("Applied your style to {done} photo(s){}.", stopped()));
    if ai > 0 {
        report.push(format!("{ai} of them have AI masks to update: in Camera Raw select them in the filmstrip, right-click, Update AI Settings."));
    }
    Ok(())
}

fn clean(paths: &[String], report: &mut Vec<String>) -> Result<(), String> {
    let mut cleaned = 0;
    let found: Vec<PathBuf> = paths.iter().flat_map(|p| photos(Path::new(p), false, report)).collect();
    for photo in found {
        if crate::STYLING.stopped() {
            break;
        }
        let Some(xmp) = readable(&photo, report) else { continue };
        if unmark(&xmp).is_ok_and(|x| x == xmp) {
            continue; // none to remove; an unreadable XMP is reported by the update below
        }
        match xmp::update(&photo, unmark) {
            Ok(()) => cleaned += 1,
            Err(e) => report.push(format!("skip {}: {e}", name(&photo))),
        }
    }
    report.push(format!("Removed helper keywords from {cleaned} photo(s){}.", stopped()));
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

/// A photo as it was before editing: how it measures, what's in it, and the photo's own camera, lens and time.
struct Before {
    features: Vec<f32>,
    clip: Vec<f32>,
    exif: tiff::Exif,
}

/// Each photo before editing (see `features::before`); None, reported, when that can't be read.
fn befores(model: &clip::Model, photos: &[PathBuf], edited: bool, report: &mut Vec<String>) -> Vec<Option<Before>> {
    // Read side by side: each is a few file reads and small decodes, slow one after another.
    let read: Vec<Result<_, String>> = std::thread::scope(|s| {
        let reads: Vec<_> = photos
            .iter()
            .map(|p| {
                s.spawn(move || {
                    let b = features::read(p, edited)?;
                    // Camera and lens as the photo itself says: a DNG's can differ from its raw file's (a lens named by
                    // Adobe).
                    let exif = if b.source == *p { b.exif.clone() } else { tiff::info(p, false).map(|i| i.exif).unwrap_or_else(|_| b.exif.clone()) };
                    Ok((b, exif))
                })
            })
            .collect();
        reads.into_iter().map(|r| r.join().unwrap_or_else(|_| Err("reading it failed".into()))).collect()
    });
    let read: Vec<_> = read.into_iter().zip(photos).map(|(r, p)| r.map_err(|e| report.push(format!("skip {}: {e}", name(p)))).ok()).collect();
    let pictures: Vec<Vec<u8>> = read.iter().flatten().map(|(b, _)| b.picture.clone()).collect();
    let mut prints = model.embed(&pictures).into_iter();
    read.into_iter().map(|r| r.map(|(b, exif)| Before { features: b.features, clip: prints.next().unwrap_or_default(), exif })).collect()
}

/// The image model in `loaded`, loaded (and downloaded) first if it isn't yet.
fn loaded_model<'a>(loaded: &'a mut Option<clip::Model>, dirs: &Dirs, progress: &dyn Fn(Progress)) -> Result<&'a clip::Model, String> {
    if loaded.is_none() {
        *loaded = Some(model(dirs, progress)?);
    }
    Ok(loaded.as_ref().unwrap())
}

/// The image model, downloaded first when it isn't on this PC.
fn model(dirs: &Dirs, progress: &dyn Fn(Progress)) -> Result<clip::Model, String> {
    let path = match clip::find(&dirs.models) {
        Some(p) => p,
        None => clip::download(&dirs.models, |share| {
            let done = (share * 100.0) as usize;
            progress(Progress { text: format!("Downloading the image model · {done}%"), done, total: 100 })
        })?,
    };
    progress(Progress { text: "Loading the image model…".into(), done: 0, total: 0 });
    clip::Model::load(&path)
}

/// Whether the photo still holds exactly what Apply wrote: not reviewed, so not your style, and Apply may redo it.
fn unreviewed(mem: &Memory, photo: &Path, xmp: &str) -> bool {
    xmp::develop(xmp).is_ok_and(|s| mem.applied.get(&key(photo)) == Some(&hash(&s)))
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

fn hash(settings: &[Prop]) -> String {
    format!("{:016x}", xmp::fingerprint(settings))
}

#[cfg(test)]
mod tests;
