mod clip;
mod convert;
mod dates;
mod download;
mod export;
mod features;
mod files;
mod filters;
mod fs;
mod import;
mod jpeg;
mod photoshop;
mod predict;
mod preview;
mod quantize;
mod rename;
mod stacks;
mod style;
mod tiff;
mod video;
mod win;
mod xmp;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tauri::http::{Response, StatusCode};
use tauri::{Emitter, Manager, State};

struct AppState {
    /// The folder on screen; the poller reports when its files change.
    watched: Mutex<PathBuf>,
    /// Metadata already read, so the folder's reloads stay cheap.
    meta: &'static fs::MetaCache,
    /// Where grid thumbnails of raw and JPEG files are kept.
    thumbs: PathBuf,
    /// A DNG conversion runs; one at a time.
    converting: AtomicBool,
    /// An export runs; one at a time.
    exporting: AtomicBool,
    /// Photos are being copied from a card; one import at a time. `stop_import` asks it to stop after this file.
    importing: AtomicBool,
    stop_import: AtomicBool,
    /// Develop settings copied with Ctrl+Alt+C, waiting to be pasted.
    clip: Mutex<Vec<xmp::Prop>>,
    /// The app's settings folder (the last folder shown is remembered there).
    config: PathBuf,
    /// When the page was last told to reload the folder, and whether another reload waits for the poller.
    reload: Mutex<(Option<Instant>, bool)>,
}

/// Asks the page to reload the open folder: at once, or within a second of the last time on the poller's next tick,
/// so a run of downloads or conversions reloads it about once a second instead of once a file.
pub(crate) fn folder_changed(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let mut reload = state.reload.lock().unwrap();
    if reload.0.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
        *reload = (Some(Instant::now()), false);
        let _ = app.emit("folder-changed", ());
    } else {
        reload.1 = true;
    }
}

/// A file whose bytes aren't what its type promises.
pub(crate) fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// Runs `f` on each existing file; returns "name: reason" for each that failed.
fn each(paths: &[String], f: impl Fn(&Path) -> Result<(), String>) -> Vec<String> {
    paths
        .iter()
        .map(Path::new)
        .filter_map(|p| {
            let result = if p.is_file() { f(p) } else { Err("file not found".into()) };
            result.err().map(|e| format!("{}: {e}", p.file_name().unwrap_or_default().to_string_lossy()))
        })
        .collect()
}

/// Sets the rating (-1 rejected to 5) and/or the label ("" removes it) in each file's XMP. Returns the failures.
#[tauri::command]
async fn set_meta(paths: Vec<String>, rating: Option<i64>, label: Option<String>) -> Result<Vec<String>, String> {
    let mut values = Vec::new();
    if let Some(r) = rating {
        if !(-1..=5).contains(&r) {
            return Err(format!("rating {r} is out of range"));
        }
        values.push(("xmp:Rating", Some(r.to_string())));
    }
    if let Some(l) = label {
        values.push(("xmp:Label", Some(l).filter(|l| !l.is_empty())));
    }
    blocking(move || each(&paths, |p| xmp::update(p, |x| xmp::set_values(x, &values)))).await
}

/// Copies the photo's Camera Raw settings; returns each group found with its number of settings.
#[tauri::command]
async fn copy_develop(path: String, state: State<'_, AppState>) -> Result<Vec<(String, usize)>, String> {
    let settings = blocking(move || {
        let xmp = xmp::read(Path::new(&path))?.unwrap_or_default();
        if xmp.is_empty() { Ok(Vec::new()) } else { xmp::develop(&xmp) }
    })
    .await??;
    if settings.is_empty() {
        return Err("this photo has no Camera Raw settings to copy".into());
    }
    let groups = xmp::groups(&settings);
    *state.clip.lock().unwrap() = settings;
    Ok(groups)
}

/// Renames by name stem (each `(old, new)`), sidecars and same-name files along.
#[tauri::command]
async fn rename_files(folder: String, pairs: Vec<(String, String)>) -> Result<(), String> {
    blocking(move || rename::run(Path::new(&folder), &pairs)).await?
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
    blocking(move || if folder.is_dir() { stacks::save(&folder, &stacks) } else { Err("folder not found".into()) }).await?
}

/// Pastes the copied settings of the chosen groups onto each file. Previews keep the old look until Camera Raw
/// re-renders them (the page marks those DNGs as outdated).
#[tauri::command]
async fn paste_develop(paths: Vec<String>, groups: Vec<String>, state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let settings = state.clip.lock().unwrap().clone();
    if settings.is_empty() {
        return Err("Copy settings from a photo first (Ctrl+Alt+C)".into());
    }
    blocking(move || each(&paths, |p| xmp::update(p, |x| xmp::paste(x, &settings, &groups)))).await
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

/// Photos of `folder` read after its listing came back (`fs::list_soon`).
#[derive(Clone, serde::Serialize)]
struct FilesRead {
    folder: String,
    files: Vec<fs::FileEntry>,
}

/// The folder's files; a newly opened folder is also remembered for the next start. Photos not read within 0.3 s
/// follow in "files-read" events while the folder stays open.
#[tauri::command]
async fn list_files(path: String, app: tauri::AppHandle) -> Result<Vec<fs::FileEntry>, String> {
    let name = path.clone();
    let path = PathBuf::from(path);
    // Watched from the start: a slow folder's listing can finish after the one opened next.
    let opened = std::mem::replace(&mut *app.state::<AppState>().watched.lock().unwrap(), path.clone()) != path;
    let (handle, folder) = (app.clone(), path.clone());
    let files = blocking(move || {
        let (meta, watcher, here) = (handle.state::<AppState>().meta, handle.clone(), folder.clone());
        let go_on = move || *watcher.state::<AppState>().watched.lock().unwrap() == here;
        let read = move |files| {
            let _ = handle.emit("files-read", FilesRead { folder: name.clone(), files });
        };
        fs::list_soon(&folder, meta, Duration::from_millis(300), go_on, read)
    })
    .await?
    .map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    if opened && *state.watched.lock().unwrap() == path {
        fs::remember_folder(&state.config, &path);
    }
    Ok(files)
}

/// The folder to start in: the last one shown while it still exists, else the user's Pictures folder.
// Async (off the window's thread): checking a folder on a sleeping NAS can take seconds.
#[tauri::command]
async fn start_folder(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Option<PathBuf>, String> {
    let (config, pictures) = (state.config.clone(), app.path().picture_dir().ok());
    blocking(move || fs::start_folder(&config, pictures)).await
}

/// Memory cards: removable drives with a DCIM folder.
#[tauri::command]
async fn cards() -> Vec<String> {
    let cards = || fs::drives().into_iter().filter(|d| d.kind == "removable" && Path::new(&d.path).join("DCIM").is_dir()).map(|d| d.path).collect();
    blocking(cards).await.unwrap_or_default()
}

/// The photos and videos on a card (or in a folder) to import, read like a folder's (see import.rs).
#[tauri::command]
async fn scan_card(source: String, state: State<'_, AppState>) -> Result<Vec<fs::FileEntry>, String> {
    let meta = state.meta;
    blocking(move || import::scan(Path::new(&source), meta)).await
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
        Some(c) => Some((convert::converter().ok_or("Adobe DNG Converter wasn't found. Install it (free, from adobe.com), or untick Convert to DNG.")?, c)),
        None => None,
    };
    let pairs: Vec<(PathBuf, PathBuf)> = pairs.into_iter().map(|(s, t)| (PathBuf::from(s), PathBuf::from(t))).collect();
    if pairs.iter().any(|(s, t)| !s.is_file() || !t.is_absolute()) {
        return Err("Some photos are no longer on the card.".into());
    }
    if state.importing.swap(true, Ordering::SeqCst) {
        return Err("An import is already running.".into());
    }
    if exe.is_some() && state.converting.swap(true, Ordering::SeqCst) {
        state.importing.store(false, Ordering::SeqCst);
        return Err("A conversion to DNG is already running. Wait for it, or choose Don't convert.".into());
    }
    state.stop_import.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        import::run(&pairs, exe.as_ref().map(|(e, c)| (e.as_path(), *c)), &state.stop_import, |p| {
            let _ = app.emit("import-progress", p);
        });
        folder_changed(&app); // the open folder may be one the photos went to
        if exe.is_some() {
            state.converting.store(false, Ordering::SeqCst); // set by this import above
        }
        state.importing.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Stops the import after the file being copied.
#[tauri::command]
fn stop_import(state: State<'_, AppState>) {
    state.stop_import.store(true, Ordering::SeqCst);
}

/// Converts raw files of one folder to DNG in the background, with `convert-progress` events; the originals move to
/// an Originals subfolder. Only runs after the user confirmed in the app.
#[tauri::command]
async fn convert_to_dng(paths: Vec<String>, compression: convert::Compression, app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let exe = convert::converter().ok_or("Adobe DNG Converter wasn't found. Install it (free, from adobe.com), then try again.")?;
    let files: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| fs::is_raw(p) && p.is_file()).collect();
    if files.iter().any(|f| f.parent() != files[0].parent()) {
        return Err("Pick raw files from one folder.".into());
    }
    if state.converting.swap(true, Ordering::SeqCst) {
        return Err("A conversion is already running.".into());
    }
    std::thread::spawn(move || {
        convert::run(&exe, &files, compression, |p| {
            let _ = app.emit("convert-progress", p);
            folder_changed(&app); // new DNGs in, originals out: the open folder reloads
        });
        app.state::<AppState>().converting.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Exports photos as JPEG, PNG, WebP or AVIF files into `dest` in the background, once per row, with `export-progress`
/// events.
/// Never overwrites a file (see export.rs).
#[tauri::command]
async fn export_photos(paths: Vec<String>, rows: Vec<export::Row>, dest: String, app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if paths.is_empty() || rows.is_empty() {
        return Err("Nothing to export.".into());
    }
    if state.exporting.swap(true, Ordering::SeqCst) {
        return Err("An export is already running.".into());
    }
    let files: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    std::thread::spawn(move || {
        export::run(convert::converter().as_deref(), &files, &rows, Path::new(&dest), |p| {
            let _ = app.emit("export-progress", p);
            if p.finished {
                folder_changed(&app); // the Export folder may be new in the open folder
            }
        });
        app.state::<AppState>().exporting.store(false, Ordering::SeqCst);
    });
    Ok(())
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
    blocking(move || win::open(&paths)).await?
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
    blocking(move || style::run(&cmd, &paths, &dirs, &|step| drop(app.emit("style-progress", step)))).await?
}

/// The photos among `paths` that My Style marked for an AI mask update.
#[tauri::command]
async fn ai_mask_photos(paths: Vec<String>) -> Vec<String> {
    blocking(move || style::ai_masks(&paths)).await.unwrap_or_default()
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

/// Preview requests waiting, newest last. Workers take the newest first: after a scroll the tiles in view load before
/// the ones scrolled past. Files on this PC get a worker per core; ones on a network share four, which move as much over
/// Wi-Fi as more would, so fewer requests scrolled past are already on their way when you stop.
struct Previews {
    waiting: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    added: Condvar,
}

/// On this PC, on a network share.
static PREVIEWS: [Previews; 2] = [Previews::new(), Previews::new()];

impl Previews {
    const fn new() -> Previews {
        Previews { waiting: Mutex::new(Vec::new()), added: Condvar::new() }
    }
    fn add(&self, job: impl FnOnce() + Send + 'static) {
        self.waiting.lock().unwrap().push(Box::new(job));
        self.added.notify_one();
    }
    fn work(&self) {
        loop {
            let mut waiting = self.added.wait_while(self.waiting.lock().unwrap(), |w| w.is_empty()).unwrap();
            let job = waiting.pop().unwrap();
            drop(waiting);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)); // a bad file fails its request only
        }
    }
}

/// `http://preview.localhost/<thumb|medium|full>/<encoded path>?v=<date>`: a photo's preview (see preview.rs).
fn image(state: &AppState, path: &str) -> Response<Vec<u8>> {
    match preview::serve(&state.thumbs, path) {
        Some((bytes, kind)) => Response::builder()
            .header("Content-Type", kind)
            // The URL carries ?v=<date>, so a new render gets a new URL.
            .header("Cache-Control", "max-age=31536000, immutable")
            .body(bytes),
        None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
    }
    .unwrap()
}

/// A range of a video for the player (see preview::video_range).
fn video(path: &str, range: Option<&str>) -> Response<Vec<u8>> {
    match preview::video_range(path, range) {
        Some((bytes, start, total)) => Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header("Content-Type", "video/mp4") // a .mov too: the player reads both the same way
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {start}-{}/{total}", start + bytes.len() as u64 - 1))
            .body(bytes),
        None => Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE).body(Vec::new()),
    }
    .unwrap()
}

/// Once a second (every few for a slow network folder), tells the page when the folder on screen changes: a photo
/// edited elsewhere (Camera Raw re-renders a DNG's previews), added or removed. Reported once the folder has been still
/// from one check to the next, so a file still being written isn't read half-way.
fn poll_changes(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    let (mut last, mut settling, mut skip) = ((PathBuf::new(), 0), false, 0);
    let mut drives = fs::drive_mask();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if std::mem::take(&mut state.reload.lock().unwrap().1) {
            folder_changed(&app);
        }
        // A drive came or went (no drive is read for this): Places updates, and a memory card put in is announced.
        let now = fs::drive_mask();
        if now != drives {
            let _ = app.emit("drives-changed", ());
            for d in (0..26u8).filter(|i| now & !drives & (1 << i) != 0) {
                let root = format!("{}:\\", (b'A' + d) as char);
                if Path::new(&root).join("DCIM").is_dir() {
                    let _ = app.emit("card-inserted", root);
                }
            }
            drives = now;
        }
        let folder = state.watched.lock().unwrap().clone();
        if folder == last.0 && skip > 0 {
            skip -= 1;
            continue;
        }
        let t = Instant::now();
        let sig = fs::signature(&folder);
        // A folder that takes long to list (2,000 photos on a NAS over Wi-Fi: 0.9 s) is listed every few seconds, so
        // watching it never keeps the share busy.
        skip = (t.elapsed().as_secs_f64() * 3.0) as u32;
        if folder != last.0 {
            settling = false;
        } else if sig != last.1 {
            settling = true;
        } else if settling {
            settling = false;
            folder_changed(&app);
        }
        last = (folder, sig);
    }
}

pub fn run() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("preview", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            // A video plays straight from the file, a range at a time, apart from the picture queues: playing never
            // waits behind thumbnails.
            if path.starts_with("/video/") {
                let range = request.headers().get("range").and_then(|r| r.to_str().ok()).map(str::to_string);
                std::thread::spawn(move || responder.respond(video(&path, range.as_deref())));
                return;
            }
            let file = path.trim_start_matches('/').split_once('/').map(|(_, f)| percent_encoding::percent_decode_str(f).decode_utf8_lossy().into_owned());
            let queue = &PREVIEWS[file.is_some_and(|f| fs::on_network(Path::new(&f))) as usize];
            queue.add(move || responder.respond(image(&app.state::<AppState>(), &path)));
        })
        .plugin(tauri_plugin_dialog::init())
        // The window opens where, as big as and maximized as it closed. It starts hidden (tauri.conf.json): the plugin
        // shows it once restored, so it never flashes at the default size first.
        .plugin({
            use tauri_plugin_window_state::StateFlags;
            let flags = StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED | StateFlags::VISIBLE;
            tauri_plugin_window_state::Builder::default().with_state_flags(flags).build()
        })
        .manage(download::Queue::default())
        .setup(|app| {
            let cache = app.path().app_cache_dir().unwrap_or_else(|_| std::env::temp_dir().join("index-cache"));
            let thumbs = cache.join("thumbs");
            let config = app.path().app_config_dir().unwrap_or_else(|_| std::env::temp_dir().join("index"));
            app.manage(AppState {
                watched: Mutex::default(),
                meta: Box::leak(Box::new(fs::MetaCache::saved_in(cache.join("meta")))), // read on in the background
                thumbs,
                converting: AtomicBool::new(false),
                exporting: AtomicBool::new(false),
                importing: AtomicBool::new(false),
                stop_import: AtomicBool::new(false),
                clip: Mutex::default(),
                config,
                reload: Mutex::default(),
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || poll_changes(handle));
            let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
            for (queue, workers) in PREVIEWS.iter().zip([cores, 4]) {
                (0..workers).for_each(|_| drop(std::thread::spawn(move || queue.work())));
            }
            for _ in 0..download::PARALLEL {
                let handle = app.handle().clone();
                std::thread::spawn(move || download::worker(handle));
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_folder,
            places,
            subfolders,
            list_files,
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
            ai_mask_photos,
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
            stop_import
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Requests that wait are served newest first, and a crashing one leaves its worker running.
    #[test]
    fn previews_newest_first() {
        let previews: &'static Previews = Box::leak(Box::new(Previews::new()));
        let (tx, rx) = std::sync::mpsc::channel();
        for n in 1..=3 {
            let tx = tx.clone();
            previews.add(move || tx.send(n).unwrap());
        }
        previews.add(|| panic!("a bad file"));
        previews.add(move || tx.send(4).unwrap());
        std::thread::spawn(|| previews.work());
        let order: Vec<i32> = rx.iter().take(4).collect();
        assert_eq!(order, [4, 3, 2, 1]);
    }
}
