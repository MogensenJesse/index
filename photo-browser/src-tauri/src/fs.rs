//! The real filesystem: drives, folders and the files in a folder, with what each photo says about itself.
use std::collections::HashMap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::{convert, dng, xmp};

const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4; // FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM
/// Cloud placeholders (QSync, OneDrive, ...): the content lives elsewhere, and reading even one byte makes the sync
/// client download the whole file first. FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN | OFFLINE.
const ONLINE_ONLY: u32 = 0x40_0000 | 0x4_0000 | 0x1000;

pub fn online_only(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & ONLINE_ONLY != 0
}
const MEDIA_EXT: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "heif", "tif", "tiff", "psd", "psb", "dng", "nef", "nrw",
    "cr2", "cr3", "crw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "x3f", "3fr", "iiq", "mp4", "mov",
];
/// Sidecars belong to their photo and are never listed: Camera Raw's settings (.xmp) and AI data (.acr).
const SIDECAR_EXT: &[&str] = &["xmp", "acr"];

pub fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Drive roots like `C:\`. GetLogicalDrives never touches the drives, so a disconnected network drive can't hang it.
pub fn drives() -> Vec<String> {
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| format!("{}:\\", (b'A' + i) as char)).collect()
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
    let mut out: Vec<Folder> = fs::read_dir(path)?
        .flatten()
        .filter(is_visible_dir)
        .map(|e| Folder {
            name: e.file_name().to_string_lossy().into_owned(),
            path: e.path().to_string_lossy().into_owned(),
            // Stops at the first subfolder; a folder that can't be read just shows no chevron.
            has_children: fs::read_dir(e.path()).is_ok_and(|mut d| d.any(|c| c.as_ref().is_ok_and(is_visible_dir))),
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

#[derive(Clone, Copy, Serialize)]
pub struct Render {
    /// Versions the image URL: a DNG's render time (Camera Raw rewrites it), else the file's modified time.
    pub date: u64,
    /// Larger than 2048 px, so the loupe can zoom to 100 %.
    pub full: bool,
}

/// What the grid, the filters and the Metadata panel know about a photo, all read from the photo and its sidecar.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub rating: i64,
    pub label: Option<String>,
    /// EXIF orientation (1, 3, 6, 8); previews are stored unrotated.
    pub rotation: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    #[serde(flatten)]
    pub exif: dng::Exif,
}

impl Default for Meta {
    fn default() -> Self {
        Meta { rating: 0, label: None, rotation: 1, width: None, height: None, exif: dng::Exif::default() }
    }
}

/// What was read per file, with the (modified, size, sidecar modified, online-only) it was read at: the folder
/// reloads every time a file in it changes, and this keeps that from re-reading every photo. A download changes only
/// the online-only flag, so it's part of the key.
// ponytail: grows by one entry per photo seen this session; fine for browsing, bound it if memory ever shows up.
pub type MetaCache = Mutex<HashMap<PathBuf, ((u64, u64, u64, bool), Meta, Option<Render>)>>;

pub fn list(path: &Path, cache: &MetaCache) -> std::io::Result<Vec<FileEntry>> {
    let entries: Vec<(fs::DirEntry, fs::Metadata)> = fs::read_dir(path)?
        .flatten()
        .filter_map(|e| e.metadata().ok().map(|m| (e, m)))
        .filter(|(_, m)| m.is_file() && m.file_attributes() & HIDDEN_OR_SYSTEM == 0)
        .collect();
    // Sidecars by lower-case stem: (modified, online-only). A raw file's rating and label live in its sidecar.
    let sidecars: HashMap<String, (u64, bool)> = entries
        .iter()
        .filter_map(|(e, m)| {
            let lower = e.file_name().to_string_lossy().to_lowercase();
            let stem = lower.strip_suffix(".xmp")?.to_string();
            Some((stem, (m.modified().map(unix).unwrap_or(0), online_only(m))))
        })
        .collect();
    let mut files = Vec::new();
    for (entry, meta) in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        // Dot-files are tools' data (stacks, temp files).
        if SIDECAR_EXT.contains(&ext) || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let modified = meta.modified().map(unix).unwrap_or(0);
        let online = online_only(&meta);
        let raw = convert::is_raw(&path);
        let stem = lower.rsplit_once('.').map_or(lower.as_str(), |(s, _)| s);
        // A sidecar on this PC counts even when its raw file is online-only.
        let sidecar = sidecars.get(stem).filter(|&&(_, off)| raw && !off).map(|&(t, _)| t);
        let stamp = (modified, meta.len(), sidecar.unwrap_or(0), online);
        let known = cache.lock().unwrap().get(&path).filter(|c| c.0 == stamp).map(|c| (c.1.clone(), c.2));
        let (m, preview) = known.unwrap_or_else(|| {
            let read = read(&path, ext, raw, online, modified, sidecar.map(|_| path.with_extension("xmp")));
            cache.lock().unwrap().insert(path.clone(), (stamp, read.0.clone(), read.1));
            read
        });
        files.push(FileEntry {
            name,
            path: path.to_string_lossy().into_owned(),
            bytes: meta.len(),
            modified,
            raw,
            media: MEDIA_EXT.contains(&ext),
            online,
            preview,
            meta: m,
        });
    }
    Ok(files)
}

/// Reads a photo's metadata and finds its preview. Never opens an online-only file: that would download it.
fn read(path: &Path, ext: &str, raw: bool, online: bool, modified: u64, sidecar: Option<PathBuf>) -> (Meta, Option<Render>) {
    let mut m = Meta::default();
    let mut preview = None;
    if !online && (ext == "dng" || raw) {
        // A DNG keeps its XMP inside; a raw file's is the sidecar, read below.
        if let Ok(i) = dng::info(path, ext == "dng") {
            // Pixel size only from a full-size preview; a medium one would understate it.
            let full = i.previews.last().filter(|p| p.width.max(p.height) > 2048);
            (m.width, m.height) = (full.map(|p| p.width as i64), full.map(|p| p.height as i64));
            m.rotation = i.orientation as i64;
            (m.rating, m.label) = (i.rating.unwrap_or(0), i.label);
            let date = if ext == "dng" { i.rendered.unwrap_or(modified) } else { modified };
            preview = i.previews.last().map(|_| Render { date, full: full.is_some() });
            m.exif = i.exif;
        }
    } else if !online && matches!(ext, "jpg" | "jpeg") {
        if let Ok((exif, orientation, size)) = dng::jpeg_file_info(path) {
            (m.exif, m.rotation) = (exif, orientation as i64);
            (m.width, m.height) = (size.map(|s| s.0 as i64), size.map(|s| s.1 as i64));
        }
        preview = Some(Render { date: modified, full: m.width.max(m.height).is_some_and(|e| e > 2048) });
    } else if !online && matches!(ext, "png" | "gif" | "webp" | "avif") {
        preview = Some(Render { date: modified, full: true });
    }
    if !online && matches!(ext, "jpg" | "jpeg" | "tif" | "tiff") {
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

/// A file the double-click opens in Camera Raw via Photoshop, rather than in its default app.
pub fn opens_in_camera_raw(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    MEDIA_EXT.contains(&ext.as_str()) && !matches!(ext.as_str(), "mp4" | "mov")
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

    /// Folders know whether they have subfolders; the listing shows every file except sidecars (.xmp, .acr) and
    /// dot-files.
    #[test]
    fn folders_and_all_files() {
        let dir = std::env::temp_dir().join(format!("index-fs-{}", std::process::id()));
        fs::create_dir_all(dir.join(r"a\inner")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        fs::create_dir_all(dir.join(".tool")).unwrap();
        for f in ["report.pdf", "photo.jpg", "photo.xmp", "photo.acr", ".stacks.json"] {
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
    }

    /// A folder of QSync online-only DNGs must list without opening them: one open downloads the whole file first.
    /// Skipped where the folder isn't on this PC, or where its DNGs aren't all online-only (so a broken check can
    /// never make this test download anything).
    #[test]
    fn a_download_shows_in_the_next_listing() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let dir = std::env::temp_dir().join(format!("index-dl-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let jpg = dir.join("photo.jpg");
        fs::write(&jpg, b"not really a jpeg").unwrap();
        let wide: Vec<u16> = jpg.as_os_str().encode_wide().chain([0]).collect();
        let cache = MetaCache::default();
        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_OFFLINE) }; // stands in for a cloud placeholder
        let before = list(&dir, &cache).unwrap()[0].preview.is_some();
        unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL) }; // "downloaded": same size and date
        let after = list(&dir, &cache).unwrap()[0].preview.is_some();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((before, after), (false, true));
    }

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
