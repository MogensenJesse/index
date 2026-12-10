//! Stacks, saved per folder in a hidden `.index-stacks.json`, so they follow the folder to other PCs (QSync).
//! A stack is a list of lower-case name stems: NEF→DNG conversion keeps it, and RAW+JPEG pairs stay together.
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = ".index-stacks.json";
/// The name before the app was called Index: still read, and removed on the next save.
const OLD_FILE: &str = ".photo-browser-stacks.json";

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    version: u32,
    stacks: Vec<Vec<String>>,
}

/// The folder's stacks; none when it has no stacks file.
pub fn load(folder: &Path) -> Result<Vec<Vec<String>>, String> {
    for name in [FILE, OLD_FILE] {
        match fs::read_to_string(folder.join(name)) {
            Ok(text) => return serde_json::from_str::<Saved>(&text).map(|s| s.stacks).map_err(|e| format!("{name} is damaged: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(Vec::new())
}

/// Saves the stacks (stacks of fewer than two drop out); no stacks removes the file.
pub fn save(folder: &Path, stacks: &[Vec<String>]) -> Result<(), String> {
    let stacks: Vec<Vec<String>> = stacks
        .iter()
        .map(|s| s.iter().map(|n| n.to_lowercase()).collect::<Vec<_>>())
        .filter(|s| s.len() > 1)
        .collect();
    let path = folder.join(FILE);
    let io = |e: std::io::Error| format!("couldn't save stacks: {e}");
    // The old name goes once the new one is saved; a leftover is harmless, as load prefers the new file.
    let old = folder.join(OLD_FILE);
    if stacks.is_empty() {
        let _ = fs::remove_file(&old);
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(e)),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string_pretty(&Saved { version: 1, stacks }).map_err(|e| e.to_string())?;
    let tmp = folder.join(format!("{FILE}.tmp"));
    fs::write(&tmp, text).map_err(io)?;
    // Windows refuses to replace a hidden file, so it's unhidden first and hidden again after.
    set_hidden(&path, false);
    fs::rename(&tmp, &path).map_err(io)?;
    set_hidden(&path, true);
    let _ = fs::remove_file(&old);
    Ok(())
}

/// Follows a rename: each stem in `pairs` (old, new) gets its new name.
pub fn remap(folder: &Path, pairs: &[(String, String)]) -> Result<(), String> {
    let mut stacks = load(folder)?;
    if stacks.is_empty() {
        return Ok(());
    }
    for stem in stacks.iter_mut().flatten() {
        if let Some((_, new)) = pairs.iter().find(|(old, _)| old.eq_ignore_ascii_case(stem)) {
            *stem = new.to_lowercase();
        }
    }
    save(folder, &stacks)
}

fn set_hidden(path: &Path, hidden: bool) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, SetFileAttributesW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let attr = if hidden { FILE_ATTRIBUTE_HIDDEN } else { FILE_ATTRIBUTE_NORMAL };
    unsafe { SetFileAttributesW(wide.as_ptr(), attr) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacks_round_trip_and_follow_renames() {
        let dir = std::env::temp_dir().join(format!("index-stacks-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).unwrap().is_empty());
        save(&dir, &[vec!["A_1".into(), "a_2".into()], vec!["lonely".into()]]).unwrap();
        save(&dir, &[vec!["A_1".into(), "a_2".into()], vec!["b".into(), "c".into()]]).unwrap(); // over a hidden file
        remap(&dir, &[("a_2".into(), "Z".into())]).unwrap();
        let stacks = load(&dir).unwrap();
        save(&dir, &[]).unwrap();
        let gone = !dir.join(FILE).exists();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(stacks, [vec!["a_1", "z"], vec!["b", "c"]]);
        assert!(gone, "no stacks, no file");
    }

    /// Stacks saved before the app was renamed are read, and move to the new file on the next save.
    #[test]
    fn stacks_from_before_the_rename_carry_over() {
        let dir = std::env::temp_dir().join(format!("index-stacks-old-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(OLD_FILE), r#"{"version":1,"stacks":[["a","b"]]}"#).unwrap();
        let before = load(&dir).unwrap();
        save(&dir, &before).unwrap();
        let (old, new) = (dir.join(OLD_FILE).exists(), load(&dir).unwrap());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!((before, old, new), (vec![vec!["a".to_string(), "b".into()]], false, vec![vec!["a".to_string(), "b".into()]]));
    }
}
