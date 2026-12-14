//! The real filesystem: drives, folders and the files in a folder, with what each photo says about itself.
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use crate::dates::unix;
use crate::{jpeg, tiff, xmp};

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
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => unsafe { GetDriveTypeW(crate::win::wide(format!("{}:\\", d as char)).as_ptr()) == 4 },
        _ => false,
    }
}

/// Raw formats Adobe DNG Converter turns into DNG.
pub(crate) const RAW_EXT: &[&str] = &["nef", "nrw", "cr2", "cr3", "crw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "x3f", "3fr", "iiq"];
/// Photos and videos besides raw files; anything else shows as an icon and never downloads.
const MEDIA_EXT: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "heif", "tif", "tiff", "psd", "psb", "dng", "mp4", "mov"];
const VIDEO_EXT: &[&str] = &["mp4", "mov"];
/// Sidecars belong to their photo and are never listed: Camera Raw's settings (.xmp), AI data (.acr), and the
/// settings My Style replaced (.xmp.bak).
const SIDECAR_EXT: &[&str] = &["xmp", "acr"];

/// The extension in lower case, "" when there is none.
pub fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_raw(path: &Path) -> bool {
    RAW_EXT.contains(&ext(path).as_str())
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

/// As write_atomic, for a writer that saves to a path itself (libvips): `save` writes the hidden file.
pub fn save_atomic(path: &Path, save: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}-{}.index-tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    save(&tmp).and_then(|()| fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Where Index remembers the folder on screen between runs (a file, so the installed app and the dev build agree).
fn last_folder_file(config: &Path) -> PathBuf {
    config.join("last-folder.txt")
}

pub fn remember_folder(config: &Path, folder: &Path) {
    let _ = fs::create_dir_all(config).and_then(|_| fs::write(last_folder_file(config), folder.as_os_str().as_encoded_bytes()));
}

/// The folder to start in: the last one opened while it still exists, else `fallback` (the user's Pictures).
pub fn start_folder(config: &Path, fallback: Option<PathBuf>) -> Option<PathBuf> {
    fs::read_to_string(last_folder_file(config)).ok().map(PathBuf::from).filter(|p| p.is_dir()).or(fallback)
}

#[derive(Serialize)]
pub struct Drive {
    pub path: String,
    /// fixed, removable, network or cd: the folder tree's icon.
    pub kind: &'static str,
}

/// Drive roots like `C:\` and their kind. GetLogicalDrives and GetDriveTypeW never read the drives, so a disconnected
/// network drive can't hang them.
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let path = format!("{}:\\", (b'A' + i) as char);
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

#[derive(Serialize)]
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
    /// Only a placeholder on this PC (e.g. QSync online-only): the app never reads it, so nothing downloads.
    pub online: bool,
    /// The preview Index can show, if any (none for online-only files and types it can't preview).
    pub preview: Option<Render>,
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
    #[serde(flatten)]
    pub exif: tiff::Exif,
}

impl Default for Meta {
    fn default() -> Self {
        Meta { rating: 0, label: None, rotation: 1, width: None, height: None, exif: tiff::Exif::default() }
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

pub fn list(path: &Path, cache: &MetaCache) -> std::io::Result<Vec<FileEntry>> {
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
    let mut files = Vec::new();
    let mut todo = Vec::new(); // (index in files, stamp, extension, sidecar) of files the cache doesn't know
    for (entry, meta) in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        // Dot-files are tools' data (stacks, temp files).
        if SIDECAR_EXT.contains(&ext) || lower.ends_with(".xmp.bak") || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let modified = meta.modified().map(unix).unwrap_or(0);
        let online = online_only(&meta);
        let raw = RAW_EXT.contains(&ext);
        let stem = lower.rsplit_once('.').map_or(lower.as_str(), |(s, _)| s);
        // A sidecar on this PC counts even when its raw file is online-only.
        let sidecar = sidecars.get(stem).filter(|&&(.., off)| raw && !off).map(|&(t, len, _)| (t, len));
        let stamp = (meta.last_write_time(), meta.len(), sidecar, online);
        let known = cache.files.lock().unwrap().get(&path).filter(|c| c.0 == stamp).map(|c| (c.1.clone(), c.2));
        if known.is_none() {
            todo.push((files.len(), stamp, ext.to_string(), sidecar.is_some()));
        }
        let (m, preview) = known.unwrap_or_default();
        files.push(FileEntry {
            name,
            path: path.to_string_lossy().into_owned(),
            bytes: meta.len(),
            modified,
            raw,
            media: raw || MEDIA_EXT.contains(&ext),
            online,
            preview,
            meta: m,
        });
    }
    // New files are read several at once: each takes a few small reads, which wait on the disk (or the network)
    // far longer than they take to parse.
    let next = AtomicUsize::new(0);
    let read: Vec<_> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..todo.len().min(READERS))
            .map(|_| {
                s.spawn(|| {
                    let mut done = Vec::new();
                    while let Some(&(i, stamp, ref ext, sidecar)) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (f, path) = (&files[i], Path::new(&files[i].path));
                        done.push((i, stamp, read(path, ext, f.raw, f.online, f.modified, sidecar.then(|| path.with_extension("xmp")))));
                    }
                    done
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    if !read.is_empty() {
        let mut known = cache.files.lock().unwrap();
        for (i, stamp, (m, preview)) in read {
            known.insert(PathBuf::from(&files[i].path), (stamp, m.clone(), preview));
            (files[i].meta, files[i].preview) = (m, preview);
        }
        drop(known);
        cache.save(path, &files);
    }
    Ok(files)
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
            (m.rating, m.label) = (i.rating, i.label);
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
            (m.rating, m.label) = xmp::rating_label(&x);
        }
        preview = Some(Render { date: modified, full: m.width.max(m.height).is_some_and(|e| e > 2048) });
    } else if !online && matches!(ext, "png" | "gif" | "webp" | "avif") {
        preview = Some(Render { date: modified, full: true });
    }
    if !online && matches!(ext, "tif" | "tiff") {
        if let Some(x) = xmp::read(path).ok().flatten() {
            (m.rating, m.label) = xmp::rating_label(&x);
        }
    }
    if let Some(x) = sidecar.and_then(|s| fs::read_to_string(s).ok()) {
        (m.rating, m.label) = xmp::rating_label(&x);
    }
    (m, preview)
}

/// Names, sizes and modified times of a folder's entries in one number: it changes when a file is added, removed or
/// rewritten. Read from the directory listing alone, so online-only files are never opened.
pub fn signature(folder: &Path) -> u64 {
    use std::hash::{BuildHasher, RandomState};
    static SEED: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
    let seed = SEED.get_or_init(RandomState::new);
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    // Summed, so the order the file system lists them in doesn't matter.
    entries.flatten().fold(0u64, |sum, e| {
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
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(first, again);
        assert_ne!(first, rewritten);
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

    /// Index starts in the folder it showed last, or in the fallback (Pictures) once that folder is gone.
    #[test]
    fn starts_in_the_last_folder_while_it_exists() {
        let config = std::env::temp_dir().join(format!("index-start-{}", std::process::id()));
        let last = config.join("photos");
        let pictures = Some(PathBuf::from(r"C:\Pictures"));
        let _ = fs::remove_dir_all(&config);
        let fresh = start_folder(&config, pictures.clone());
        fs::create_dir_all(&last).unwrap();
        remember_folder(&config, &last);
        let remembered = start_folder(&config, pictures.clone());
        fs::remove_dir_all(&last).unwrap();
        let gone = start_folder(&config, pictures.clone());
        fs::remove_dir_all(&config).unwrap();
        assert_eq!((fresh, remembered, gone), (pictures.clone(), Some(last), pictures));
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
        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_OFFLINE) }; // stands in for a cloud placeholder
        let before = list(&dir, &cache).unwrap()[0].preview.is_some();
        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL) }; // "downloaded": same size and date
        let after = list(&dir, &cache).unwrap()[0].preview.is_some();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((before, after), (false, true));
    }

    /// A folder of QSync online-only DNGs must list without opening them: one open downloads the whole file first.
    /// Skipped where the folder isn't on this PC, or where its DNGs aren't all online-only (so a broken check can
    /// never make this test download anything).
    #[test]
    fn online_only_files_are_listed_without_reading() {
        let dir = Path::new(&std::env::var("USERPROFILE").unwrap()).join(r"Pictures\test\online");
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
