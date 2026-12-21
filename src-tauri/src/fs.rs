//! The real filesystem: drives, folders and the files in a folder, with what each photo says about itself.
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use crate::dates::unix;
use crate::{jpeg, tiff, video, xmp};

const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4; // FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM
/// Cloud placeholders (QSync, OneDrive, ...): the content lives elsewhere, and reading even one byte makes the sync
/// client download the whole file first. FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN | OFFLINE.
const ONLINE_ONLY: u32 = 0x40_0000 | 0x4_0000 | 0x1000;

pub fn online_only(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & ONLINE_ONLY != 0
}

/// The file is on this PC (exists and isn't an online-only placeholder), so reading it downloads nothing.
pub fn is_local(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| !online_only(&m))
}

/// On a network share: a UNC path, or a drive letter mapped to one.
pub fn on_network(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(Component::Prefix(p)) = path.components().next() else { return false };
    match p.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
        // SAFETY: the wide string is NUL-terminated and lives until the call returns.
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => unsafe { GetDriveTypeW(crate::win::wide(format!("{}:\\", d as char)).as_ptr()) == 4 },
        _ => false,
    }
}

/// Raw formats Adobe DNG Converter turns into DNG.
pub(crate) const RAW_EXT: &[&str] = &["nef", "nrw", "cr2", "cr3", "crw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "x3f", "3fr", "iiq"];
/// Photos and videos besides raw files; anything else shows as an icon and never downloads.
const MEDIA_EXT: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "heif", "tif", "tiff", "psd", "psb", "dng", "mp4", "mov"];
const VIDEO_EXT: &[&str] = &["mp4", "mov"];

/// The content type of an image the webview shows as it is, by its extension; None for any other file.
pub fn web_mime(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        _ => None,
    }
}

/// The file's name, "" for a path without one.
pub fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A file opened for a few small reads, without read-ahead: on a network share that pulls several times what's asked.
/// Reading a NEF's listing details over Wi-Fi from a NAS: 840 KB a photo with read-ahead, 145 KB without (3x faster).
pub fn open_random(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_RANDOM_ACCESS).open(path)
}

/// Up to `n` bytes from where `f` is, asked for in one read: on a network share each read waits a round trip.
pub fn read_up_to(f: &mut fs::File, n: usize) -> io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut buf = vec![0; n];
    let mut got = 0;
    while got < n {
        match f.read(&mut buf[got..])? {
            0 => break,
            k => got += k,
        }
    }
    buf.truncate(got);
    Ok(buf)
}

/// Where My Style keeps the settings it replaced: `photo.xmp.bak` beside a raw file, `photo.dng.xmp.bak` for a DNG
/// (whose settings are inside it).
pub fn xmp_backup(photo: &Path) -> PathBuf {
    if is_raw(photo) {
        return photo.with_extension("xmp.bak");
    }
    let mut name = photo.as_os_str().to_owned();
    name.push(".xmp.bak");
    name.into()
}

/// The hidden files that belong to a photo and go where it goes: a raw file's settings (.xmp), Camera Raw's AI data
/// (.acr), and the settings My Style replaced. Whether they exist isn't checked.
pub fn sidecars(photo: &Path) -> Vec<PathBuf> {
    if is_raw(photo) {
        vec![photo.with_extension("xmp"), photo.with_extension("acr"), xmp_backup(photo)]
    } else if ext(photo) == "dng" {
        vec![photo.with_extension("acr"), xmp_backup(photo)]
    } else {
        Vec::new()
    }
}

/// Whether a file name is one of those sidecars, which belong to their photo and are never listed.
pub fn is_sidecar(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".xmp", ".acr", ".xmp.bak"].iter().any(|e| lower.ends_with(e))
}

/// The extension in lower case, "" when there is none.
pub fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_raw(path: &Path) -> bool {
    RAW_EXT.contains(&ext(path).as_str())
}

pub fn is_video(path: &Path) -> bool {
    VIDEO_EXT.contains(&ext(path).as_str())
}

/// A file the double-click opens in Camera Raw via Photoshop, rather than in its default app.
pub fn opens_in_camera_raw(path: &Path) -> bool {
    let ext = ext(path);
    (RAW_EXT.contains(&ext.as_str()) || MEDIA_EXT.contains(&ext.as_str())) && !VIDEO_EXT.contains(&ext.as_str())
}

/// Writes next to the target under a unique hidden name and renames it over, so the target is never half-written
/// and two writers at once can't mix their bytes.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    save_atomic(path, |tmp| fs::write(tmp, bytes))
}

/// write_atomic for one of Index's hidden files in a folder (stacks, filters). Windows refuses to replace a hidden
/// file, so it's unhidden first and hidden again after.
pub fn write_hidden(path: &Path, bytes: &[u8]) -> io::Result<()> {
    crate::win::set_hidden(path, false);
    write_atomic(path, bytes)?;
    crate::win::set_hidden(path, true);
    Ok(())
}

/// As write_atomic, for a writer that saves to a path itself (libvips): `save` writes the hidden file.
pub fn save_atomic(path: &Path, save: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.{}.index-tmp", name(path), unique()));
    save(&tmp).and_then(|()| fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// A name part no other file or run of this app uses at the same time: the process and a count.
pub fn unique() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// The open tabs' folders and the index of the one in front, kept between runs in the config folder (a file, so the
/// installed app and the dev build agree).
#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct SavedTabs {
    pub folders: Vec<PathBuf>,
    pub active: usize,
}

pub fn save_tabs(config: &Path, tabs: &SavedTabs) -> io::Result<()> {
    fs::create_dir_all(config)?;
    write_atomic(&config.join("tabs.json"), &serde_json::to_vec(tabs)?)
}

/// The tabs to start with: last run's whose folders still exist, with the one in front still in front (else the next
/// one left). With none: the folder shown last before Index had tabs, else `fallback` (the user's Pictures).
pub fn start_tabs(config: &Path, fallback: Option<PathBuf>) -> SavedTabs {
    let saved: SavedTabs = fs::read(config.join("tabs.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // Side by side: a folder on a sleeping NAS takes seconds to answer.
    let there: Vec<bool> = std::thread::scope(|s| {
        let asked: Vec<_> = saved.folders.iter().map(|f| s.spawn(move || f.is_dir())).collect();
        asked.into_iter().map(|h| h.join().unwrap_or(false)).collect()
    });
    let folders: Vec<PathBuf> = saved.folders.iter().zip(&there).filter(|(_, t)| **t).map(|(f, _)| f.clone()).collect();
    if folders.is_empty() {
        let last = fs::read_to_string(config.join("last-folder.txt")).ok().map(PathBuf::from).filter(|p| p.is_dir());
        return SavedTabs { folders: last.or(fallback).into_iter().collect(), active: 0 };
    }
    let before = there.iter().take(saved.active).filter(|&&t| t).count();
    SavedTabs { active: before.min(folders.len() - 1), folders }
}

#[derive(Serialize)]
pub struct Drive {
    pub path: String,
    /// fixed, removable, network or cd: the folder tree's icon.
    pub kind: &'static str,
}

/// The drive letters in use, one bit each (A is bit 0): it changes when a card or USB drive comes or goes.
pub fn drive_mask() -> u32 {
    // SAFETY: takes no arguments and only reads the system's drive list.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() }
}

/// The roots (`C:\`) of the drive letters set in `mask`.
pub fn drive_roots(mask: u32) -> impl Iterator<Item = String> {
    (0..26u8).filter(move |i| mask & (1 << i) != 0).map(|i| format!("{}:\\", (b'A' + i) as char))
}

/// A memory card: a drive with a DCIM folder.
pub fn is_card(root: &Path) -> bool {
    root.join("DCIM").is_dir()
}

/// Drive roots like `C:\` and their kind. GetLogicalDrives and GetDriveTypeW never read the drives, so a disconnected
/// network drive can't hang them.
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    drive_roots(drive_mask())
        .map(|path| {
            // SAFETY: the wide string is NUL-terminated and lives until the call returns.
            let kind = match unsafe { GetDriveTypeW(crate::win::wide(&path).as_ptr()) } {
                2 => "removable",
                4 => "network",
                5 => "cd",
                _ => "fixed",
            };
            Drive { path, kind }
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub name: String,
    pub path: String,
    /// Has a subfolder of its own, so the folder tree shows an expand chevron.
    pub has_children: bool,
}

/// Hidden like Explorer hides them, plus dot-folders (.ssh, .cache, ...) that tools create unhidden.
fn is_visible_dir(e: &fs::DirEntry) -> bool {
    !e.file_name().to_string_lossy().starts_with('.')
        && e.metadata().is_ok_and(|m| m.is_dir() && m.file_attributes() & HIDDEN_OR_SYSTEM == 0)
}

pub fn subfolders(path: &Path) -> std::io::Result<Vec<Folder>> {
    // On a network share looking inside costs a second for a folder of 2,000 photos (over Wi-Fi), so its folders show
    // a chevron until opened, as in Explorer.
    let remote = on_network(path);
    let mut out: Vec<Folder> = fs::read_dir(path)?
        .flatten()
        .filter(is_visible_dir)
        .map(|e| Folder {
            name: e.file_name().to_string_lossy().into_owned(),
            path: e.path().to_string_lossy().into_owned(),
            // Stops at the first subfolder; a folder that can't be read just shows no chevron.
            has_children: remote || fs::read_dir(e.path()).is_ok_and(|mut d| d.any(|c| c.as_ref().is_ok_and(is_visible_dir))),
        })
        .collect();
    out.sort_by_key(|f| f.name.to_lowercase());
    Ok(out)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    /// Unix seconds.
    pub modified: u64,
    /// A raw format DNG Converter can turn into DNG.
    pub raw: bool,
    /// A photo or video; other files show as an icon and never download.
    pub media: bool,
    /// A video (.mp4, .mov).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    /// A .dng file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dng: bool,
    /// Only a placeholder on this PC (e.g. QSync online-only): the app never reads it, so nothing downloads.
    pub online: bool,
    /// Not read yet: a folder new to the cache shows at once, and its photos follow as they're read (`list_soon`).
    pub pending: bool,
    /// The preview Index can show, if any (none for online-only files and types it can't preview).
    pub preview: Option<Render>,
    /// When Camera Raw last rendered it as its settings are now (see camera_raw.rs): that render is its preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rendered: Option<u64>,
    #[serde(flatten)]
    pub meta: Meta,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Render {
    /// Versions the image URL: a DNG's render time (Camera Raw rewrites it), else the file's modified time.
    pub date: u64,
    /// Larger than 2048 px, so the loupe can zoom to 100 %.
    pub full: bool,
}

/// What the grid, the filters and the Metadata panel know about a photo, all read from the photo and its sidecar.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub rating: i64,
    pub label: Option<String>,
    /// EXIF orientation (1, 3, 6, 8); previews are stored unrotated.
    pub rotation: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// A video's length in seconds and frames per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    /// Marked for Camera Raw to update its AI edits (pasted AI masks, a DNG made from a raw file with AI edits).
    // ponytail: a photo read before this field existed shows unmarked until it changes; a re-read of every folder
    // would cost more (minutes for a big NAS folder).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai_update: bool,
    #[serde(flatten)]
    pub exif: tiff::Exif,
}

impl Default for Meta {
    fn default() -> Self {
        Meta { rating: 0, label: None, rotation: 1, width: None, height: None, duration: None, fps: None, ai_update: false, exif: tiff::Exif::default() }
    }
}

/// Files read at once when a folder lists photos it hasn't read before.
const READERS: usize = 16;

/// What a cached read is still good for: the file's write time (in 100 ns steps, so two edits within one second
/// differ) and size, its sidecar's write time and size, and whether it's online-only.
type Stamp = (u64, u64, Option<(u64, u64)>, bool);
type Read = (Stamp, Meta, Option<Render>);

/// What was read per file, with the (modified, size, sidecar modified, online-only) it was read at: the folder
/// reloads every time a file in it changes, and this keeps that from re-reading every photo. A download changes only
/// the online-only flag, so it's part of the key. Each folder's reads are also saved in `dir`, so a folder opened before
/// lists from its directory alone after a restart: on a NAS, 2,064 photos took 191 s to read and 1.2 s from the cache.
// ponytail: memory grows by one entry per photo seen this session; fine for browsing, bound it if memory shows up.
#[derive(Default)]
pub struct MetaCache {
    files: Mutex<HashMap<PathBuf, Read>>,
    /// Folders whose saved reads were loaded this session.
    loaded: Mutex<std::collections::HashSet<PathBuf>>,
    /// Files being read in the background (`list_soon`): a reload meanwhile doesn't read them a second time.
    reading: Mutex<std::collections::HashSet<PathBuf>>,
    /// Where each folder's reads are saved, by name; None keeps them in memory only.
    pub dir: Option<PathBuf>,
}

impl MetaCache {
    pub fn saved_in(dir: PathBuf) -> MetaCache {
        MetaCache { dir: Some(dir), ..MetaCache::default() }
    }

    fn file(&self, folder: &Path) -> Option<PathBuf> {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new(); // fixed keys: the same folder maps to the same file every run
        folder.to_string_lossy().to_lowercase().hash(&mut h);
        Some(self.dir.as_ref()?.join(format!("{:016x}.json", h.finish())))
    }

    /// The folder's saved reads into memory, once a session; ones already in memory are newer.
    fn load(&self, folder: &Path) {
        let Some(file) = self.file(folder) else { return };
        if !self.loaded.lock().unwrap().insert(folder.to_path_buf()) {
            return;
        }
        let saved: HashMap<String, Read> = fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut files = self.files.lock().unwrap();
        for (name, read) in saved {
            files.entry(folder.join(name)).or_insert(read);
        }
    }

    /// Saves the reads of the files `listed` in `folder`, so files since deleted drop out.
    fn save(&self, folder: &Path, listed: &[FileEntry]) {
        let Some(file) = self.file(folder) else { return };
        let json = {
            let files = self.files.lock().unwrap();
            let mine: HashMap<&str, &Read> = listed.iter().filter_map(|f| Some((f.name.as_str(), files.get(Path::new(&f.path))?))).collect();
            serde_json::to_vec(&mine)
        };
        if let (Ok(json), Some(dir)) = (json, file.parent()) {
            let _ = fs::create_dir_all(dir).and_then(|_| save_atomic(&file, |tmp| fs::write(tmp, &json)));
        }
    }
}

/// The folder's files with every photo read (new ones 16 at a time): a card's folders to import from, tests and
/// benchmarks. The grid uses `list_soon`.
pub fn list(path: &Path, cache: &MetaCache) -> std::io::Result<Vec<FileEntry>> {
    let (mut files, todo) = entries(path, cache)?;
    read_into(path, cache, &mut files, &todo, &|| true, &mut |_| {});
    Ok(files)
}

/// The folder's files after at most `wait` spent reading new photos. Those not read by then come back `pending`, are
/// read on in the background while `go_on` holds, and go to `read` in batches as they come. A folder on this PC is
/// usually read in time; 2,000 new photos on a NAS show at once instead of after a minute.
pub fn list_soon(
    path: &Path,
    cache: &'static MetaCache,
    wait: Duration,
    go_on: impl Fn() -> bool + Send + Sync + 'static,
    read: impl Fn(Vec<FileEntry>) + Send + 'static,
) -> std::io::Result<Vec<FileEntry>> {
    use std::sync::mpsc::RecvTimeoutError;
    let (mut files, todo) = entries(path, cache)?;
    if todo.is_empty() {
        return Ok(files);
    }
    cache.reading.lock().unwrap().extend(todo.iter().map(|t| t.path.clone()));
    let (tx, rx) = std::sync::mpsc::channel();
    let (folder, mut mine) = (path.to_path_buf(), files.clone());
    std::thread::spawn(move || {
        read_into(&folder, cache, &mut mine, &todo, &go_on, &mut |batch| {
            let _ = tx.send(batch);
        });
        let mut reading = cache.reading.lock().unwrap();
        for t in &todo {
            reading.remove(&t.path);
        }
    });
    let at: HashMap<String, usize> = files.iter().enumerate().map(|(i, f)| (f.path.clone(), i)).collect();
    let deadline = Instant::now() + wait;
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(batch) => batch.into_iter().filter_map(|f| Some((*at.get(&f.path)?, f))).for_each(|(i, f)| files[i] = f),
            Err(RecvTimeoutError::Disconnected) => return Ok(files), // all read in time
            Err(RecvTimeoutError::Timeout) => break,
        }
    }
    std::thread::spawn(move || rx.into_iter().for_each(read));
    Ok(files)
}

/// A file the cache doesn't know: its place in the listing, and what reading it takes.
struct Todo {
    i: usize,
    path: PathBuf,
    stamp: Stamp,
    ext: String,
    raw: bool,
    online: bool,
    modified: u64,
    sidecar: bool,
}

/// The folder's files as the cache knows them (`pending` where it doesn't), and the files to read: all of those but
/// the ones already being read in the background.
fn entries(path: &Path, cache: &MetaCache) -> std::io::Result<(Vec<FileEntry>, Vec<Todo>)> {
    cache.load(path);
    let entries: Vec<(fs::DirEntry, fs::Metadata)> = fs::read_dir(path)?
        .flatten()
        .filter_map(|e| e.metadata().ok().map(|m| (e, m)))
        .filter(|(_, m)| m.is_file() && m.file_attributes() & HIDDEN_OR_SYSTEM == 0)
        .collect();
    // Sidecars by lower-case stem: (write time, size, online-only). A raw file's rating and label live in its sidecar.
    let sidecars: HashMap<String, (u64, u64, bool)> = entries
        .iter()
        .filter_map(|(e, m)| {
            let lower = e.file_name().to_string_lossy().to_lowercase();
            let stem = lower.strip_suffix(".xmp")?.to_string();
            Some((stem, (m.last_write_time(), m.len(), online_only(m))))
        })
        .collect();
    // The labels file (labels.rs) is the "sidecar" of every file whose XMP it keeps.
    let labels = fs::metadata(path.join(crate::labels::FILE)).ok().map(|m| (m.last_write_time(), m.len()));
    let reading = cache.reading.lock().unwrap();
    let mut files = Vec::new();
    let mut todo = Vec::new();
    for (entry, meta) in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        // Dot-files are tools' data (stacks, temp files).
        if is_sidecar(&name) || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let modified = meta.modified().map(unix).unwrap_or(0);
        let online = online_only(&meta);
        let raw = RAW_EXT.contains(&ext);
        let stem = lower.rsplit_once('.').map_or(lower.as_str(), |(s, _)| s);
        // A sidecar on this PC counts even when its raw file is online-only.
        let sidecar = sidecars.get(stem).filter(|&&(.., off)| raw && !off).map(|&(t, len, _)| (t, len));
        let sidecar = if xmp::in_folder(&path) { labels } else { sidecar };
        let stamp = (meta.last_write_time(), meta.len(), sidecar, online);
        // A video read before videos had pictures is read again, once.
        let stale = |c: &Read| VIDEO_EXT.contains(&ext) && !online && c.2.is_none();
        let known = cache.files.lock().unwrap().get(&path).filter(|c| c.0 == stamp && !stale(c)).map(|c| (c.1.clone(), c.2));
        let pending = known.is_none();
        if pending && !reading.contains(&path) {
            let (ext, sidecar) = (ext.to_string(), sidecar.is_some());
            todo.push(Todo { i: files.len(), path: path.clone(), stamp, ext, raw, online, modified, sidecar });
        }
        let (m, preview) = known.unwrap_or_default();
        files.push(FileEntry {
            name,
            path: path.to_string_lossy().into_owned(),
            bytes: meta.len(),
            modified,
            raw,
            media: raw || MEDIA_EXT.contains(&ext),
            video: VIDEO_EXT.contains(&ext),
            dng: ext == "dng",
            online,
            pending,
            preview,
            rendered: None,
            meta: m,
        });
    }
    // In name order, as the grid starts: a NAS lists its files in an order of its own, and the top of the grid would
    // wait for the whole folder.
    todo.sort_by_cached_key(|t| files[t.i].name.to_lowercase());
    Ok((files, todo))
}

/// Reads `todo` into `files` and the cache, 16 at a time while `go_on` holds, handing what was read to `done` about
/// every quarter second; then saves the folder's reads. Several at once: each photo takes a few small reads, which
/// wait on the disk (or the network) far longer than they take to parse.
fn read_into(
    folder: &Path,
    cache: &MetaCache,
    files: &mut [FileEntry],
    todo: &[Todo],
    go_on: &(dyn Fn() -> bool + Sync),
    done: &mut dyn FnMut(Vec<FileEntry>),
) {
    if todo.is_empty() {
        return;
    }
    let next = AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..todo.len().min(READERS) {
            let (tx, next) = (tx.clone(), &next);
            s.spawn(move || {
                while go_on()
                    && let Some(t) = todo.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let sidecar = t.sidecar.then(|| t.path.with_extension("xmp"));
                    let _ = tx.send((t, read(&t.path, &t.ext, t.raw, t.online, t.modified, sidecar)));
                }
            });
        }
        drop(tx);
        let (mut batch, mut sent) = (Vec::new(), Instant::now());
        for (t, (m, preview)) in rx {
            cache.files.lock().unwrap().insert(t.path.clone(), (t.stamp, m.clone(), preview));
            let f = &mut files[t.i];
            (f.meta, f.preview, f.pending) = (m, preview, false);
            batch.push(f.clone());
            if sent.elapsed() > Duration::from_millis(250) {
                done(std::mem::take(&mut batch));
                sent = Instant::now();
            }
        }
        if !batch.is_empty() {
            done(batch);
        }
    });
    cache.save(folder, files);
}

/// Reads a photo's metadata and finds its preview. Never opens an online-only file: that would download it.
fn read(path: &Path, ext: &str, raw: bool, online: bool, modified: u64, sidecar: Option<PathBuf>) -> (Meta, Option<Render>) {
    let mut m = Meta::default();
    let mut preview = None;
    if !online && (ext == "dng" || raw) {
        // A DNG keeps its XMP inside; a raw file's is the sidecar, read below.
        if let Ok(i) = tiff::info(path, ext == "dng") {
            // Pixel size only from a full-size preview; a medium one would understate it.
            let full = i.previews.last().filter(|p| p.width.max(p.height) > 2048);
            (m.width, m.height) = (full.map(|p| p.width as i64), full.map(|p| p.height as i64));
            m.rotation = i.orientation as i64;
            (m.rating, m.label, m.ai_update) = (i.rating, i.label, i.ai_update);
            let date = if ext == "dng" { i.rendered.unwrap_or(modified) } else { modified };
            preview = i.previews.last().map(|_| Render { date, full: full.is_some() });
            m.exif = i.exif;
        }
    } else if !online && matches!(ext, "jpg" | "jpeg") {
        // One read for EXIF, size and XMP.
        let head = jpeg::head(path).unwrap_or_default();
        if let Ok((exif, orientation, size)) = tiff::jpeg_info(&head) {
            (m.exif, m.rotation) = (exif, orientation as i64);
            (m.width, m.height) = (size.map(|s| s.0 as i64), size.map(|s| s.1 as i64));
        }
        if let Some(x) = xmp::in_jpeg(&head) {
            from_xmp(&mut m, &x);
        }
        preview = Some(Render { date: modified, full: m.width.max(m.height).is_some_and(|e| e > 2048) });
    } else if !online && web_mime(ext).is_some() {
        preview = Some(Render { date: modified, full: true });
    } else if !online && VIDEO_EXT.contains(&ext) {
        if let Some(v) = video::info(path) {
            (m.duration, m.fps, m.width, m.height) = (Some(v.duration), v.fps, v.width, v.height);
            (m.exif.camera, m.exif.created) = (v.camera, v.created);
        }
        preview = Some(Render { date: modified, full: false });
    }
    if !online && matches!(ext, "tif" | "tiff") {
        if let Some(x) = xmp::read(path).ok().flatten() {
            from_xmp(&mut m, &x);
        }
    }
    if let Some(x) = sidecar.and_then(|s| fs::read_to_string(s).ok()) {
        from_xmp(&mut m, &x);
    }
    // Not the file itself: even an online-only one has its label.
    if xmp::in_folder(path)
        && let Ok(Some(x)) = crate::labels::get(path)
    {
        from_xmp(&mut m, &x);
    }
    (m, preview)
}

/// Rating, label and the AI-update mark from a photo's XMP.
fn from_xmp(m: &mut Meta, x: &str) {
    (m.rating, m.label) = xmp::rating_label(x);
    m.ai_update = crate::style::needs_ai_update(x);
}

/// Names, sizes and modified times of a folder's entries in one number: it changes when a file is added, removed or
/// rewritten. Read from the directory listing alone, so online-only files are never opened.
pub fn signature(folder: &Path) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    static SEED: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
    let seed = SEED.get_or_init(RandomState::new);
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    // Summed, so the order the file system lists them in doesn't matter. Index's own files (filters, stacks, renames
    // under way) don't count: ticking a filter mustn't reload the folder. Labels do (set on another PC, say).
    let counts = |n: &str| !n.starts_with(".index-") || n == crate::labels::FILE;
    entries.flatten().filter(|e| counts(&e.file_name().to_string_lossy())).fold(0u64, |sum, e| {
        let m = e.metadata().ok();
        sum.wrapping_add(seed.hash_one((e.file_name(), m.as_ref().map(|m| m.len()), m.and_then(|m| m.modified().ok()))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The folder signature notices a file rewritten in place (same name and size, new time), but not a reread.
    #[test]
    fn signature_follows_rewrites() {
        let dir = std::env::temp_dir().join(format!("index-sig-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.dng"), "one").unwrap();
        let first = signature(&dir);
        let again = signature(&dir);
        let f = fs::File::options().write(true).open(dir.join("a.dng")).unwrap();
        f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
        drop(f);
        let rewritten = signature(&dir);
        fs::write(dir.join(".index-filters.json"), "{}").unwrap();
        let own = signature(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(first, again);
        assert_ne!(first, rewritten);
        assert_eq!(rewritten, own, "Index's own files don't count");
        assert_eq!(signature(&dir), 0, "a folder that's gone");
    }

    /// Folders know whether they have subfolders; the listing shows every file except sidecars (.xmp, .acr,
    /// .xmp.bak) and dot-files.
    #[test]
    fn folders_and_all_files() {
        let dir = std::env::temp_dir().join(format!("index-fs-{}", std::process::id()));
        fs::create_dir_all(dir.join(r"a\inner")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        fs::create_dir_all(dir.join(".tool")).unwrap();
        for f in ["report.pdf", "photo.jpg", "photo.xmp", "photo.acr", "photo.dng.xmp.bak", ".stacks.json"] {
            fs::write(dir.join(f), b"x").unwrap();
        }
        let folders = subfolders(&dir).unwrap();
        let files = list(&dir, &MetaCache::default()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        let tree: Vec<_> = folders.iter().map(|f| (f.name.as_str(), f.has_children)).collect();
        assert_eq!(tree, [("a", true), ("b", false)]);
        let mut shown: Vec<_> = files.iter().map(|f| (f.name.as_str(), f.media)).collect();
        shown.sort();
        assert_eq!(shown, [("photo.jpg", true), ("report.pdf", false)]);
        assert!(opens_in_camera_raw(Path::new("x.NEF")) && !opens_in_camera_raw(Path::new("x.mov")));
        assert!(is_raw(Path::new(r"C:\a\b.NEF")) && is_raw(Path::new("x.cr3")));
        assert!(!is_raw(Path::new("x.dng")) && !is_raw(Path::new("x.jpg")) && !is_raw(Path::new("nef")));
    }

    /// A second rating within the same second still shows: the cache knows the sidecar's time to 100 ns.
    #[test]
    fn quick_rerating_is_read_again() {
        let dir = std::env::temp_dir().join(format!("index-rerate-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.nef"), b"x").unwrap();
        let second = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let rate = |stars: u8, at: std::time::SystemTime| {
            fs::write(dir.join("a.xmp"), format!(r#"<x xmp:Rating="{stars}"/>"#)).unwrap();
            fs::File::options().write(true).open(dir.join("a.xmp")).unwrap().set_modified(at).unwrap();
        };
        let cache = MetaCache::default();
        rate(1, second);
        let first = list(&dir, &cache).unwrap()[0].meta.rating;
        rate(2, second + Duration::from_millis(300));
        let again = list(&dir, &cache).unwrap()[0].meta.rating;
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((first, again), (1, 2));
    }

    /// After a restart (a new cache on the same folder) a folder lists from what was saved: a sidecar rewritten with
    /// the same time and size isn't read again; one with a new time is.
    #[test]
    fn saved_reads_outlive_a_restart() {
        let dir = std::env::temp_dir().join(format!("index-saved-{}", std::process::id()));
        let (photos, saved) = (dir.join("photos"), dir.join("cache"));
        fs::create_dir_all(&photos).unwrap();
        fs::write(photos.join("a.nef"), b"x").unwrap();
        let at = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let rate = |stars: u8, at: std::time::SystemTime| {
            fs::write(photos.join("a.xmp"), format!(r#"<x xmp:Rating="{stars}"/>"#)).unwrap();
            fs::File::options().write(true).open(photos.join("a.xmp")).unwrap().set_modified(at).unwrap();
        };
        let rating = || list(&photos, &MetaCache::saved_in(saved.clone())).unwrap()[0].meta.rating;
        rate(1, at);
        let first = rating();
        rate(2, at); // same time and size: only a cache that wasn't saved would see it
        let restarted = rating();
        rate(3, at + Duration::from_secs(1));
        let changed = rating();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((first, restarted, changed), (1, 1, 3));
    }

    #[test]
    fn network_paths() {
        assert!(on_network(Path::new(r"\\nas\home\Photos")) && on_network(Path::new(r"\\?\UNC\nas\home")));
        assert!(!on_network(&std::env::temp_dir()) && !on_network(Path::new("relative")));
    }

    /// A listing that can't wait comes back at once with its photos pending; they follow, read. Listed again meanwhile,
    /// they aren't read a second time.
    #[test]
    fn photos_follow_their_listing() {
        use std::sync::atomic::AtomicBool;
        use std::sync::{Arc, mpsc};
        let dir = std::env::temp_dir().join(format!("index-soon-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for n in ["a", "b"] {
            fs::write(dir.join(format!("{n}.nef")), b"x").unwrap();
        }
        fs::write(dir.join("a.xmp"), r#"<x xmp:Rating="2"/>"#).unwrap();
        let cache: &'static MetaCache = Box::leak(Box::new(MetaCache::default()));
        let open = Arc::new(AtomicBool::new(false)); // holds the readers until both listings are back
        let gate = open.clone();
        let go_on = move || {
            while !gate.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            true
        };
        let (tx, rx) = mpsc::channel();
        let first = list_soon(&dir, cache, Duration::ZERO, go_on, move |batch| tx.send(batch).unwrap()).unwrap();
        let (tx2, rx2) = mpsc::channel::<Vec<FileEntry>>();
        let second = list_soon(&dir, cache, Duration::ZERO, || true, move |batch| tx2.send(batch).unwrap()).unwrap();
        open.store(true, Ordering::SeqCst);
        let mut read = Vec::new();
        while read.len() < 2 {
            read.extend(rx.recv_timeout(Duration::from_secs(10)).unwrap());
        }
        read.sort_by(|a, b| a.name.cmp(&b.name));
        let listed = list(&dir, cache).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(first.iter().chain(&second).all(|f| f.pending), "nothing read yet");
        assert!(rx2.recv().is_err(), "the second listing read nothing itself");
        assert_eq!(read.iter().map(|f| (f.pending, f.meta.rating)).collect::<Vec<_>>(), [(false, 2), (false, 0)]);
        assert!(listed.iter().all(|f| !f.pending), "known once read");
    }

    /// Index starts with last run's tabs whose folders are still there; before it had tabs, in the folder it showed
    /// last; else in the fallback (Pictures).
    #[test]
    fn starts_with_the_tabs_still_there() {
        let config = std::env::temp_dir().join(format!("index-start-{}", std::process::id()));
        let [a, b, c] = ["a", "b", "c"].map(|n| config.join(n));
        let pictures = Some(PathBuf::from(r"C:\Pictures"));
        let one = |f: Option<PathBuf>| SavedTabs { folders: f.into_iter().collect(), active: 0 };
        let _ = fs::remove_dir_all(&config);
        let fresh = start_tabs(&config, pictures.clone());
        [&a, &b, &c].iter().for_each(|d| fs::create_dir_all(d).unwrap());
        fs::write(config.join("last-folder.txt"), c.as_os_str().as_encoded_bytes()).unwrap();
        let upgraded = start_tabs(&config, pictures.clone());
        save_tabs(&config, &SavedTabs { folders: vec![a.clone(), b.clone(), c.clone()], active: 1 }).unwrap();
        let all = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&b).unwrap(); // the one in front: the next one left takes its place
        let front_gone = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&c).unwrap();
        let last_gone = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&a).unwrap();
        let all_gone = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&config).unwrap();
        assert_eq!(fresh, one(pictures.clone()));
        assert_eq!(upgraded, one(Some(c.clone())));
        assert_eq!(all, SavedTabs { folders: vec![a.clone(), b, c.clone()], active: 1 });
        assert_eq!(front_gone, SavedTabs { folders: vec![a.clone(), c], active: 1 });
        assert_eq!(last_gone, one(Some(a)));
        assert_eq!(all_gone, one(pictures));
    }

    /// The target is replaced whole and no temp file stays behind.
    #[test]
    fn atomic_writes_replace_and_leave_nothing() {
        let dir = std::env::temp_dir().join(format!("index-atomic-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.xmp");
        fs::write(&file, "old").unwrap();
        write_atomic(&file, b"new").unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let count = fs::read_dir(&dir).unwrap().count();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((text.as_str(), count), ("new", 1));
    }

    /// A placeholder that gets downloaded (only its online-only flag changes) shows its preview in the next listing.
    #[test]
    fn a_download_shows_in_the_next_listing() {
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let dir = std::env::temp_dir().join(format!("index-dl-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let jpg = dir.join("photo.jpg");
        fs::write(&jpg, b"not really a jpeg").unwrap();
        let wide = crate::win::wide(&jpg);
        let cache = MetaCache::default();
        // SAFETY: `wide` is a NUL-terminated path that outlives the call.
        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_OFFLINE) }; // stands in for a cloud placeholder
        let before = list(&dir, &cache).unwrap()[0].preview.is_some();
        // SAFETY: `wide` is a NUL-terminated path that outlives the call.
        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL) }; // "downloaded": same size and date
        let after = list(&dir, &cache).unwrap()[0].preview.is_some();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((before, after), (false, true));
    }

    /// A folder of QSync online-only DNGs must list without opening them: one open downloads the whole file first.
    /// Skipped where the folder isn't on this PC, or where its DNGs aren't all online-only (so a broken check can
    /// never make this test download anything).
    #[test]
    #[ignore = "needs a QSync folder of online-only DNGs (INDEX_TEST_ONLINE)"]
    fn online_only_files_are_listed_without_reading() {
        let dir = crate::test_photos("INDEX_TEST_ONLINE");
        let Ok(entries) = fs::read_dir(&dir) else { return eprintln!("skipped: {} not found", dir.display()) };
        let is_dng = |p: &Path| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dng"));
        let dngs: Vec<_> = entries.flatten().filter(|e| is_dng(&e.path())).collect();
        if dngs.is_empty() || !dngs.iter().all(|e| e.metadata().is_ok_and(|m| online_only(&m))) {
            return eprintln!("skipped: not every DNG there is online-only");
        }
        let start = Instant::now();
        let listing = list(&dir, &MetaCache::default()).unwrap();
        let took = start.elapsed();
        let listed: Vec<_> = listing.iter().filter(|f| is_dng(Path::new(&f.name))).collect();
        eprintln!("{} online-only DNGs listed in {took:?}", listed.len());
        assert_eq!(listed.len(), dngs.len());
        assert!(listed.iter().all(|f| f.online && f.preview.is_none()));
        assert!(took < Duration::from_secs(5), "listing took {took:?}");
    }
}
