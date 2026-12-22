mod camera_raw;
mod convert;
mod dates;
mod download;
mod export;
mod files;
mod filters;
mod fs;
mod gpu_watch;
mod history;
mod import;
mod jpeg;
mod labels;
mod listing;
mod mcp;
mod photoshop;
mod preview;
mod quantize;
mod rename;
mod stacks;
mod style;
mod tiff;
mod video;
mod watch;
mod win;
mod xmp;

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{Emitter, Manager, State};
use vips_pipeline::VipsRuntime;

use watch::folder_changed;

struct AppState {
    /// The folder on screen; the poller reports when its files change.
    watched: Mutex<PathBuf>,
    /// Metadata already read, so the folder's reloads stay cheap.
    meta: &'static listing::MetaCache,
    /// Where grid thumbnails of raw and JPEG files are kept.
    thumbs: PathBuf,
    /// Develop settings copied with Ctrl+Alt+C, waiting to be pasted.
    clip: Mutex<Vec<xmp::Prop>>,
    /// The app's settings folder (the open tabs are remembered there).
    config: PathBuf,
}

/// A file whose bytes aren't what its type promises.
pub(crate) fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// FNV-1a: the same on every run and version (std's hasher isn't), for what's kept: render names, My Style's memory,
/// History's fingerprints.
pub(crate) fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// One at a time each: a DNG conversion (an import that converts counts as one), an export, a My Style run, an import.
static CONVERTING: Job = Job::new();
static EXPORTING: Job = Job::new();
static STYLING: Job = Job::new();
static IMPORTING: Job = Job::new();
/// By the name the page stops them with, and as the question before closing says it.
static JOBS: [(&str, &Job, &str); 4] = [
    ("import", &IMPORTING, "getting photos"),
    ("convert", &CONVERTING, "converting to DNG"),
    ("export", &EXPORTING, "exporting"),
    ("style", &STYLING, "running My Style"),
];

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

/// Tells the page what happened, from code that has no app at hand (in a test: nobody).
pub(crate) fn tell(event: &str, what: impl serde::Serialize + Clone) {
    if let Some(app) = APP.get() {
        let _ = app.emit(event, what);
    }
}

/// Work that can take minutes: whether it runs, and whether it was asked to stop, which it does after the photos it's
/// on; what's done stays.
struct Job {
    running: AtomicBool,
    stop: AtomicBool,
}

impl Job {
    const fn new() -> Job {
        Job { running: AtomicBool::new(false), stop: AtomicBool::new(false) }
    }
    fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

/// A job, taken; dropping it (after a panic too) lets the next run start.
struct Busy(&'static Job);

impl Busy {
    fn take(job: &'static Job, taken: &str) -> Result<Busy, String> {
        if job.running.swap(true, Ordering::SeqCst) {
            return Err(taken.into());
        }
        job.stop.store(false, Ordering::SeqCst);
        Ok(Busy(job))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// Asks a job (named as in `JOBS`) to stop.
#[tauri::command]
fn stop(job: String) {
    JOBS.iter().filter(|(name, ..)| *name == job).for_each(|(_, j, _)| j.stop.store(true, Ordering::SeqCst));
}

/// What's running now, in words ("exporting").
#[tauri::command]
fn running_jobs() -> Vec<&'static str> {
    JOBS.iter().filter(|(_, j, _)| j.running()).map(|(.., said)| *said).collect()
}

/// The window was asked to close: while a job runs it asks first, then closes once the job has stopped, so no photo is
/// left half copied, or converted with its raw file still beside it.
fn close_asked(window: &tauri::Window, api: &tauri::CloseRequestApi) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    static ASKED: AtomicBool = AtomicBool::new(false);
    let running = running_jobs();
    if running.is_empty() {
        return;
    }
    api.prevent_close();
    if ASKED.swap(true, Ordering::SeqCst) {
        return;
    }
    let window = window.clone();
    let what = format!("Index is still {}. What's done stays; the rest isn't started.", running.join(" and "));
    let buttons = MessageDialogButtons::OkCancelCustom("Stop and close".into(), "Keep going".into());
    window.dialog().message(what).title("Close Index?").kind(MessageDialogKind::Warning).buttons(buttons).parent(&window).show(move |yes| {
        if !yes {
            return ASKED.store(false, Ordering::SeqCst);
        }
        JOBS.iter().for_each(|(_, j, _)| j.stop.store(true, Ordering::SeqCst));
        let _ = window.emit("closing", ());
        std::thread::spawn(move || {
            while !running_jobs().is_empty() {
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = window.destroy();
        });
    });
}

/// libvips starts with the first export, preview shrink or My Style run and stays up.
pub(crate) fn start_vips() {
    static VIPS: OnceLock<VipsRuntime> = OnceLock::new();
    VIPS.get_or_init(VipsRuntime::init);
}

/// Runs `f` on each existing file; returns "name: reason" for each that failed.
fn each(paths: &[String], f: impl Fn(&Path) -> Result<(), String>) -> Vec<String> {
    paths
        .iter()
        .map(Path::new)
        .filter_map(|p| {
            let result = if p.is_file() { f(p) } else { Err("file not found".into()) };
            result.err().map(|e| format!("{}: {e}", fs::name(p)))
        })
        .collect()
}

/// Sets the rating (-1 rejected to 5) and/or the label ("" removes it) in each file's XMP. Returns the failures.
#[tauri::command]
async fn set_meta(paths: Vec<String>, rating: Option<i64>, label: Option<String>) -> Result<Vec<String>, String> {
    let said = describe(rating, label.as_deref())?;
    let mut values = Vec::new();
    if let Some(r) = rating {
        values.push(("xmp:Rating", Some(r.to_string())));
    }
    if let Some(l) = label {
        values.push(("xmp:Label", Some(l).filter(|l| !l.is_empty())));
    }
    blocking(move || {
        let _op = history::begin(said);
        each(&paths, |p| xmp::update(p, |x| xmp::set_values(x, &values)))
    })
    .await
}

/// What a change of rating (-1 rejected to 5) and/or label ("" removes it) is called in History; a rating out of range
/// is an error.
fn describe(rating: Option<i64>, label: Option<&str>) -> Result<String, String> {
    let mut said = Vec::new();
    match rating {
        None => {}
        Some(-1) => said.push("Reject".to_string()),
        Some(0) => said.push("No rating".into()),
        Some(r @ 1..=5) => said.push(format!("Rating {}", "★".repeat(r as usize))),
        Some(r) => return Err(format!("Rating {r} is out of range: -1 to 5.")),
    }
    match label {
        None => {}
        Some("") => said.push("No label".into()),
        Some(l) => said.push(format!("Label {l}")),
    }
    Ok(said.join(", "))
}

/// Copies the photo's Camera Raw settings; returns the settings found as (group, setting, pasted by default).
#[tauri::command]
async fn copy_develop(path: String, state: State<'_, AppState>) -> Result<Vec<(&'static str, String, bool)>, String> {
    let settings = blocking(move || xmp::develop_of(Path::new(&path))).await??;
    if settings.is_empty() {
        return Err("this photo has no Camera Raw settings to copy".into());
    }
    let parts = xmp::parts(&settings);
    *state.clip.lock().unwrap() = settings;
    Ok(parts)
}

/// Camera Raw's defaults again on each photo, crop too (see xmp::clear_develop). Returns the failures.
#[tauri::command]
async fn reset_develop(paths: Vec<String>) -> Result<Vec<String>, String> {
    blocking(move || {
        let _op = history::begin("Reset settings");
        let failed = each(&paths, |p| xmp::develops(p).and_then(|_| xmp::update(p, |x| style::unmark(&xmp::clear_develop(x)?))));
        camera_raw::queue(paths.into_iter().map(PathBuf::from));
        failed
    })
    .await
}

/// Renames by name stem (each `(old, new)`), sidecars and same-name files along.
#[tauri::command]
async fn rename_files(folder: String, pairs: Vec<(String, String)>) -> Result<(), String> {
    blocking(move || files::rename_all(Path::new(&folder), pairs, "Batch rename")).await?
}

#[tauri::command]
async fn load_stacks(folder: String) -> Result<Vec<Vec<String>>, String> {
    blocking(move || stacks::load(Path::new(&folder))).await?
}

/// The folder's saved filters (see filters.rs).
#[tauri::command]
async fn load_filters(folder: String) -> Result<filters::Filters, String> {
    blocking(move || filters::load(Path::new(&folder))).await?
}

#[tauri::command]
async fn save_filters(folder: String, filters: filters::Filters) -> Result<(), String> {
    let folder = PathBuf::from(folder);
    blocking(move || if folder.is_dir() { filters::save(&folder, filters) } else { Err("folder not found".into()) }).await?
}

#[tauri::command]
async fn save_stacks(folder: String, stacks: Vec<Vec<String>>) -> Result<(), String> {
    let folder = PathBuf::from(folder);
    blocking(move || if folder.is_dir() { stacks::change(&folder, &stacks) } else { Err("folder not found".into()) }).await?
}

/// Pastes the chosen copied settings onto each file. Previews keep the old look until Camera Raw
/// re-renders them (the page marks those DNGs as outdated).
#[tauri::command]
async fn paste_develop(paths: Vec<String>, chosen: Vec<String>, state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let settings = state.clip.lock().unwrap().clone();
    if settings.is_empty() {
        return Err("Copy settings from a photo first (Ctrl+Alt+C)".into());
    }
    blocking(move || paste_onto(paths, &settings, &chosen)).await?
}

/// Pastes the `chosen` parts of `settings` onto each photo, as one History operation, marking pasted AI masks to
/// update; returns the failures.
fn paste_onto(paths: Vec<String>, settings: &[xmp::Prop], chosen: &[String]) -> Result<Vec<String>, String> {
    let ai = xmp::pastes_ai_mask(settings, chosen)?;
    let _op = history::begin("Paste settings");
    let failed = each(&paths, |p| {
        xmp::develops(p)?;
        xmp::update(p, |x| {
            let pasted = xmp::paste(x, settings, chosen)?;
            if ai { style::mark_ai_update(&pasted) } else { Ok(pasted) }
        })
    });
    camera_raw::queue(paths.into_iter().map(PathBuf::from));
    Ok(failed)
}

#[tauri::command]
async fn places(app: tauri::AppHandle) -> Places {
    let p = app.path();
    let known = [
        (p.home_dir(), "home"),
        (p.desktop_dir(), "desktop"),
        (p.document_dir(), "documents"),
        (p.download_dir(), "downloads"),
        (p.picture_dir(), "pictures"),
        (p.audio_dir(), "music"),
        (p.video_dir(), "videos"),
    ];
    Places { drives: fs::drives(), known: known.into_iter().filter_map(|(dir, kind)| Some((dir.ok()?, kind))).collect() }
}

#[derive(serde::Serialize)]
struct Places {
    drives: Vec<fs::Drive>,
    /// The user's known folders as (path, kind), for their icons.
    known: Vec<(PathBuf, &'static str)>,
}

/// Runs a command's file work on the blocking pool: on a slow network drive it would otherwise hold up the threads
/// that answer every other command.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn subfolders(path: String) -> Result<Vec<fs::Folder>, String> {
    blocking(move || fs::subfolders(Path::new(&path)).map_err(|e| e.to_string())).await?
}

/// Photos of `folder` read after its listing came back (`listing::list_soon`).
#[derive(Clone, serde::Serialize)]
struct FilesRead {
    folder: String,
    files: Vec<listing::FileEntry>,
}

/// The folder's files. Photos not read within 0.3 s follow in "files-read" events while the folder stays open.
#[tauri::command]
async fn list_files(path: String, app: tauri::AppHandle) -> Result<Vec<listing::FileEntry>, String> {
    let name = path.clone();
    let path = PathBuf::from(path);
    // Watched from the start: a slow folder's listing can finish after the one opened next.
    *app.state::<AppState>().watched.lock().unwrap() = path.clone();
    let (handle, folder) = (app.clone(), path.clone());
    let listed = folder.clone();
    let files = blocking(move || {
        let folder = listed;
        let (meta, watcher, here) = (handle.state::<AppState>().meta, handle.clone(), folder.clone());
        let go_on = move || *watcher.state::<AppState>().watched.lock().unwrap() == here;
        let read = move |mut files: Vec<listing::FileEntry>| {
            camera_raw::stamp(&mut files);
            let _ = handle.emit("files-read", FilesRead { folder: name.clone(), files });
        };
        let mut files = listing::list_soon(&folder, meta, Duration::from_millis(300), go_on, read)?;
        camera_raw::stamp(&mut files);
        Ok::<_, std::io::Error>(files)
    })
    .await?
    .map_err(|e| fs::why_not_open(&folder, &e))?;
    Ok(files)
}

/// A typed folder path as Windows writes it, so it's known as the folder it is; an error when it isn't one.
#[tauri::command]
async fn folder_path(path: String) -> Result<String, String> {
    blocking(move || if Path::new(&path).is_dir() { Ok(win::real_case(&path)) } else { Err("not a folder".into()) }).await?
}

/// The tabs to start with: last run's whose folders weren't deleted since, else Pictures.
// Async (off the window's thread): checking folders on a sleeping NAS can take seconds.
#[tauri::command]
async fn start_tabs(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<fs::SavedTabs, String> {
    let (config, pictures) = (state.config.clone(), app.path().picture_dir().ok());
    blocking(move || fs::start_tabs(&config, pictures)).await
}

/// Deletes the kept previews used longest ago until the rest fit in `gb` GB: at start, when the limit changes, and all
/// of them (0) for Empty.
#[tauri::command]
async fn prune_previews(gb: u64, state: State<'_, AppState>) -> Result<(), String> {
    let dir = state.thumbs.clone();
    blocking(move || preview::prune(&dir, gb << 30)).await
}

/// How much room the kept previews take, in bytes.
#[tauri::command]
async fn preview_cache_size(state: State<'_, AppState>) -> Result<u64, String> {
    let dir = state.thumbs.clone();
    blocking(move || preview::size(&dir)).await
}

/// Keeps the open tabs for the next run.
#[tauri::command]
fn save_tabs(tabs: fs::SavedTabs, state: State<'_, AppState>) -> Result<(), String> {
    fs::save_tabs(&state.config, &tabs).map_err(|e| e.to_string())
}

/// Memory cards: removable drives with a DCIM folder.
#[tauri::command]
async fn cards() -> Vec<String> {
    let cards = || fs::drives().into_iter().filter(|d| d.kind == "removable" && fs::is_card(Path::new(&d.path))).map(|d| d.path).collect();
    blocking(cards).await.unwrap_or_default()
}

/// The photos and videos on a card (or in a folder) to import, read like a folder's, and the paths of those imported
/// before (see import.rs).
#[tauri::command]
async fn scan_card(source: String, state: State<'_, AppState>) -> Result<(Vec<listing::FileEntry>, Vec<String>), String> {
    let (meta, seen) = (state.meta, state.config.join(import::SEEN));
    blocking(move || {
        let files = import::scan(Path::new(&source), meta);
        let known = import::known(&seen, &files);
        (files, known)
    })
    .await
}

/// The file names already in each folder (none for a folder that doesn't exist yet), so an import picks free names.
#[tauri::command]
async fn names_in(folders: Vec<String>) -> Vec<Vec<String>> {
    let names = move || {
        folders
            .iter()
            .map(|f| std::fs::read_dir(f).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default())
            .collect()
    };
    blocking(names).await.unwrap_or_default()
}

/// Copies (source, target) pairs in the background, then converts the raw files to DNG with `dng`'s compression, with
/// `import-progress` events. Never overwrites (see import.rs).
#[tauri::command]
async fn import_files(pairs: Vec<(String, String)>, dng: Option<convert::Compression>, app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let exe = match dng {
        Some(c) => Some((convert::converter().ok_or_else(|| format!("{} Or choose Don't convert.", convert::MISSING))?, c)),
        None => None,
    };
    let pairs: Vec<(PathBuf, PathBuf)> = pairs.into_iter().map(|(s, t)| (PathBuf::from(s), PathBuf::from(t))).collect();
    if pairs.iter().any(|(s, t)| !s.is_file() || !t.is_absolute()) {
        return Err("Some photos are no longer on the card.".into());
    }
    let importing = Busy::take(&IMPORTING, "An import is already running.")?;
    let converting = match exe {
        Some(_) => Some(Busy::take(&CONVERTING, "A conversion to DNG is already running. Wait for it, or choose Don't convert.")?),
        None => None,
    };
    let seen = state.config.join(import::SEEN);
    std::thread::spawn(move || {
        let _busy = (importing, converting);
        import::run(&pairs, exe.as_ref().map(|(e, c)| (e.as_path(), *c)), &seen, &IMPORTING.stop, |p| {
            if p.finished {
                let folder = pairs.first().and_then(|(_, to)| to.parent());
                history::note("Get photos", folder, p.copied.len(), "Index doesn't undo this: delete the copies yourself, the photos are still on the card".into());
            }
            let _ = app.emit("import-progress", p);
        });
        folder_changed(&app); // the open folder may be one the photos went to
    });
    Ok(())
}

/// Converts raw files of one folder to DNG in the background, with `convert-progress` events; the originals move to
/// an Originals subfolder. Only runs after the user confirmed in the app.
#[tauri::command]
async fn convert_to_dng(paths: Vec<String>, compression: convert::Compression, app: tauri::AppHandle) -> Result<(), String> {
    let exe = convert::converter().ok_or(convert::MISSING)?;
    let files: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| fs::is_raw(p) && p.is_file()).collect();
    if files.iter().any(|f| f.parent() != files[0].parent()) {
        return Err("Pick raw files from one folder.".into());
    }
    let busy = Busy::take(&CONVERTING, "A conversion is already running.")?;
    std::thread::spawn(move || run_convert(&app, busy, &exe, &files, compression));
    Ok(())
}

/// Converts `files` with `convert-progress` events, the open folder reloading as they go, and returns how it went.
/// Waits till it's done: the command runs it in a thread of its own, Claude's tool waits for it.
fn run_convert(app: &tauri::AppHandle, _busy: Busy, exe: &Path, files: &[PathBuf], compression: convert::Compression) -> convert::Progress {
    let last = Mutex::new(convert::Progress::default());
    convert::run(exe, files, compression, &CONVERTING.stop, |p| {
        let _ = app.emit("convert-progress", p);
        folder_changed(app); // new DNGs in, originals out
        *last.lock().unwrap() = p.clone();
    });
    let p = last.into_inner().unwrap();
    let folder = files.first().and_then(|f| f.parent());
    let made = files.iter().filter(|f| f.with_extension("dng").is_file() && !f.exists()).count();
    history::note("Convert to DNG", folder, made, "Index can't undo a conversion: the raw files are in the Originals folder".into());
    p
}

/// Exports photos as JPEG, PNG, WebP or AVIF files into `dest` in the background, once per row, with `export-progress`
/// events. The `outdated` ones among them are DNGs whose settings changed since their preview was rendered.
/// Never overwrites a file (see export.rs).
#[tauri::command]
async fn export_photos(paths: Vec<String>, outdated: HashSet<PathBuf>, rows: Vec<export::Row>, dest: String, app: tauri::AppHandle) -> Result<(), String> {
    if paths.is_empty() || rows.is_empty() {
        return Err("Nothing to export.".into());
    }
    let busy = Busy::take(&EXPORTING, "An export is already running.")?;
    let files: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    std::thread::spawn(move || run_export(&app, busy, &files, &outdated, &rows, Path::new(&dest)));
    Ok(())
}

/// Exports with `export-progress` events and returns how it went; waits, as `run_convert` does.
fn run_export(app: &tauri::AppHandle, _busy: Busy, files: &[PathBuf], outdated: &HashSet<PathBuf>, rows: &[export::Row], dest: &Path) -> export::Progress {
    let last = Mutex::new(export::Progress::default());
    export::run(convert::converter().as_deref(), files, outdated, rows, dest, &EXPORTING.stop, |p| {
        let _ = app.emit("export-progress", p);
        *last.lock().unwrap() = p.clone();
    });
    folder_changed(app); // the Export folder may be new in the open folder
    last.into_inner().unwrap()
}

/// Windows' folder picker, opened at `start`; None when cancelled.
#[tauri::command]
async fn pick_folder(app: tauri::AppHandle, start: Option<String>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file();
    if let Some(start) = start {
        dialog = dialog.set_directory(start);
    }
    let picked = blocking(move || dialog.blocking_pick_folder()).await.ok()??;
    picked.into_path().ok().map(|p| p.to_string_lossy().into_owned())
}

/// Opens Photoshop's Image Processor with the photos among `paths`, as Bridge does (see photoshop.rs). Resolves when
/// its dialog closes.
#[tauri::command]
async fn image_processor(paths: Vec<String>) -> Result<(), String> {
    let photos: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| fs::opens_in_camera_raw(p) && p.is_file()).collect();
    if photos.is_empty() {
        return Err("Pick photos for Image Processor.".into());
    }
    blocking(move || photoshop::image_processor(&photos)).await?
}

/// Photos in Camera Raw via Photoshop, anything else in its default app (see win.rs).
#[tauri::command]
async fn open_files(paths: Vec<String>) -> Result<(), String> {
    blocking(move || {
        // What they hold now, so what's done in Camera Raw can be undone.
        history::snapshot(&paths.iter().map(PathBuf::from).filter(|p| fs::opens_in_camera_raw(p) && p.is_file()).collect::<Vec<_>>());
        win::open(&paths)
    })
    .await?
}

/// The apps whose Camera Raw starts without the GPU next time, after it was cut off (see gpu_watch.rs).
#[tauri::command]
async fn gpu_off() -> Result<Vec<String>, String> {
    blocking(gpu_watch::apps).await
}

/// Lets Camera Raw use the GPU again; returns how many markers went.
#[tauri::command]
async fn gpu_on() -> Result<usize, String> {
    blocking(gpu_watch::clear).await?
}

/// What Diagnostics shows: versions, the folders Index keeps its data in, Camera Raw and its fresh previews.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Diagnostics {
    version: String,
    windows: Option<String>,
    webview: Option<String>,
    settings: String,
    data: String,
    thumbs: String,
    camera_raw: camera_raw::Status,
    gpu_off: Vec<String>,
    /// Claude's MCP bridge: the port Index listens on (0: off), the bridges connected, and the program to start.
    mcp_port: u16,
    mcp_clients: usize,
    exe: String,
}

#[tauri::command]
async fn diagnostics(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Diagnostics, String> {
    let (config, thumbs) = (state.config.clone(), state.thumbs.clone());
    let data = app.path().app_local_data_dir().unwrap_or_default();
    let version = app.package_info().version.to_string();
    blocking(move || Diagnostics {
        version,
        windows: win::windows_version(),
        webview: tauri::webview_version().ok(),
        settings: config.display().to_string(),
        data: data.display().to_string(),
        thumbs: thumbs.display().to_string(),
        camera_raw: camera_raw::status(),
        gpu_off: gpu_watch::apps(),
        mcp_port: mcp::status().0,
        mcp_clients: mcp::status().1,
        exe: std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_default(),
    })
    .await
}

/// What Index shows, for Claude's tools (see mcp.rs).
#[tauri::command]
fn mcp_view(view: mcp::View) {
    mcp::set_view(view);
}

/// Starts a Camera Raw helper to see that it answers; how long it took.
#[tauri::command]
async fn check_helper() -> Result<f32, String> {
    blocking(camera_raw::check).await?
}

/// What Index wrote into photos, newest first (see history.rs).
#[tauri::command]
async fn history_list() -> Result<Vec<history::Entry>, String> {
    blocking(history::list).await
}

/// What Ctrl+Z would undo now.
#[tauri::command]
async fn undo_target() -> Result<Option<history::Entry>, String> {
    blocking(history::undo_target).await
}

/// What Ctrl+Y would redo now: the undo it takes back.
#[tauri::command]
async fn redo_target() -> Result<Option<history::Entry>, String> {
    blocking(history::redo_target).await
}

/// Undoes operation `id`, or (none) what Ctrl+Z undoes; what Camera Raw did only when `sure`, else it asks.
#[tauri::command]
async fn undo(id: Option<u64>, sure: bool, redo: bool, app: tauri::AppHandle) -> Result<history::Undo, String> {
    let hwnd = hwnd(&app);
    blocking(move || {
        // Its changes are one operation only once it's done: until then this would undo the one before.
        if id.is_none() && STYLING.running() {
            return Err("My Style is still working: undo when it's done.".into());
        }
        let undone = if redo { history::redo(hwnd)? } else { history::undo(id, sure, hwnd)? };
        camera_raw::queue(undone.restored.iter().map(PathBuf::from));
        Ok(undone)
    })
    .await?
}

/// Where My Style keeps its memory (with the app's settings) and the image model it downloads.
fn style_dirs(app: &tauri::AppHandle, state: &AppState) -> style::Dirs {
    let models = app.path().app_local_data_dir().unwrap_or_else(|_| state.config.clone()).join("models");
    style::Dirs { memory: state.config.join("style.json"), models }
}

/// How many photos My Style has learned from, and whether its image model is on this PC.
#[tauri::command]
async fn style_info(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<style::Info, String> {
    let dirs = style_dirs(&app, &state);
    blocking(move || style::info(&dirs)).await?
}

/// Runs My Style (`learn`, `apply`, `clean` or `reset`) on photos or folders and returns its report, with
/// `style-progress` events while it works.
#[tauri::command]
async fn run_style(cmd: String, paths: Vec<String>, app: tauri::AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let dirs = style_dirs(&app, &state);
    blocking(move || {
        let _busy = Busy::take(&STYLING, "My Style is already running.")?;
        let _op = history::begin_long(if cmd == "clean" { "Remove style keywords" } else { "Apply my style" }); // learn writes nothing
        let report = style::run(&cmd, &paths, &dirs, &|step| drop(app.emit("style-progress", step)));
        if cmd == "apply" {
            camera_raw::queue(paths.iter().map(PathBuf::from));
        }
        report
    })
    .await?
}

/// Takes the photos off "AI edits to update": Camera Raw updated them. Returns the failures.
#[tauri::command]
async fn ai_updated(paths: Vec<String>) -> Result<Vec<String>, String> {
    blocking(move || {
        let _op = history::begin("Mark AI edits as updated");
        each(&paths, |p| xmp::update(p, style::unmark_ai_update))
    })
    .await
}

/// Index's window, which owns the clipboard and the shell's dialogs.
fn hwnd(app: &tauri::AppHandle) -> isize {
    app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map_or(0, |h| h.0 as isize)
}

fn paths_of(paths: Vec<String>) -> Vec<PathBuf> {
    paths.into_iter().map(PathBuf::from).collect()
}

/// Puts files and folders on the Windows clipboard, to paste here or in Explorer: copied, or cut to move.
#[tauri::command]
async fn copy_files(paths: Vec<String>, cut: bool, app: tauri::AppHandle) -> Result<(), String> {
    let hwnd = hwnd(&app);
    blocking(move || files::to_clipboard(hwnd, &paths_of(paths), cut)).await?
}

/// Pastes the clipboard's files into `dest` (see files.rs); returns what happened.
#[tauri::command]
async fn paste_files(dest: String, app: tauri::AppHandle) -> Result<String, String> {
    let hwnd = hwnd(&app);
    blocking(move || files::paste(hwnd, Path::new(&dest))).await?
}

/// Moves (or copies) files and folders into `dest`, for a drop onto a folder.
#[tauri::command]
async fn move_files(paths: Vec<String>, dest: String, copy: bool, app: tauri::AppHandle) -> Result<String, String> {
    let hwnd = hwnd(&app);
    blocking(move || files::transfer(hwnd, &paths_of(paths), Path::new(&dest), copy).map(|(report, _)| report)).await?
}

/// Deletes files and folders: to the Recycle Bin, or for good (`permanent`) once Windows has asked.
#[tauri::command]
async fn delete_files(paths: Vec<String>, permanent: bool, app: tauri::AppHandle) -> Result<String, String> {
    let hwnd = hwnd(&app);
    blocking(move || files::delete(hwnd, &paths_of(paths), permanent)).await?
}

/// Makes a new folder in `parent`; returns its path.
#[tauri::command]
async fn new_folder(parent: String) -> Result<PathBuf, String> {
    blocking(move || files::new_folder(Path::new(&parent))).await?
}

/// Renames a folder, or a photo with its sidecar (`name` without the extension); returns the new path.
#[tauri::command]
async fn rename_item(path: String, name: String) -> Result<PathBuf, String> {
    blocking(move || files::rename(Path::new(&path), &name)).await?
}

/// The clipboard's text (Paste in the app's text menu), without the webview's permission prompt.
#[tauri::command]
fn clipboard_text() -> Option<String> {
    win::clipboard_text()
}

/// Shows a file or folder selected in Explorer, or (inside) opens a folder in Explorer.
#[tauri::command]
async fn reveal(path: String, inside: bool) -> Result<(), String> {
    blocking(move || win::reveal(Path::new(&path), inside)).await?
}

/// Downloads these online-only files in the background, in this order, instead of whatever was still waiting.
/// Progress arrives as `download` events.
#[tauri::command]
async fn download(paths: Vec<String>, queue: State<'_, download::Queue>) -> Result<(), String> {
    queue.set(paths.into_iter().map(PathBuf::from).collect());
    Ok(())
}

pub fn run() {
    let context = tauri::generate_context!();
    // Claude's MCP bridge (see mcp.rs): no window, only the pipes Claude started it with.
    if std::env::args().any(|a| a == "--mcp") {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
        return mcp::bridge(local.join(&context.config().identifier));
    }
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("preview", preview::protocol)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // The window opens where, as big as and maximized as it closed. It starts hidden (tauri.conf.json): the plugin
        // shows it once restored, so it never flashes at the default size first.
        .plugin({
            use tauri_plugin_window_state::StateFlags;
            let flags = StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED | StateFlags::VISIBLE;
            tauri_plugin_window_state::Builder::default().with_state_flags(flags).build()
        })
        .manage(download::Queue::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                close_asked(window, api);
            }
        })
        .setup(|app| {
            let cache = app.path().app_cache_dir().unwrap_or_else(|_| std::env::temp_dir().join("index-cache"));
            let thumbs = cache.join("thumbs");
            let config = app.path().app_config_dir().unwrap_or_else(|_| std::env::temp_dir().join("index"));
            let local = app.path().app_local_data_dir().unwrap_or_else(|_| cache.clone());
            let _ = APP.set(app.handle().clone());
            history::init(local.join("history"));
            camera_raw::init(&cache.join("thumbs"), &local, app.handle().clone());
            mcp::serve(app.handle().clone(), &local);
            app.manage(AppState {
                watched: Mutex::default(),
                meta: Box::leak(Box::new(listing::MetaCache::saved_in(cache.join("meta")))), // read on in the background
                thumbs,
                clip: Mutex::default(),
                config,
            });
            // The window is built here ("create": false in tauri.conf.json) so tauri dev's gets a WebView2 folder of its
            // own. On the installed app's folder both would run on one browser process, started by whichever opened
            // first: stopping tauri dev kills its process tree, that browser too, and the installed window stays dark.
            let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?;
            #[cfg(debug_assertions)]
            let window = window.data_directory(app.path().app_local_data_dir()?.join("dev"));
            window.build()?;
            let handle = app.handle().clone();
            std::thread::spawn(move || watch::poll_changes(handle));
            preview::start_workers();
            download::start(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_tabs,
            save_tabs,
            prune_previews,
            preview_cache_size,
            places,
            subfolders,
            list_files,
            folder_path,
            convert_to_dng,
            export_photos,
            pick_folder,
            download,
            open_files,
            reveal,
            clipboard_text,
            copy_files,
            paste_files,
            move_files,
            delete_files,
            new_folder,
            rename_item,
            style_info,
            run_style,
            ai_updated,
            history_list,
            diagnostics,
            check_helper,
            mcp_view,
            undo_target,
            redo_target,
            undo,
            reset_develop,
            gpu_off,
            gpu_on,
            set_meta,
            copy_develop,
            paste_develop,
            rename_files,
            load_stacks,
            save_stacks,
            load_filters,
            save_filters,
            image_processor,
            cards,
            scan_card,
            names_in,
            import_files,
            stop,
            running_jobs
        ])
        .run(context)
        .expect("error while running tauri application");
}

/// The real photos the #[ignore]d tests need: the folder or file in environment variable `var`, set in
/// src-tauri/.cargo/config.toml (git ignores it, so the paths stay on this PC). Unset, the test skips.
#[cfg(test)]
pub(crate) fn test_photos(var: &str) -> std::path::PathBuf {
    std::env::var_os(var).unwrap_or_default().into()
}
