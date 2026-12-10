mod convert;
mod dng;
mod download;
mod fs;
mod preview;
mod rename;
mod stacks;
mod style;
mod xmp;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::http::{Response, StatusCode};
use tauri::{Emitter, Manager, State};

struct AppState {
    /// The folder on screen; the poller reports when its files change.
    watched: Mutex<PathBuf>,
    /// Metadata already read, so the folder's reloads stay cheap.
    meta: fs::MetaCache,
    /// Where grid thumbnails of raw and JPEG files are kept.
    thumbs: PathBuf,
    /// A DNG conversion runs; one at a time.
    converting: AtomicBool,
    /// Develop settings copied with Ctrl+Alt+C, waiting to be pasted.
    clip: Mutex<Vec<xmp::Prop>>,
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
    Ok(each(&paths, |p| xmp::update(p, |x| xmp::set_values(x, &values))))
}

/// Copies the photo's Camera Raw settings; returns each group found with its number of settings.
#[tauri::command]
async fn copy_develop(path: String, state: State<'_, AppState>) -> Result<Vec<(String, usize)>, String> {
    let xmp = xmp::read(Path::new(&path))?.unwrap_or_default();
    let settings = if xmp.is_empty() { Vec::new() } else { xmp::develop(&xmp)? };
    if settings.is_empty() {
        return Err("this photo has no Camera Raw settings to copy".into());
    }
    let mut groups: Vec<(String, usize)> = Vec::new();
    for p in &settings {
        match groups.iter_mut().find(|(g, _)| g == xmp::group(p.name())) {
            Some((_, n)) => *n += 1,
            None => groups.push((xmp::group(p.name()).to_string(), 1)),
        }
    }
    *state.clip.lock().unwrap() = settings;
    Ok(groups)
}

/// Renames by name stem (each `(old, new)`), sidecars and same-name files along.
#[tauri::command]
async fn rename_files(folder: String, pairs: Vec<(String, String)>) -> Result<(), String> {
    rename::run(Path::new(&folder), &pairs)
}

#[tauri::command]
async fn load_stacks(folder: String) -> Result<Vec<Vec<String>>, String> {
    stacks::load(Path::new(&folder))
}

#[tauri::command]
async fn save_stacks(folder: String, stacks: Vec<Vec<String>>) -> Result<(), String> {
    let folder = PathBuf::from(folder);
    if !folder.is_dir() {
        return Err("folder not found".into());
    }
    stacks::save(&folder, &stacks)
}

/// Pastes the copied settings of the chosen groups onto each file. Previews keep the old look until Camera Raw
/// re-renders them (the page marks those DNGs as outdated).
#[tauri::command]
async fn paste_develop(paths: Vec<String>, groups: Vec<String>, state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let settings = state.clip.lock().unwrap().clone();
    if settings.is_empty() {
        return Err("Copy settings from a photo first (Ctrl+Alt+C)".into());
    }
    Ok(each(&paths, |p| xmp::update(p, |x| xmp::paste(x, &settings, &groups))))
}

#[tauri::command]
async fn drives() -> Vec<String> {
    fs::drives()
}

#[tauri::command]
async fn subfolders(path: String) -> Result<Vec<fs::Folder>, String> {
    fs::subfolders(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_files(path: String, app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Vec<fs::FileEntry>, String> {
    let files = fs::list(Path::new(&path), &state.meta).map_err(|e| e.to_string())?;
    let mut watched = state.watched.lock().unwrap();
    if *watched != Path::new(&path)
        && let Some(file) = last_folder_file(&app)
    {
        let _ = std::fs::create_dir_all(file.parent().unwrap()).and_then(|_| std::fs::write(file, &path));
    }
    *watched = PathBuf::from(&path);
    Ok(files)
}

/// Where the folder on screen is remembered: a file, so the installed app and the dev build start in the same place.
fn last_folder_file(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("last-folder.txt"))
}

/// The folder to start in: the last one opened (`saved`: what an older version remembered) while it still exists,
/// else the user's Pictures folder.
#[tauri::command]
fn start_folder(saved: Option<String>, app: tauri::AppHandle) -> Option<String> {
    let last = last_folder_file(&app).and_then(|f| std::fs::read_to_string(f).ok());
    last.into_iter()
        .chain(saved)
        .find(|p| Path::new(p).is_dir())
        .or_else(|| app.path().picture_dir().ok().map(|p| p.to_string_lossy().into_owned()))
}

/// Converts raw files of one folder to DNG in the background, with `convert-progress` events; the originals move to
/// an Originals subfolder. Only runs after the user confirmed in the app.
#[tauri::command]
async fn convert_to_dng(paths: Vec<String>, app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let exe = convert::converter().ok_or("Adobe DNG Converter wasn't found. Install it (free, from adobe.com), then try again.")?;
    let files: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| convert::is_raw(p) && p.is_file()).collect();
    if files.iter().any(|f| f.parent() != files[0].parent()) {
        return Err("Pick raw files from one folder.".into());
    }
    if state.converting.swap(true, Ordering::SeqCst) {
        return Err("A conversion is already running.".into());
    }
    std::thread::spawn(move || {
        convert::run(&exe, &files, |p| {
            let _ = app.emit("convert-progress", p);
            let _ = app.emit("cache-changed", ()); // new DNGs in, originals out: the open folder reloads
        });
        app.state::<AppState>().converting.store(false, Ordering::SeqCst);
    });
    Ok(())
}

/// Opens files the way a double-click should: photos in Camera Raw via Photoshop (found through its App Paths
/// entry, so any version), anything else in its default app. Only existing files; never a command or URL.
#[tauri::command]
async fn open_files(paths: Vec<String>) -> Result<(), String> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).filter(|p| p.is_file()).collect();
    let (photos, others): (Vec<&PathBuf>, Vec<&PathBuf>) = files.iter().partition(|p| fs::opens_in_camera_raw(p));
    let run = |file: &str, params: Option<String>| {
        let (file, params) = (wide(file), params.as_deref().map(wide));
        let p = params.as_ref().map_or(std::ptr::null(), |p| p.as_ptr());
        // Returns a value above 32 on success.
        let r = unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), file.as_ptr(), p, std::ptr::null(), SW_SHOWNORMAL) };
        r as isize > 32
    };
    if !photos.is_empty() {
        let params = photos.iter().map(|p| format!("\"{}\"", p.display())).collect::<Vec<_>>().join(" ");
        if !run("Photoshop.exe", Some(params)) {
            return Err("Photoshop wasn't found. Camera Raw opens through Photoshop; install it, then try again.".into());
        }
    }
    for p in others {
        if !run(&p.to_string_lossy(), None) {
            return Err(format!("Windows has no app to open {}", p.display()));
        }
    }
    Ok(())
}

/// How many photos Apply My Style has learned from; None when the tool isn't installed.
#[tauri::command]
async fn style_info() -> Option<u32> {
    style::learned()
}

/// Runs Apply My Style (`learn`, `apply` or `clean`) on raw files or folders and returns its report.
#[tauri::command]
async fn run_style(cmd: String, paths: Vec<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || style::run(&cmd, &paths)).await.map_err(|e| e.to_string())?
}

/// The raw files among `paths` that Apply My Style marked for an AI mask update.
#[tauri::command]
async fn ai_mask_photos(paths: Vec<String>) -> Vec<String> {
    style::ai_masks(&paths)
}

/// Shows a file or folder selected in Explorer, or (inside) opens a folder in Explorer. Only existing paths.
#[tauri::command]
async fn reveal(path: String, inside: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let p = PathBuf::from(&path);
    if !p.exists() || (inside && !p.is_dir()) {
        return Err(format!("{path} isn't there anymore"));
    }
    let params = if inside { format!("\"{}\"", p.display()) } else { format!("/select,\"{}\"", p.display()) };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let r = unsafe {
        ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide("explorer.exe").as_ptr(), wide(&params).as_ptr(), std::ptr::null(), SW_SHOWNORMAL)
    };
    if r as isize > 32 { Ok(()) } else { Err("Explorer didn't start".into()) }
}

/// Downloads these online-only files in the background, in this order, instead of whatever was still waiting.
/// Progress arrives as `download` events.
#[tauri::command]
async fn download(paths: Vec<String>, queue: State<'_, download::Queue>) -> Result<(), String> {
    queue.set(paths.into_iter().map(PathBuf::from).collect());
    Ok(())
}

/// `http://bv.localhost/<256|1024|full>/<encoded path>?v=<date>`: a photo's preview (see preview.rs).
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

/// Once a second, tells the page when the folder on screen changes: a photo edited elsewhere (Camera Raw
/// re-renders a DNG's previews), added or removed. Reported once the folder has been still for a second, so a file
/// still being written isn't read half-way.
// ponytail: one directory listing a second; on a slow network share, poll less often if it gets noticed.
fn poll_changes(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    let (mut last, mut settling) = ((PathBuf::new(), 0), false);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let folder = state.watched.lock().unwrap().clone();
        let sig = fs::signature(&folder);
        if folder != last.0 {
            settling = false;
        } else if sig != last.1 {
            settling = true;
        } else if settling {
            settling = false;
            let _ = app.emit("cache-changed", ());
        }
        last = (folder, sig);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("bv", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            tauri::async_runtime::spawn_blocking(move || responder.respond(image(&app.state::<AppState>(), &path)));
        })
        .manage(download::Queue::default())
        .setup(|app| {
            let thumbs = app.path().app_cache_dir().map(|d| d.join("thumbs")).unwrap_or_else(|_| std::env::temp_dir().join("index-thumbs"));
            app.manage(AppState {
                watched: Mutex::default(),
                meta: fs::MetaCache::default(),
                thumbs,
                converting: AtomicBool::new(false),
                clip: Mutex::default(),
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || poll_changes(handle));
            for _ in 0..download::PARALLEL {
                let handle = app.handle().clone();
                std::thread::spawn(move || download::worker(handle));
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_folder,
            drives,
            subfolders,
            list_files,
            convert_to_dng,
            download,
            open_files,
            reveal,
            style_info,
            run_style,
            ai_mask_photos,
            set_meta,
            copy_develop,
            paste_develop,
            rename_files,
            load_stacks,
            save_stacks
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
