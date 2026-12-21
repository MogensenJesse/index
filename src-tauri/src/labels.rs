//! Ratings and labels (any XMP) for the files Index can't write XMP into (videos, PNG, PSD, PDF, anything): kept per
//! folder in a hidden `.index-labels.json`, by file name, so every file type can be rated and labelled. Only Index
//! reads it. Index's own renames, moves and copies take a file's entry along; Explorer's don't.
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::ErrorKind;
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

fn load(folder: &Path) -> Result<Entries, String> {
    match fs::read_to_string(folder.join(FILE)) {
        Ok(text) => serde_json::from_str::<Saved>(&text).map(|s| s.files).map_err(|e| format!("{FILE} is damaged: {e}")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Entries::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Saves the entries; none left removes the file.
fn save(folder: &Path, files: Entries) -> Result<(), String> {
    let path = folder.join(FILE);
    let io = |e: std::io::Error| format!("couldn't save the labels: {e}");
    if files.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(io(e)),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string_pretty(&Saved { version: 1, files }).map_err(|e| e.to_string())?;
    crate::fs::write_hidden(&path, text.as_bytes()).map_err(io)
}

/// Changes the entries of each folder the paths are in, one load and save per folder.
fn change(paths: impl IntoIterator<Item = PathBuf>, mut edit: impl FnMut(&Path, &mut Entries)) -> Result<(), String> {
    let _one = LOCK.lock().unwrap();
    let mut folders: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for p in paths {
        if let Some(dir) = p.parent() {
            folders.entry(dir.to_path_buf()).or_default().push(p);
        }
    }
    for (dir, paths) in folders {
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
    for p in paths {
        if let Some(x) = get(p)? {
            found.push((p.clone(), x));
        }
    }
    let arrived: Vec<_> = found.iter().filter_map(|(p, x)| Some((dest.join(p.file_name()?), x))).filter(|(to, _)| to.exists()).collect();
    let xmp: HashMap<String, &String> = arrived.iter().map(|(to, x)| (key(to), *x)).collect();
    change(arrived.iter().map(|(to, _)| to.clone()), |p, files| drop(files.insert(key(p), xmp[&key(p)].clone())))?;
    if !copy {
        change(found.into_iter().map(|(p, _)| p).filter(|p| !p.exists()), |p, files| drop(files.remove(&key(p))))?;
    }
    Ok(())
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
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&dest).unwrap();
    }
}
