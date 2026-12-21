//! Ratings and labels (any XMP) for the files Index can't write XMP into (videos, PNG, PSD, PDF, anything): kept per
//! folder in a hidden `.index-labels.json`, by file name, so every file type can be rated and labelled. Only Index
//! reads it. Index's own renames, moves and copies take a file's entry along; Explorer's don't.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub const FILE: &str = ".index-labels.json";

/// One read-modify-write of a folder's file at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// XMP packets by lower-case file name.
type Entries = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    files: Entries,
}

fn key(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// The folder's entries.
pub fn load(folder: &Path) -> Result<Entries, String> {
    Ok(crate::fs::load_json::<Saved>(&folder.join(FILE))?.map_or_else(Entries::new, |s| s.files))
}

/// Saves the entries; none left removes the file.
fn save(folder: &Path, files: Entries) -> Result<(), String> {
    let saved = (!files.is_empty()).then_some(Saved { version: 1, files });
    crate::fs::save_json(&folder.join(FILE), saved.as_ref()).map_err(|e| format!("couldn't save the labels: {e}"))
}

/// The paths by the folder they're in.
fn by_folder(paths: impl IntoIterator<Item = PathBuf>) -> HashMap<PathBuf, Vec<PathBuf>> {
    let mut folders: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for p in paths {
        if let Some(dir) = p.parent() {
            folders.entry(dir.to_path_buf()).or_default().push(p);
        }
    }
    folders
}

/// Changes the entries of each folder the paths are in, one load and save per folder.
fn change(paths: impl IntoIterator<Item = PathBuf>, mut edit: impl FnMut(&Path, &mut Entries)) -> Result<(), String> {
    let _one = LOCK.lock().unwrap();
    for (dir, paths) in by_folder(paths) {
        let mut files = load(&dir)?;
        let before = files.clone();
        paths.iter().for_each(|p| edit(p, &mut files));
        if files != before {
            save(&dir, files)?;
        }
    }
    Ok(())
}

/// The file's XMP, if it has an entry.
pub fn get(path: &Path) -> Result<Option<String>, String> {
    Ok(path.parent().map(load).transpose()?.and_then(|mut f| f.remove(&key(path))))
}

/// Sets the file's XMP, or (None) removes its entry.
pub fn set(path: &Path, xmp: Option<&str>) -> Result<(), String> {
    change([path.to_path_buf()], |p, files| match xmp {
        Some(x) => drop(files.insert(key(p), x.to_string())),
        None => drop(files.remove(&key(p))),
    })
}

/// After a copy or move of `paths` into `dest`: each entry goes along to the file now there, and a moved file's leaves
/// its old folder.
// ponytail: a copy where Windows' clash dialog said Skip still gives the file already there the copied one's entry.
pub fn carry(paths: &[PathBuf], dest: &Path, copy: bool) -> Result<(), String> {
    let mut found = Vec::new();
    for (dir, paths) in by_folder(paths.iter().filter(|p| crate::xmp::in_folder(p)).cloned()) {
        let files = load(&dir)?;
        found.extend(paths.into_iter().filter_map(|p| Some((files.get(&key(&p))?.clone(), p))));
    }
    let arrived: Vec<_> = found.iter().filter_map(|(x, p)| Some((dest.join(p.file_name()?), x))).filter(|(to, _)| to.exists()).collect();
    let xmp: HashMap<String, &String> = arrived.iter().map(|(to, x)| (key(to), *x)).collect();
    change(arrived.iter().map(|(to, _)| to.clone()), |p, files| drop(files.insert(key(p), xmp[&key(p)].clone())))?;
    if !copy {
        forget(found.into_iter().map(|(_, p)| p))?;
    }
    Ok(())
}

/// Drops the entries of those files that are gone (moved away, deleted), so a new file of the same name starts clean.
pub fn forget(paths: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    change(paths.into_iter().filter(|p| !p.exists()), |p, files| drop(files.remove(&key(p))))
}

/// After files were renamed in their folder (`(from, to)`): each entry follows its file.
pub fn renamed(moves: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let to: HashMap<String, String> = moves.iter().map(|(f, t)| (key(f), key(t))).collect();
    let _one = LOCK.lock().unwrap();
    let mut dirs: Vec<&Path> = moves.iter().filter_map(|(f, _)| f.parent()).collect();
    dirs.sort();
    dirs.dedup();
    for dir in dirs {
        let files = load(dir)?;
        // All at once, so a swap (a → b, b → a) moves both; an old entry under a name a file takes goes.
        let moved: Entries = files
            .iter()
            .filter(|(k, _)| to.contains_key(*k) || !to.values().any(|t| t == *k))
            .map(|(k, x)| (to.get(k).cloned().unwrap_or_else(|| k.clone()), x.clone()))
            .collect();
        if moved != files {
            save(dir, moved)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::windows::fs::MetadataExt;

    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("index-labels-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|f| fs::write(dir.join(f), "").unwrap());
        dir
    }

    /// Set, read back by any case of the name, kept hidden, and the file removed with its last entry.
    #[test]
    fn set_get_and_remove() {
        let dir = folder("set", &["clip.MOV"]);
        let clip = dir.join("clip.MOV");
        set(&clip, Some("<x/>")).unwrap();
        assert_eq!(get(&dir.join("CLIP.mov")).unwrap().as_deref(), Some("<x/>"));
        assert!(fs::metadata(dir.join(FILE)).unwrap().file_attributes() & 2 != 0, "hidden");
        set(&clip, None).unwrap();
        assert_eq!(get(&clip).unwrap(), None);
        assert!(!dir.join(FILE).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Renames carry entries (a swap too); a copy keeps the original's, a move takes it along.
    #[test]
    fn follows_renames_copies_and_moves() {
        let dir = folder("carry", &["a.png", "b.png"]);
        let (a, b) = (dir.join("a.png"), dir.join("b.png"));
        set(&a, Some("A")).unwrap();
        set(&b, Some("B")).unwrap();
        fs::rename(&a, dir.join("t")).unwrap();
        fs::rename(&b, &a).unwrap();
        fs::rename(dir.join("t"), &b).unwrap();
        renamed(&[(a.clone(), b.clone()), (b.clone(), a.clone())]).unwrap();
        assert_eq!((get(&a).unwrap().unwrap(), get(&b).unwrap().unwrap()), ("B".into(), "A".into()));

        let dest = folder("carry-dest", &[]);
        fs::copy(&a, dest.join("a.png")).unwrap();
        carry(&[a.clone()], &dest, true).unwrap();
        assert_eq!((get(&a).unwrap().unwrap(), get(&dest.join("a.png")).unwrap().unwrap()), ("B".into(), "B".into()));
        fs::rename(&b, dest.join("b.png")).unwrap();
        carry(&[b.clone()], &dest, false).unwrap();
        assert_eq!((get(&b).unwrap(), get(&dest.join("b.png")).unwrap().unwrap()), (None, "A".into()));
        fs::remove_file(&a).unwrap();
        forget([a.clone(), dest.join("b.png")]).unwrap();
        assert_eq!((get(&a).unwrap(), get(&dest.join("b.png")).unwrap().unwrap()), (None, "A".into()), "only a file that's gone");
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&dest).unwrap();
    }
}
