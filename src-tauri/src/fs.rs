//! The real filesystem: drives, folders, file types, safe writes and the open tabs. A folder's files, with what each
//! photo says about itself, are listing.rs's.
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

pub(crate) const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4; // FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM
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

/// The drive or share a path is on answers, so what isn't there is really gone.
pub fn reachable(path: &Path) -> bool {
    path.ancestors().last().is_some_and(Path::exists)
}

/// Why a folder didn't open, in words.
pub fn why_not_open(folder: &Path, e: &io::Error) -> String {
    let root = folder.ancestors().last().unwrap_or(folder).display();
    match e.kind() {
        _ if !reachable(folder) => format!("Can't reach {root} right now. Is the drive or network connected?"),
        io::ErrorKind::NotFound => format!("{} isn't there anymore: it was moved, renamed or deleted.", name(folder)),
        io::ErrorKind::PermissionDenied => format!("Windows doesn't let you open {}.", name(folder)),
        _ => format!("{} didn't open: {e}", name(folder)),
    }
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
pub(crate) const MEDIA_EXT: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "avif", "heic", "heif", "tif", "tiff", "psd", "psb", "dng", "mp4", "mov"];
pub(crate) const VIDEO_EXT: &[&str] = &["mp4", "mov"];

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

/// Where My Style kept the settings it replaced before History did (up to v0.5): `photo.xmp.bak` beside a raw file,
/// `photo.dng.xmp.bak` for a DNG. Those left still go where their photo goes.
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

/// write_atomic for what can't be made again (a photo, its sidecar, Index's files in a folder): on disk before it
/// replaces the old one, so a power cut can't leave an empty file. The preview cache skips this: it's remade.
pub fn write_durable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    save_atomic(path, |tmp| {
        let mut f = fs::File::create(tmp)?;
        io::Write::write_all(&mut f, bytes)?;
        f.sync_all()
    })
}

/// write_durable for one of Index's hidden files in a folder (stacks, filters, labels). Windows refuses to replace a
/// hidden file, so it's unhidden first and hidden again after.
pub fn write_hidden(path: &Path, bytes: &[u8]) -> io::Result<()> {
    crate::win::set_hidden(path, false);
    write_durable(path, bytes)?;
    crate::win::set_hidden(path, true);
    Ok(())
}

/// One of Index's hidden JSON files in a folder (stacks, filters, labels); None when the folder has none.
pub fn load_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| format!("{} is damaged: {e}", name(path))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Saves one of those hidden, or (None: nothing to keep) removes it.
pub fn save_json<T: Serialize>(path: &Path, value: Option<&T>) -> io::Result<()> {
    match value {
        Some(v) => write_hidden(path, &serde_json::to_vec_pretty(v)?),
        None => match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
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

/// The tabs to start with: last run's without those whose folder was deleted since (one on a drive that's off or
/// unplugged stays), with the one in front still in front (else the next one left). With none: `fallback` (the user's Pictures).
pub fn start_tabs(config: &Path, fallback: Option<PathBuf>) -> SavedTabs {
    let saved: SavedTabs = fs::read(config.join("tabs.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // Side by side: a folder on a sleeping NAS takes seconds to answer.
    let there: Vec<bool> = std::thread::scope(|s| {
        let asked: Vec<_> = saved.folders.iter().map(|f| s.spawn(move || !reachable(f) || f.is_dir())).collect();
        asked.into_iter().map(|h| h.join().unwrap_or(false)).collect()
    });
    let folders: Vec<PathBuf> = saved.folders.iter().zip(&there).filter(|(_, t)| **t).map(|(f, _)| f.clone()).collect();
    if folders.is_empty() {
        return SavedTabs { folders: fallback.into_iter().collect(), active: 0 };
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let files = crate::listing::list(&dir, &crate::listing::MetaCache::default()).unwrap();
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

    #[test]
    fn network_paths() {
        assert!(on_network(Path::new(r"\\nas\home\Photos")) && on_network(Path::new(r"\\?\UNC\nas\home")));
        assert!(!on_network(&std::env::temp_dir()) && !on_network(Path::new("relative")));
    }

    /// Index starts with last run's tabs whose folders are still there, else in the fallback (Pictures).
    #[test]
    fn starts_with_the_tabs_still_there() {
        let config = std::env::temp_dir().join(format!("index-start-{}", std::process::id()));
        let [a, b, c] = ["a", "b", "c"].map(|n| config.join(n));
        let pictures = Some(PathBuf::from(r"C:\Pictures"));
        let one = |f: Option<PathBuf>| SavedTabs { folders: f.into_iter().collect(), active: 0 };
        let _ = fs::remove_dir_all(&config);
        let fresh = start_tabs(&config, pictures.clone());
        [&a, &b, &c].iter().for_each(|d| fs::create_dir_all(d).unwrap());
        save_tabs(&config, &SavedTabs { folders: vec![a.clone(), b.clone(), c.clone()], active: 1 }).unwrap();
        let all = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&b).unwrap(); // the one in front: the next one left takes its place
        let front_gone = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&c).unwrap();
        let last_gone = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&a).unwrap();
        let all_gone = start_tabs(&config, pictures.clone());
        let off = PathBuf::from(r"\\no.such.server.invalid\share\Photos");
        save_tabs(&config, &SavedTabs { folders: vec![a.clone(), off.clone()], active: 1 }).unwrap();
        let unreachable = start_tabs(&config, pictures.clone());
        fs::remove_dir_all(&config).unwrap();
        assert_eq!(unreachable, one(Some(off.clone())), "a share that's off keeps its tab; a deleted folder doesn't");
        let gone = io::Error::from(io::ErrorKind::NotFound);
        assert!(why_not_open(&off, &gone).starts_with("Can't reach") && why_not_open(&a, &gone).starts_with("a isn't there"));
        assert_eq!(fresh, one(pictures.clone()));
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
}
