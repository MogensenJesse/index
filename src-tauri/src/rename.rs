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

/// The rest of `name` after the photo name `stem`, kept as written (".NEF"), when the file is that photo's: stem.ext,
/// or the settings My Style once replaced (see fs::xmp_backup: stem.xmp.bak, stem.dng.xmp.bak).
fn ext_of<'a>(name: &'a str, stem: &str) -> Option<&'a str> {
    let (head, rest) = (name.get(..stem.len())?, name.get(stem.len()..)?);
    let lower = rest.to_ascii_lowercase();
    let ours = rest.is_empty() || rest.rfind('.') == Some(0) || lower == ".xmp.bak" || lower == ".dng.xmp.bak";
    (head.eq_ignore_ascii_case(stem) && ours).then_some(rest)
}

/// The (old, new) renames that can go ahead in `folder`; those whose new name another photo has, and the old names no
/// file has anymore. Undo asks: it puts back what it can.
#[allow(clippy::type_complexity)]
pub fn possible(folder: &Path, pairs: Vec<(String, String)>) -> (Vec<(String, String)>, Vec<(String, String)>, Vec<String>) {
    let names: Vec<String> = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let there = |stem: &str| names.iter().any(|n| ext_of(n, stem).is_some());
    let (mut left, gone): (Vec<_>, Vec<_>) = pairs.into_iter().partition(|(old, _)| there(old));
    let mut taken = Vec::new();
    // One that stays keeps its name from another, which then stays too: until none is added.
    loop {
        let leaving: HashSet<String> = left.iter().map(|(old, _)| old.to_lowercase()).collect();
        let (free, stay): (Vec<_>, Vec<_>) = left.into_iter().partition(|(_, new)| leaving.contains(&new.to_lowercase()) || !there(new));
        left = free;
        if stay.is_empty() {
            return (left, taken, gone.into_iter().map(|(old, _)| old).collect());
        }
        taken.extend(stay);
    }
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
        for (name, ext) in names.iter().filter_map(|n| Some((n, ext_of(n, old)?))) {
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
    let _ = crate::labels::renamed(&moves); // the files are renamed whatever this says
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

    /// A photo's backup of replaced settings goes with it, raw or DNG; a longer name that starts the same stays.
    #[test]
    fn backups_go_with_their_photo() {
        let dir = folder(&["A.NEF", "A.xmp", "A.xmp.bak", "D.dng", "D.dng.xmp.bak", "A.b.jpg"]);
        run(&dir, &[("A".into(), "X".into()), ("D".into(), "E".into())]).unwrap();
        let after = ["X.NEF", "X.xmp", "X.xmp.bak", "E.dng", "E.dng.xmp.bak", "A.b.jpg"].map(|n| content(&dir, n));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(after, ["A.NEF", "A.xmp", "A.xmp.bak", "D.dng", "D.dng.xmp.bak", "A.b.jpg"]);
    }

    /// Undoing A→B, B→C, D→E when someone made a new "A" and E is gone: only what can go back does.
    #[test]
    fn what_can_be_renamed_back() {
        let dir = folder(&["B.NEF", "C.NEF", "A.jpg", "x.1", "x.2", "x.3", "x.4"]);
        let back = [("B", "A"), ("C", "B"), ("E", "D")].map(|(o, n)| (o.to_string(), n.to_string()));
        let (free, taken, gone) = possible(&dir, back.to_vec());
        fs::remove_dir_all(&dir).unwrap();
        assert!(free.is_empty(), "C can't take B's name while B stays: {free:?}");
        assert_eq!((taken.len(), gone), (2, vec!["E".to_string()]));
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
