//! My Style: learns your Camera Raw editing from photos you edited and edits unedited ones the same way. Learning
//! keeps, per edited photo, how its unedited picture measures (`features`), what's in it (the CLIP model's 512
//! numbers), and its settings minus the parts that belong to that one photo (crop, healing, brushed masks...). Apply
//! takes the look (profile, curves, colour, masks) of the most fitting learned photo and predicts each slider and
//! named mask's strength for each photo (`predict`), from the photos you already edited in its folder ("key photos")
//! when there are enough, else from your other work. Works on DNGs (their own XMP) and raw files (their .xmp
//! sidecar); never on online-only files, which reading would download. The memory is `style.json` in the app's
//! settings folder.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::predict::{self, Library};
use crate::xmp::{self, Prop};
use crate::{clip, dates, features, fs, tiff};

static RUNNING: AtomicBool = AtomicBool::new(false);
const DENOISE: &str = "needs-denoise";
/// How a report line ends for a photo Apply wrote before and you haven't touched since.
const REDONE: &str = ", redone";
/// Marks photos whose copied AI masks Camera Raw must recompute (Update AI Settings).
const AI_MASK: &str = "update-ai-mask";
const LENS_PROFILE: &[&str] = &["crs:LensProfileName", "crs:LensProfileFilename", "crs:LensProfileDigest", "crs:LensProfileIsEmbedded"];
/// Photos fingerprinted at once.
const BATCH: usize = 16;
/// The sliders predicted for each photo, with Camera Raw's range. Temperature is predicted in mired (a million over
/// kelvin), where equal steps look equally big.
const SLIDERS: &[(&str, f32, f32)] = &[
    ("crs:Exposure2012", -5.0, 5.0),
    ("crs:Contrast2012", -100.0, 100.0),
    ("crs:Highlights2012", -100.0, 100.0),
    ("crs:Shadows2012", -100.0, 100.0),
    ("crs:Whites2012", -100.0, 100.0),
    ("crs:Blacks2012", -100.0, 100.0),
    ("crs:Temperature", 1e6 / 50_000.0, 1e6 / 2_000.0),
    ("crs:Tint", -150.0, 150.0),
    ("crs:Texture", -100.0, 100.0),
    ("crs:Clarity2012", -100.0, 100.0),
    ("crs:Dehaze", -100.0, 100.0),
    ("crs:Vibrance", -100.0, 100.0),
    ("crs:Saturation", -100.0, 100.0),
];
const TEMPERATURE: &str = "crs:Temperature";
const TINT: &str = "crs:Tint";
/// How much alike content counts in finding similar photos, against how alike their light and colour are.
const CLIP_WEIGHT: f32 = 2.0;
/// Learned photos that vote on the look when the folder has no edited photos.
const LOOK_VOTERS: usize = 7;
/// Photos whose camera white balance is this close (mired) are taken to be in the same light: tungsten at 3100 K and
/// 2900 K, but not tungsten at 3100 K and mixed light at 3750 K.
const SAME_LIGHT: f32 = 30.0;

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
        self.measured() && !xmp::exposure_only(&self.settings)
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
/// worth mentioning, then a summary. One run at a time; `progress` hears what's going on.
pub fn run(cmd: &str, paths: &[String], dirs: &Dirs, progress: &dyn Fn(Progress)) -> Result<String, String> {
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

fn learn(paths: &[String], dirs: &Dirs, progress: &dyn Fn(Progress), report: &mut Vec<String>) -> Result<(), String> {
    let mut mem = load(&dirs.memory)?;
    let found: Vec<PathBuf> = paths.iter().flat_map(|p| photos(Path::new(p), true, report)).collect();
    let learned = learn_into(&mut mem, found, dirs, &mut None, progress, "Learning", report)?;
    report.push(format!("Learned {learned} edited photo(s) ({} in memory).", mem.photos.values().filter(|l| l.usable()).count()));
    if let Some(line) = typical_miss(&mem) {
        report.push(line);
    }
    Ok(())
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
        let (done, total) = (n * BATCH, todo.len());
        progress(Progress { text: format!("{doing} · {done} of {total}"), done, total });
        let photos: Vec<PathBuf> = chunk.iter().map(|(p, ..)| p.clone()).collect();
        for ((photo, (style, all), h), before) in chunk.iter().zip(befores(model, &photos, true, report)) {
            let Some(b) = before else { continue };
            let learned_photo = Learned {
                path: photo.to_string_lossy().into_owned(),
                camera: b.exif.camera,
                lens: b.exif.lens,
                denoise: xmp::denoised(all),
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
        if xmp::has_edit(&xmp) && !redo {
            report.push(format!("skip {}: already edited", name(&photo)));
        } else {
            let why = if redo { REDONE } else if xmp::is_edited(&xmp) { ", replacing its exposure-only edit" } else { "" };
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
        let edited: Vec<PathBuf> = folders.iter().flat_map(|f| photos(f, false, &mut quiet)).collect();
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
                    tags.push(DENOISE);
                }
                if xmp::has_ai_mask(&settings) {
                    tags.push(AI_MASK);
                }
                let mut written = None;
                if why[photo] != REDONE {
                    backup(photo); // a redo keeps the backup of how the photo was before Apply
                }
                let wrote = xmp::update(photo, |x| {
                    let redo = unreviewed(&mem, photo, x);
                    let x = if redo { xmp::keywords_changed(x, &[], &[DENOISE, AI_MASK])? } else { x.to_string() };
                    let out = xmp::apply_style(&x, &settings, &tags, redo)?;
                    written = Some(hash(&xmp::develop(&out)?));
                    Ok(out)
                });
                match wrote {
                    Ok(()) => {
                        applied.push((key(photo), written.unwrap_or_default()));
                        done += 1;
                        ai += tags.contains(&AI_MASK) as usize;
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
    report.push(format!("Applied your style to {done} photo(s)."));
    if ai > 0 {
        report.push(format!("{ai} of them have AI masks to update: in Camera Raw select them in the filmstrip, right-click, Update AI Settings."));
    }
    Ok(())
}

/// Everything predicted per photo, trained on learned photos.
struct Model {
    lib: Library,
    clips: Vec<Vec<f32>>,
    targets: Vec<(String, predict::Slider)>,
    as_shot: AsShot,
    /// Sliders where the look's own value beat any prediction when testing on your edits (as Dehaze can).
    follows_look: BTreeSet<String>,
}

/// Per camera: Camera Raw's as-shot temperature (mired) and tint from the camera's red and blue gains, fitted on the
/// photos you left As Shot. White balance is predicted as the step from there, which follows the light far better
/// than the temperature itself.
type AsShot = BTreeMap<Option<String>, [Vec<f32>; 2]>;

impl Model {
    fn train(photos: &[&Learned], as_shot: AsShot) -> Model {
        let mut rows: Vec<&Learned> = photos.to_vec();
        rows.sort_by_key(|l| l.time.clone());
        let vals: Vec<BTreeMap<String, f32>> = rows.iter().map(|l| target_values(l, &as_shot)).collect();
        let clips: Vec<Vec<f32>> = rows.iter().map(|l| l.clip.clone()).collect();
        // A folder is a shoot: cross-validation holds out whole folders.
        let mut folders: Vec<&Path> = Vec::new();
        let shoot: Vec<usize> = rows
            .iter()
            .map(|l| folders.iter().position(|f| *f == l.folder()).unwrap_or_else(|| {
                folders.push(l.folder());
                folders.len() - 1
            }))
            .collect();
        let lib = Library::new(&rows.iter().map(|l| l.features.clone()).collect::<Vec<_>>(), &clips, CLIP_WEIGHT, &shoot);
        let targets: Vec<(String, predict::Slider)> = targets(&vals)
            .into_iter()
            .map(|t| {
                let y: Vec<Option<f32>> = vals.iter().map(|v| v.get(&t).copied()).collect();
                let fit = lib.fit(&y);
                (t, fit)
            })
            .collect();
        // Each photo against the one most like it in content from another shoot, as a look is picked.
        let dot = |a: usize, b: usize| clips[a].iter().zip(&clips[b]).map(|(x, y)| x * y).sum::<f32>();
        let look_of: Vec<Option<usize>> = (0..rows.len())
            .map(|i| (0..rows.len()).filter(|&j| shoot[j] != shoot[i]).map(|j| (j, dot(i, j))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(j, _)| j))
            .collect();
        let follows_look = targets
            .iter()
            .filter(|(t, fit)| {
                let misses: Vec<f32> = (0..rows.len()).filter_map(|i| Some((vals[i].get(t)? - vals[look_of[i]?].get(t)?).abs())).collect();
                t != TEMPERATURE && t != TINT && misses.len() >= predict::MIN_EXAMPLES && misses.iter().sum::<f32>() / (misses.len() as f32) < fit.miss * predict::MARGIN
            })
            .map(|(t, _)| t.clone())
            .collect();
        Model { targets, lib, clips, as_shot, follows_look }
    }

    fn values(&self, l: &Learned) -> BTreeMap<String, f32> {
        target_values(l, &self.as_shot)
    }

    /// Predictions for a photo with these measures (`scale`d) and content.
    fn predict(&self, x: &[f32], clip: &[f32]) -> BTreeMap<String, f32> {
        let d = self.lib.distances(x, Some((clip, &self.clips)), CLIP_WEIGHT);
        self.targets.iter().map(|(t, fit)| (t.clone(), fit.predict(x, &d))).collect()
    }

    fn fit(&self, target: &str) -> Option<&predict::Slider> {
        self.targets.iter().find(|(t, _)| t == target).map(|(_, f)| f)
    }
}

fn white_balance(l: &Learned) -> Option<&str> {
    l.settings.iter().find_map(|p| match p {
        Prop::Attr(n, v) if n == "crs:WhiteBalance" => Some(v.as_str()),
        _ => None,
    })
}

/// The camera's gains as `AsShot` reads them: log red, log blue, and their squares and product.
fn gains(features: &[f32]) -> Option<Vec<f32>> {
    let (r, b) = (features[features::LIGHT + 9], features[features::LIGHT + 10]);
    (r.is_finite() && b.is_finite()).then(|| vec![r, b, r * r, b * b, r * b])
}

/// From every measured photo left As Shot, your style or not.
fn fit_as_shot(rows: &[&Learned]) -> AsShot {
    // Per camera: its gains, as-shot mired and tint.
    let mut by_camera: BTreeMap<_, Vec<(Vec<f32>, f32, f32)>> = BTreeMap::new();
    for l in rows.iter().filter(|l| l.measured() && white_balance(l) == Some("As Shot")) {
        if let (Some(g), Some(k), Some(t)) = (gains(&l.features), number(&l.settings, TEMPERATURE), number(&l.settings, TINT)) {
            by_camera.entry(l.camera.clone()).or_default().push((g, 1e6 / k.max(1.0), t));
        }
    }
    by_camera
        .into_iter()
        .filter(|(_, v)| v.len() >= predict::MIN_EXAMPLES)
        .map(|(camera, v)| {
            let x: Vec<&[f32]> = v.iter().map(|(g, ..)| &g[..]).collect();
            let fit = |y: Vec<f32>| predict::ridge(&x, &y, 1e-4);
            (camera, [fit(v.iter().map(|r| r.1).collect()), fit(v.iter().map(|r| r.2).collect())])
        })
        .collect()
}

/// A photo's as-shot white balance (mired, tint), when its camera's is known.
fn as_shot(fits: &AsShot, camera: &Option<String>, features: &[f32]) -> Option<(f32, f32)> {
    let [m, t] = fits.get(camera)?;
    let g = gains(features)?;
    Some((predict::linear(m, &g), predict::linear(t, &g)))
}

/// A learned photo's values as the model predicts them: white balance as the step from as-shot (none when that's
/// unknown).
fn target_values(l: &Learned, fits: &AsShot) -> BTreeMap<String, f32> {
    let mut v = values(l);
    match as_shot(fits, &l.camera, &l.features) {
        Some((m, t)) => {
            v.entry(TEMPERATURE.into()).and_modify(|x| *x -= m);
            v.entry(TINT.into()).and_modify(|x| *x -= t);
        }
        None => {
            v.remove(TEMPERATURE);
            v.remove(TINT);
        }
    }
    v
}

/// A photo to predict, as the model reads it.
struct Seen {
    x: Vec<f32>,
    clip: Vec<f32>,
    /// The camera's as-shot white balance (mired), when its camera's is known.
    light: Option<f32>,
}

impl Seen {
    fn new(m: &Model, features: &[f32], clip: &[f32], camera: &Option<String>) -> Seen {
        Seen { x: m.lib.scale(features), clip: clip.to_vec(), light: as_shot(&m.as_shot, camera, features).map(|(mired, _)| mired) }
    }
    fn distance(&self, other: &Seen) -> f32 {
        predict::pair(&self.x, &other.x, &self.clip, &other.clip, CLIP_WEIGHT)
    }
    fn lit_like(&self, other: &Seen) -> bool {
        matches!((self.light, other.light), (Some(a), Some(b)) if (a - b).abs() <= SAME_LIGHT)
    }
}

/// A key photo as `guess` uses it: how the model sees it, its values, and what the model would have guessed.
type Key = (Seen, BTreeMap<String, f32>, BTreeMap<String, f32>);

fn key_photos(m: &Model, keys: &[&Learned]) -> Vec<Key> {
    keys.iter()
        .map(|k| {
            let seen = Seen::new(m, &k.features, &k.clip, &k.camera);
            let g = m.predict(&seen.x, &seen.clip);
            (seen, m.values(k), g)
        })
        .collect()
}

/// The values for `photo`: with enough key photos, those of the key photos most like it (your edits of this shoot
/// beat any model of your other work); otherwise the model's, corrected by its misses on the most alike key photos,
/// or for sliders that follow the look, the `look`'s own. Temperature is set per light: key photos in the same light
/// as `photo` decide it, however few (tint, tested the same way, did worse).
fn guess(m: &Model, photo: &Seen, keys: &[Key], look: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    let mut guess = m.predict(&photo.x, &photo.clip);
    for (t, g) in guess.iter_mut() {
        let near = |lit: bool| -> Vec<(f32, f32, f32)> {
            keys.iter()
                .filter(|(k, ..)| !lit || photo.lit_like(k))
                .filter_map(|(k, truth, kg)| Some((*truth.get(t)?, truth[t] - kg.get(t)?, photo.distance(k))))
                .collect()
        };
        let lit = if t == TEMPERATURE { near(true) } else { Vec::new() };
        let near = near(false);
        *g = if !lit.is_empty() {
            predict::like(&lit.iter().map(|&(v, _, d)| (v, d)).collect::<Vec<_>>())
        } else if near.len() >= predict::MIN_EXAMPLES {
            predict::like(&near.iter().map(|&(v, _, d)| (v, d)).collect::<Vec<_>>())
        } else if let Some(v) = look.get(t).filter(|_| m.follows_look.contains(t)) {
            *v
        } else {
            *g + predict::key_correction(&near.iter().map(|&(_, miss, d)| (miss, d)).collect::<Vec<_>>())
        };
    }
    guess
}

/// What's predicted, from the photos' values: every slider, and each strength of your own named masks that's set on
/// enough photos and not always the same.
fn targets(vals: &[BTreeMap<String, f32>]) -> Vec<String> {
    let mut masks: BTreeMap<&String, (usize, BTreeSet<u32>)> = BTreeMap::new();
    for (t, v) in vals.iter().flatten() {
        if t.contains('/') && *v != 0.0 {
            let m = masks.entry(t).or_default();
            m.0 += 1;
            m.1.insert(v.to_bits());
        }
    }
    let masks = masks.into_iter().filter(|(_, (n, kinds))| *n >= predict::MIN_EXAMPLES && kinds.len() > 1).map(|(t, _)| t.clone());
    SLIDERS.iter().map(|(s, ..)| s.to_string()).chain(masks).collect()
}

/// A learned photo's slider values (temperature in mired), and its named masks' strengths as "name/attribute".
fn values(l: &Learned) -> BTreeMap<String, f32> {
    let mut out = BTreeMap::new();
    for &(s, ..) in SLIDERS {
        if let Some(v) = number(&l.settings, s) {
            out.insert(s.to_string(), if s == TEMPERATURE { 1e6 / v.max(1.0) } else { v });
        }
    }
    for (name, strengths) in xmp::corrections(&l.settings) {
        // Camera Raw names new masks "Mask 1", "Mask 2"...: those mean something else on each photo.
        let default = name.strip_prefix("Mask ").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
        if !name.is_empty() && !default {
            for (attr, v) in strengths {
                out.entry(format!("{name}/{attr}")).or_insert(v);
            }
        }
    }
    out
}

fn number(settings: &[Prop], name: &str) -> Option<f32> {
    settings.iter().find_map(|p| match p {
        Prop::Attr(n, v) if n == name => v.trim_start_matches('+').parse().ok(),
        _ => None,
    })
}

/// Writes the predictions into `settings` (a look) and says the main ones: "+0.35 EV, 5200 K". White balance is the
/// photo's as-shot (`shot`, mired and tint) plus the predicted step; As Shot when the step is nil or as-shot unknown.
fn with_predictions(settings: &mut Vec<Prop>, guess: &BTreeMap<String, f32>, m: &Model, shot: Option<(f32, f32)>) -> Result<String, String> {
    let mut set = |name: &str, value: Option<String>| {
        settings.retain(|p| p.name() != name);
        if let Some(v) = value {
            settings.push(Prop::Attr(name.into(), v));
        }
    };
    let signed = |v: f32| if v.round() == 0.0 { "0".to_string() } else { format!("{:+}", v.round() as i32) };
    for &(s, lo, hi) in SLIDERS {
        let Some(&v) = guess.get(s) else { continue };
        match s {
            "crs:Exposure2012" => set(s, Some(format!("{:+.2}", v.clamp(lo, hi)))),
            TEMPERATURE | TINT => {}
            _ => set(s, Some(signed(v.clamp(lo, hi)))),
        }
    }
    let step = (guess.get(TEMPERATURE).copied().unwrap_or(0.0), guess.get(TINT).copied().unwrap_or(0.0));
    let kelvin = match shot {
        Some((mired, tint)) if step.0.abs() >= 2.0 || step.1.abs() >= 1.0 => {
            let (_, lo, hi) = SLIDERS.iter().find(|(s, ..)| *s == TEMPERATURE).unwrap();
            let k = (1e6 / (mired + step.0).clamp(*lo, *hi) / 50.0).round() * 50.0;
            set(TEMPERATURE, Some(format!("{k}")));
            set(TINT, Some(signed((tint + step.1).clamp(-150.0, 150.0))));
            set("crs:WhiteBalance", Some("Custom".into()));
            Some(k)
        }
        _ => {
            set(TEMPERATURE, None);
            set(TINT, None);
            set("crs:WhiteBalance", Some("As Shot".into()));
            None
        }
    };
    // A mask strength only where the model beat your usual value; otherwise the look's own stays.
    let masks: Vec<(String, String, f32)> = guess
        .iter()
        .filter(|(t, _)| m.fit(t).is_some_and(|f| f.knn.is_some()))
        .filter_map(|(t, &v)| t.split_once('/').map(|(c, a)| (c.to_string(), a.to_string(), v)))
        .collect();
    xmp::set_corrections(settings, &masks)?;
    let ev = guess.get("crs:Exposure2012").map_or(0.0, |v| v.clamp(-5.0, 5.0));
    Ok(format!("{ev:+.2} EV, {}", kelvin.map_or("as shot".into(), |k| format!("{k} K"))))
}

/// The look a new photo gets: the commonest among the folder's key photos (the nearest in time among those), or else
/// the one most voted for by the learned photos most like it.
fn look<'a>(all: &[&'a Learned], keys: &[&'a Learned], clip: &[f32], hours: &dyn Fn(&Learned) -> f32) -> &'a Learned {
    let candidates: Vec<(&Learned, f32)> = if keys.is_empty() {
        let dot = |l: &Learned| l.clip.iter().zip(clip).map(|(a, b)| a * b).sum::<f32>();
        let mut near: Vec<(&Learned, f32)> = all.iter().map(|l| (*l, dot(l))).collect();
        near.sort_by(|a, b| b.1.total_cmp(&a.1));
        near.truncate(LOOK_VOTERS);
        near
    } else {
        keys.iter().map(|k| (*k, 1.0 + 1.0 / (1.0 + hours(k)))).collect() // a vote each, ties to the nearest in time
    };
    let mut votes: BTreeMap<String, f32> = BTreeMap::new();
    for (l, w) in &candidates {
        *votes.entry(look_key(&l.settings)).or_default() += w.max(0.0);
    }
    let best = votes.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(k, _)| k.clone()).unwrap_or_default();
    candidates.iter().filter(|(l, _)| look_key(&l.settings) == best).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(all[0], |(l, _)| l)
}

/// What makes a look: the settings without predicted sliders, and masks by name without their strengths.
fn look_key(settings: &[Prop]) -> String {
    let predicted = |n: &str| SLIDERS.iter().any(|(s, ..)| *s == n) || n == "crs:WhiteBalance";
    let rest: Vec<Prop> = settings.iter().filter(|p| !predicted(p.name()) && p.name() != "crs:MaskGroupBasedCorrections").cloned().collect();
    let masks: Vec<String> = xmp::corrections(settings).into_iter().map(|(n, _)| n).collect();
    format!("{}{}", hash(&rest), masks.join("|"))
}

/// How far off My Style is on your own edits, each shoot predicted from the others, before any key photos:
/// "Typical miss without edits in the folder: exposure 0.50 EV, white balance 6 mired."
fn typical_miss(mem: &Memory) -> Option<String> {
    let all: Vec<&Learned> = mem.photos.values().filter(|l| l.usable()).collect();
    if all.len() < predict::MIN_EXAMPLES {
        return None;
    }
    let m = Model::train(&all, fit_as_shot(&mem.photos.values().collect::<Vec<_>>()));
    let ev = m.fit("crs:Exposure2012")?.miss;
    let wb = m.fit(TEMPERATURE).map_or(String::new(), |f| format!(", white balance {:.0} mired", f.miss));
    Some(format!("Typical miss without edits in the folder: exposure {ev:.2} EV{wb}."))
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
mod tests;
