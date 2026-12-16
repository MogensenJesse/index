//! Fresh previews for photos whose Camera Raw settings Index changes (paste, reset, My Style, undo): a raw file's
//! embedded JPEG is the camera's and never shows edits, and a DNG's changes only when Camera Raw saves it. A helper
//! that loads Camera Raw's plug-in renders the photo as its settings are now, without a dialog, reading the photo and
//! its settings where they are and writing nothing beside them: about 1.5 s a photo at 2048 px. The helper is built on
//! Adobe's Photoshop plug-in SDK, outside this repository, and installed apart (`acr-host.exe` in the app's local data
//! folder, or where INDEX_ACR_HOST says). Without it nothing renders and the photos' own previews show, as before.
//! Renders are kept in the thumbnail cache as `rendered/<path>-<settings>-2048.jpg`, one per photo, unrotated like
//! every preview; preview.rs serves one while it matches the photo's settings.
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Condvar, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use tauri::{AppHandle, Emitter};

use crate::{dates, fs, gpu_watch, jpeg, tiff, win, xmp};

const PLUGIN: &str = r"Adobe\Plug-Ins\CC\File Formats\Camera Raw.8bi";
/// Renders are about this long; the grid's and Preview's sizes are made from them.
const EDGE: u32 = 2048;
/// Helpers rendering at once (about 260 MB each); each ends after IDLE without work.
const HELPERS: usize = 2;
const IDLE: Duration = Duration::from_secs(60);
/// The first render also loads the plug-in; one that takes longer has hung (a dialog it mustn't show).
const PATIENCE: Duration = Duration::from_secs(60);

struct Setup {
    /// Where renders are kept.
    dir: PathBuf,
    helper: PathBuf,
    app: AppHandle,
}
static SETUP: OnceLock<Setup> = OnceLock::new();
/// The helper and Camera Raw are both on this PC: checked once.
static AVAILABLE: LazyLock<bool> = LazyLock::new(|| SETUP.get().is_some_and(|s| s.helper.is_file()) && plugin().is_some());
/// Photos waiting to render, and the helpers running.
static QUEUE: Mutex<(VecDeque<PathBuf>, usize)> = Mutex::new((VecDeque::new(), 0));
static WAITING: Condvar = Condvar::new();
/// The photos with a render kept (by `path_key`), from the folder's names at first use.
static RENDERED: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| {
    let dir = SETUP.get().map(|s| s.dir.clone()).unwrap_or_default();
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    Mutex::new(names.filter_map(|n| u64::from_str_radix(n.get(..16)?, 16).ok()).collect())
});

/// How renders went since Index started; Diagnostics shows it.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Renders {
    done: u32,
    failed: u32,
    /// The last one: when it ended (unix seconds), how long the helper took, and why it failed.
    last_at: u64,
    last_secs: f32,
    last_error: Option<String>,
}
static RENDERS: Mutex<Renders> = Mutex::new(Renders { done: 0, failed: 0, last_at: 0, last_secs: 0.0, last_error: None });

fn count(clock: Instant, error: Option<String>) {
    let mut r = RENDERS.lock().unwrap();
    *if error.is_some() { &mut r.failed } else { &mut r.done } += 1;
    (r.last_at, r.last_secs, r.last_error) = (dates::unix(SystemTime::now()), clock.elapsed().as_secs_f32(), error);
}

/// What Diagnostics shows about fresh previews.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    helper: String,
    /// The helper's file time (unix seconds); none when it isn't there.
    helper_date: Option<u64>,
    plugin: Option<String>,
    plugin_version: Option<String>,
    /// Helper and plug-in were both there when Index started, so photos render (one installed since: after a restart).
    active: bool,
    waiting: usize,
    kept: usize,
    renders: Renders,
}

/// Renders run: the helper and Camera Raw were both there when Index started.
pub fn active() -> bool {
    *AVAILABLE
}

pub fn status() -> Status {
    let helper = SETUP.get().map(|s| s.helper.clone()).unwrap_or_default();
    let plugin = plugin();
    let waiting = QUEUE.lock().unwrap().0.len();
    Status {
        helper_date: std::fs::metadata(&helper).and_then(|m| m.modified()).ok().map(dates::unix),
        helper: helper.display().to_string(),
        plugin_version: plugin.as_deref().and_then(win::file_version),
        plugin: plugin.map(|p| p.display().to_string()),
        active: *AVAILABLE,
        waiting,
        kept: RENDERED.lock().unwrap().len(),
        renders: RENDERS.lock().unwrap().clone(),
    }
}

/// Starts a helper and asks it for a photo that isn't there: its answer shows that it starts, loads Camera Raw's
/// plug-in and answers. Returns how long that took. (Camera Raw itself only runs in a real render: see `Renders`.)
pub fn check() -> Result<f32, String> {
    if !SETUP.get().is_some_and(|s| s.helper.is_file()) {
        return Err("the helper isn't installed".into());
    }
    let clock = Instant::now();
    let mut helper = Helper::start()?;
    match helper.render(&std::env::temp_dir().join("index-helper-check.dng")) {
        Ok(Ok(_)) => Ok(clock.elapsed().as_secs_f32()),
        Ok(Err(e)) if e == "can't open the file" => Ok(clock.elapsed().as_secs_f32()),
        Ok(Err(e)) => Err(e),
        Err(()) => {
            let _ = helper.child.kill(); // Camera Raw didn't start: no GPU marker to clear
            Err("the helper didn't answer".into())
        }
    }
}

pub fn init(cache: &Path, local_data: &Path, app: AppHandle) {
    let helper = std::env::var_os("INDEX_ACR_HOST").map_or_else(|| local_data.join("acr-host.exe"), PathBuf::from);
    let _ = SETUP.set(Setup { dir: cache.join("rendered"), helper, app });
}

fn plugin() -> Option<PathBuf> {
    std::env::var_os("CommonProgramFiles").map(|c| PathBuf::from(c).join(PLUGIN)).filter(|p| p.is_file())
}

/// FNV-1a: the same on every run, so kept renders keep their names.
fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

fn path_key(photo: &Path) -> u64 {
    fnv(photo.to_string_lossy().to_lowercase().into_bytes())
}

/// The photo's Camera Raw settings as a number: a render is of these.
fn settings_key(photo: &Path) -> Option<u64> {
    let x = xmp::read(photo).ok()?.unwrap_or_default();
    let settings = if x.is_empty() { Vec::new() } else { xmp::develop(&x).ok()? };
    Some(fnv(settings.iter().flat_map(|p| {
        let (xmp::Prop::Attr(n, v) | xmp::Prop::Elem(n, v)) = p;
        n.bytes().chain([0]).chain(v.bytes()).chain([0])
    })))
}

fn file(dir: &Path, photo: u64, settings: u64) -> PathBuf {
    dir.join(format!("{photo:016x}-{settings:016x}-{EDGE}.jpg"))
}

/// The kept render of the photo as its settings are now, if there is one.
pub fn rendered(photo: &Path) -> Option<PathBuf> {
    let setup = SETUP.get()?;
    let key = path_key(photo);
    if !RENDERED.lock().unwrap().contains(&key) {
        return None;
    }
    Some(file(&setup.dir, key, settings_key(photo)?)).filter(|f| f.is_file())
}

/// Listed photos with a render of their settings now get its time in `rendered`, which their preview URLs carry. One
/// rendered before and changed since (in Camera Raw) renders again.
pub fn stamp(files: &mut [fs::FileEntry]) {
    for f in files.iter_mut().filter(|f| f.preview.is_some() && !f.online) {
        let photo = Path::new(&f.path);
        if !RENDERED.lock().unwrap().contains(&path_key(photo)) {
            continue;
        }
        match rendered(photo) {
            Some(r) => f.rendered = std::fs::metadata(r).and_then(|m| m.modified()).ok().map(dates::unix),
            None => queue([photo.to_path_buf()]),
        }
    }
}

/// Renders these photos as their settings are now, after Index changed them: raw files and DNGs on this PC.
pub fn queue(photos: impl IntoIterator<Item = PathBuf>) {
    if !*AVAILABLE {
        return;
    }
    let mut q = QUEUE.lock().unwrap();
    for p in photos {
        if (fs::is_raw(&p) || fs::ext(&p) == "dng") && fs::is_local(&p) && !q.0.contains(&p) {
            q.0.push_back(p);
        }
    }
    while q.1 < HELPERS && q.1 < q.0.len() {
        q.1 += 1;
        std::thread::spawn(work);
    }
    WAITING.notify_all();
}

/// One helper's life: renders what's queued, and ends after IDLE without work (closing its input ends the helper).
fn work() {
    let mut helper: Option<Helper> = None;
    loop {
        let photo = {
            let q = QUEUE.lock().unwrap();
            let (mut q, _) = WAITING.wait_timeout_while(q, IDLE, |q| q.0.is_empty()).unwrap();
            match q.0.pop_front() {
                Some(p) => p,
                None => {
                    q.1 -= 1;
                    return;
                }
            }
        };
        if untouched(&photo) {
            continue;
        }
        if helper.is_none() {
            helper = Helper::start().inspect_err(|e| eprintln!("Camera Raw helper: {e}")).ok();
        }
        if let Some(h) = helper.as_mut() {
            if render(h, &photo).is_err() {
                helper = None; // hung or gone: the next photo starts another
            }
        }
    }
}

/// Renders one photo and keeps it; Err when the helper had to go.
fn render(helper: &mut Helper, photo: &Path) -> Result<(), ()> {
    let Some(setup) = SETUP.get() else { return Ok(()) };
    let Some(settings) = settings_key(photo) else { return Ok(()) };
    let (started, clock) = (SystemTime::now(), Instant::now());
    let Ok(answer) = helper.render(photo) else {
        let _ = helper.child.kill();
        gpu_watch::clear_since(started); // cut off as Camera Raw started on the GPU, it would turn the GPU off
        count(clock, Some("the helper hung or quit".into()));
        return Err(());
    };
    count(clock, answer.as_ref().err().map(|e| format!("{e}: {}", fs::name(photo))));
    // Camera Raw couldn't open it, or its settings changed meanwhile (whoever changed them queued it again)
    let Ok((w, h, rgb)) = answer else { return Ok(()) };
    if settings_key(photo) != Some(settings) {
        return Ok(());
    }
    let (rgb, w, h) = shrink(rgb, w, h, EDGE);
    let (rgb, w, h) = unrotate(rgb, w, h, tiff::info(photo, false).map_or(1, |i| i.orientation));
    let Ok(bytes) = jpeg::encode(&rgb, w as u16, h as u16, 90) else { return Ok(()) };
    let key = path_key(photo);
    let to = file(&setup.dir, key, settings);
    if std::fs::create_dir_all(&setup.dir).and_then(|_| fs::write_atomic(&to, &bytes)).is_err() {
        return Ok(());
    }
    forget(&setup.dir, key, Some(&to)); // one render a photo: the one of its settings before goes
    RENDERED.lock().unwrap().insert(key);
    let at = std::fs::metadata(&to).and_then(|m| m.modified()).map_or(0, dates::unix);
    let _ = setup.app.emit("previews-updated", (photo.to_string_lossy(), at));
    Ok(())
}

/// A raw file without a sidecar is as the camera made it (an undo took Index's settings away): its own JPEG shows that,
/// so its render goes.
fn untouched(photo: &Path) -> bool {
    if !fs::is_raw(photo) || photo.with_extension("xmp").exists() {
        return false;
    }
    if let Some(setup) = SETUP.get() {
        let key = path_key(photo);
        forget(&setup.dir, key, None);
        RENDERED.lock().unwrap().remove(&key);
        let _ = setup.app.emit("previews-updated", (photo.to_string_lossy(), 0));
    }
    true
}

/// Removes the photo's renders but `keep`.
fn forget(dir: &Path, key: u64, keep: Option<&Path>) {
    let mine = format!("{key:016x}-");
    for old in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        if Some(old.as_path()) != keep && fs::name(&old).starts_with(&mine) {
            let _ = std::fs::remove_file(old);
        }
    }
}

type Answer = Result<(u32, u32, Vec<u8>), String>;

struct Helper {
    child: Child,
    ask: ChildStdin,
    answers: Receiver<Answer>,
}

impl Helper {
    fn start() -> Result<Helper, String> {
        let (setup, plugin) = (SETUP.get().ok_or("not set up")?, plugin().ok_or("Camera Raw isn't installed")?);
        let mut child = Command::new(&setup.helper)
            .arg("--serve")
            .arg(plugin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW: it's a console program
            .spawn()
            .map_err(|e| format!("couldn't start it: {e}"))?;
        let (ask, mut out) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let (tx, answers) = mpsc::channel();
        // Answers: "ok <width> <height>" and the 8-bit RGB pixels, or "error <text>"
        std::thread::spawn(move || loop {
            let mut line = String::new();
            if out.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let words: Vec<&str> = line.trim_end().splitn(3, ' ').collect();
            let answer = match words.as_slice() {
                ["ok", w, h] => {
                    let (w, h) = (w.parse::<u32>().unwrap_or(0), h.parse::<u32>().unwrap_or(0));
                    let mut rgb = vec![0; (w * h * 3) as usize];
                    if out.read_exact(&mut rgb).is_err() {
                        break;
                    }
                    Ok((w, h, rgb))
                }
                _ => Err(line.trim_end().trim_start_matches("error ").to_string()),
            };
            if tx.send(answer).is_err() {
                break;
            }
        });
        Ok(Helper { child, ask, answers })
    }

    /// Camera Raw's answer; Err when the helper is gone or hung.
    fn render(&mut self, photo: &Path) -> Result<Answer, ()> {
        writeln!(self.ask, "{EDGE}\t{}", photo.display()).and_then(|_| self.ask.flush()).map_err(drop)?;
        self.answers.recv_timeout(PATIENCE).map_err(drop)
    }
}

/// `rgb` (w × h) a whole number of times smaller, pixels averaged, so its long edge is at most about `edge`: Camera Raw
/// hands back a DNG's stored full-size render as it is.
fn shrink(rgb: Vec<u8>, w: u32, h: u32, edge: u32) -> (Vec<u8>, u32, u32) {
    let k = w.max(h).div_ceil(edge);
    if k <= 1 {
        return (rgb, w, h);
    }
    let (nw, nh) = (w / k, h / k);
    let mut out = Vec::with_capacity((nw * nh * 3) as usize);
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..3 {
                let sum: u32 = (0..k).flat_map(|dy| (0..k).map(move |dx| (dx, dy))).map(|(dx, dy)| rgb[(((y * k + dy) * w + x * k + dx) * 3 + c) as usize] as u32).sum();
                out.push((sum / (k * k)) as u8);
            }
        }
    }
    (out, nw, nh)
}

/// Camera Raw renders upright, while previews are kept as stored and the page turns them by the EXIF orientation: 6
/// (shown a quarter turn clockwise) turns back anticlockwise, 8 clockwise, 3 a half turn.
fn unrotate(rgb: Vec<u8>, w: u32, h: u32, orientation: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh, from): (u32, u32, &dyn Fn(u32, u32) -> (u32, u32)) = match orientation {
        3 => (w, h, &|x, y| (w - 1 - x, h - 1 - y)),
        6 => (h, w, &|x, y| (w - 1 - y, x)),
        8 => (h, w, &|x, y| (y, h - 1 - x)),
        // ponytail: mirrored orientations (2, 4, 5, 7) show as rendered; cameras don't write them
        _ => return (rgb, w, h),
    };
    let mut out = Vec::with_capacity(rgb.len());
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = from(x, y);
            let at = ((sy * w + sx) * 3) as usize;
            out.extend_from_slice(&rgb[at..at + 3]);
        }
    }
    (out, nw, nh)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 × 1 upright render [A B] goes back to how a photo shown turned is stored.
    #[test]
    fn renders_turn_back_to_stored() {
        let (a, b) = ([1, 1, 1], [2, 2, 2]);
        let upright = [a, b].concat();
        assert_eq!(unrotate(upright.clone(), 2, 1, 6), ([b, a].concat(), 1, 2), "shown turned clockwise: stored B over A");
        assert_eq!(unrotate(upright.clone(), 2, 1, 8), ([a, b].concat(), 1, 2));
        assert_eq!(unrotate(upright.clone(), 2, 1, 3), ([b, a].concat(), 2, 1));
        assert_eq!(unrotate(upright.clone(), 2, 1, 1), (upright, 2, 1));
    }

    #[test]
    fn big_renders_shrink_by_whole_steps() {
        let rgb: Vec<u8> = (0..6 * 3 * 3).map(|i| (i / 3 % 6 * 10) as u8).collect(); // 6 × 3, red = 0, 10, .. 50 per column
        let (out, w, h) = shrink(rgb, 6, 3, 2);
        assert_eq!((w, h), (2, 1));
        assert_eq!(out, [10, 10, 10, 40, 40, 40], "each 3 × 3 block averaged");
        assert_eq!(shrink(vec![9; 12], 2, 2, 2048), (vec![9; 12], 2, 2));
    }
}
