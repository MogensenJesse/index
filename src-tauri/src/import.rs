//! Get photos from a memory card, like Bridge's Photo Downloader: find the photos and videos on it, copy each to the
//! place the dialog planned (folders and names are worked out in src/dialogs/importPlan.ts), then optionally convert
//! the raw files to DNG. Nothing on the card is changed.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::{convert, fs};

/// Folder levels searched below the card's DCIM (or a chosen folder): a camera uses one or two.
const DEPTH: usize = 4;

/// The photos and videos under `source`'s DCIM folder (or under `source` without one), each read like a folder's.
pub fn scan(source: &Path, cache: &fs::MetaCache) -> Vec<fs::FileEntry> {
    let dcim = source.join("DCIM");
    let mut dirs = vec![(if dcim.is_dir() { dcim } else { source.to_path_buf() }, 0)];
    let mut found = Vec::new();
    while let Some((dir, depth)) = dirs.pop() {
        if depth < DEPTH {
            dirs.extend(fs::subfolders(&dir).unwrap_or_default().into_iter().map(|d| (PathBuf::from(d.path), depth + 1)));
        }
        found.extend(fs::list(&dir, cache).unwrap_or_default().into_iter().filter(|f| f.media));
    }
    found
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub total: usize,
    pub done: usize,
    pub bytes: u64,
    pub total_bytes: u64,
    /// Raw files being converted to DNG after the copying: (done, total).
    pub converting: Option<(usize, usize)>,
    /// "file name: reason" for each file not copied or not converted.
    pub failed: Vec<String>,
    pub finished: bool,
}

/// Copies each (source, target) in turn, until `cancel` is set; then converts the copied raw files with `dng` (DNG
/// Converter and the compression), per folder. `report` hears after every file.
pub fn run(pairs: &[(PathBuf, PathBuf)], dng: Option<(&Path, convert::Compression)>, cancel: &AtomicBool, report: impl Fn(&Progress)) {
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let mut p = Progress { total: pairs.len(), total_bytes: pairs.iter().map(|(s, _)| size(s)).sum(), ..Progress::default() };
    report(&p);
    let mut raws: Vec<PathBuf> = Vec::new();
    for (source, target) in pairs {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        match copy(source, target) {
            Ok(n) => {
                p.bytes += n;
                if fs::is_raw(target) {
                    raws.push(target.clone());
                }
            }
            Err(e) => p.failed.push(format!("{}: {e}", source.file_name().unwrap_or_default().to_string_lossy())),
        }
        p.done += 1;
        report(&p);
    }
    if let Some((exe, compression)) = dng.filter(|_| !cancel.load(Ordering::SeqCst) && !raws.is_empty()) {
        raws.sort(); // grouped by folder
        let mut converted = 0;
        for group in raws.chunk_by(|a, b| a.parent() == b.parent()) {
            let failed = std::cell::RefCell::new(Vec::new());
            convert::run(exe, group, compression, |c| {
                let mut now = Progress { converting: Some((converted + c.done, raws.len())), ..p.clone() };
                now.failed.extend(c.failed.iter().cloned());
                if c.finished {
                    *failed.borrow_mut() = c.failed.clone();
                }
                report(&now);
            });
            p.failed.extend(failed.into_inner());
            p.converting = Some((converted + group.len(), raws.len()));
            converted += group.len();
        }
    }
    p.finished = true;
    report(&p);
}

/// One file to its new place, under a hidden name until it's whole, so a cancelled or failed copy leaves nothing
/// behind under the real name. Never over an existing file; the copy keeps the file's modified time.
fn copy(source: &Path, target: &Path) -> io::Result<u64> {
    let taken = || io::Error::new(io::ErrorKind::AlreadyExists, format!("{} already exists", target.display()));
    if target.exists() {
        return Err(taken());
    }
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no folder or name"));
    };
    std::fs::create_dir_all(dir)?;
    let part = dir.join(format!(".{}.importing", name.to_string_lossy()));
    let finish = || -> io::Result<u64> {
        let n = std::fs::copy(source, &part)?;
        if n != std::fs::metadata(source)?.len() {
            return Err(io::Error::other("the copy came out short"));
        }
        // ponytail: checked, then moved: another program writing the same name in between would be replaced.
        if target.exists() {
            return Err(taken());
        }
        std::fs::rename(&part, target)?;
        Ok(n)
    };
    finish().inspect_err(|_| drop(std::fs::remove_file(&part)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copies into new folders, keeps the modified time, never overwrites, and stops when cancelled.
    #[test]
    fn copies_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("index-import-{}", std::process::id()));
        let card = dir.join("card");
        std::fs::create_dir_all(&card).unwrap();
        for (name, text) in [("a.jpg", "a"), ("b.jpg", "b"), ("c.jpg", "c")] {
            std::fs::write(card.join(name), text).unwrap();
        }
        let to = dir.join("photos");
        std::fs::create_dir_all(to.join("2026 08 x")).unwrap();
        std::fs::write(to.join("2026 08 x").join("b1.jpg"), "old").unwrap();
        let pairs: Vec<(PathBuf, PathBuf)> = [("a.jpg", "2026 08 x/a1.jpg"), ("b.jpg", "2026 08 x/b1.jpg"), ("c.jpg", "2026 09 y/_RAW/c1.jpg")]
            .iter()
            .map(|(s, t)| (card.join(s), to.join(t)))
            .collect();
        let last = std::sync::Mutex::new(Progress::default());
        run(&pairs, None, &AtomicBool::new(false), |p| *last.lock().unwrap() = p.clone());
        let p = last.into_inner().unwrap();
        let read = |p: &str| std::fs::read_to_string(to.join(p)).unwrap();
        let (a, b, c) = (read("2026 08 x/a1.jpg"), read("2026 08 x/b1.jpg"), read("2026 09 y/_RAW/c1.jpg"));
        let kept_time = std::fs::metadata(to.join("2026 08 x/a1.jpg")).unwrap().modified().unwrap()
            == std::fs::metadata(card.join("a.jpg")).unwrap().modified().unwrap();
        let leftovers = std::fs::read_dir(to.join("2026 08 x")).unwrap().count();
        let cancelled = Progress { ..Progress::default() };
        let stopped = std::sync::Mutex::new(cancelled);
        run(&pairs[..1], None, &AtomicBool::new(true), |p| *stopped.lock().unwrap() = p.clone());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((a.as_str(), b.as_str(), c.as_str()), ("a", "old", "c"), "b1 was there already");
        assert_eq!((p.done, p.bytes, p.failed.len(), p.finished), (3, 2, 1, true));
        assert!(kept_time, "the copy keeps the modified time");
        assert_eq!(leftovers, 2, "no half-copied file left");
        assert_eq!(stopped.into_inner().unwrap().done, 0, "cancelled before the first file");
    }
}
