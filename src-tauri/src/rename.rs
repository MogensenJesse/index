//! Batch rename by name stem: every file sharing a stem (NEF + .xmp + JPEG) moves to the new stem together.
//! Two phases via temporary names, so swaps work; never overwrites; on a failure, what was renamed is put back.
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::stacks;

/// Why a name can't be a Windows file name, if it can't.
pub(crate) fn invalid(stem: &str) -> Option<String> {
    const RESERVED: &[&str] = &["con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
        "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9"];
    if stem.trim().is_empty() {
        Some("an empty name".into())
    } else if let Some(c) = stem.chars().find(|c| r#"\/:*?"<>|"#.contains(*c) || c.is_control()) {
        Some(format!("a name with \"{c}\" in it"))
    } else if stem.ends_with(['.', ' ']) || stem.starts_with(' ') {
        Some(format!("\"{stem}\" starts with a space or ends with a dot or space"))
    } else if RESERVED.contains(&stem.to_lowercase().as_str()) {
        Some(format!("\"{stem}\", which Windows reserves"))
    } else {
        None
    }
}

fn stem_of(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Renames each `(old stem, new stem)` in `folder`, with every file of that stem, then updates the stacks file.
pub fn run(folder: &Path, pairs: &[(String, String)]) -> Result<(), String> {
    if let Some(why) = pairs.iter().find_map(|(_, new)| invalid(new)) {
        return Err(format!("Can't rename to {why}"));
    }
    let names: Vec<String> = fs::read_dir(folder)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (old, new) in pairs.iter().filter(|(o, n)| o != n) {
        for name in names.iter().filter(|n| stem_of(n).eq_ignore_ascii_case(old)) {
            let ext = name.strip_prefix(stem_of(name)).unwrap_or(""); // ".NEF", keeping its case
            moves.push((folder.join(name), folder.join(format!("{new}{ext}"))));
        }
    }
    if moves.is_empty() {
        return Ok(());
    }
    // Clashes: two files to one name, or onto a file that isn't itself being renamed away.
    let leaving: HashSet<String> = moves.iter().map(|(f, _)| f.to_string_lossy().to_lowercase()).collect();
    let mut taken = HashSet::new();
    for (_, to) in &moves {
        let key = to.to_string_lossy().to_lowercase();
        if !taken.insert(key.clone()) {
            return Err(format!("two files would both be named {}", to.file_name().unwrap_or_default().to_string_lossy()));
        }
        if to.exists() && !leaving.contains(&key) {
            return Err(format!("{} already exists", to.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    let tmp: Vec<PathBuf> = (0..moves.len()).map(|i| folder.join(format!(".index-rename-{}-{i}", std::process::id()))).collect();
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new(); // (from, to) completed, undone in reverse on failure
    let steps = moves.iter().zip(&tmp).map(|((from, _), t)| (from, t)).chain(moves.iter().zip(&tmp).map(|((_, to), t)| (t, to)));
    for (from, to) in steps {
        if let Err(e) = fs::rename(from, to) {
            let stuck: Vec<String> =
                done.iter().rev().filter(|(f, t)| fs::rename(t, f).is_err()).map(|(f, _)| f.display().to_string()).collect();
            let what = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
            return Err(if stuck.is_empty() {
                format!("renaming {what} failed ({e}); nothing was renamed")
            } else {
                format!("renaming {what} failed ({e}), and these couldn't be put back: {}", stuck.join(", "))
            });
        }
        done.push((from.clone(), to.clone()));
    }
    stacks::remap(folder, pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("index-rename-{}-{}", std::process::id(), files.len()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for f in files {
            fs::write(dir.join(f), f.as_bytes()).unwrap(); // content = original name
        }
        dir
    }
    fn content(dir: &Path, name: &str) -> String {
        fs::read_to_string(dir.join(name)).unwrap_or_default()
    }

    #[test]
    fn swaps_move_sidecars_and_clashes_change_nothing() {
        let dir = folder(&["A.NEF", "A.xmp", "B.NEF", "B.JPG", "keep.NEF"]);
        run(&dir, &[("A".into(), "B".into()), ("B".into(), "A".into())]).unwrap();
        let swapped = (content(&dir, "B.NEF"), content(&dir, "B.xmp"), content(&dir, "A.NEF"), content(&dir, "A.JPG"));
        let clash = run(&dir, &[("A".into(), "keep".into())]);
        let bad = run(&dir, &[("A".into(), "a:b".into())]);
        let untouched = content(&dir, "A.NEF");
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(swapped, ("A.NEF".into(), "A.xmp".into(), "B.NEF".into(), "B.JPG".into()));
        assert!(clash.is_err() && bad.is_err(), "{clash:?} {bad:?}");
        assert_eq!(untouched, "B.NEF", "a refused rename changes nothing");
    }

    #[test]
    fn a_failure_halfway_puts_everything_back() {
        let dir = folder(&["A.NEF", "B.NEF"]);
        // An open handle without delete sharing makes Windows refuse to rename B.
        use std::os::windows::fs::OpenOptionsExt;
        let lock = fs::OpenOptions::new().read(true).share_mode(1).open(dir.join("B.NEF")).unwrap();
        let result = run(&dir, &[("A".into(), "X".into()), ("B".into(), "Y".into())]);
        drop(lock);
        let after = (content(&dir, "A.NEF"), content(&dir, "B.NEF"), dir.join("X.NEF").exists());
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.is_err());
        assert_eq!(after, ("A.NEF".into(), "B.NEF".into(), false));
    }
}
