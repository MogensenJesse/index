//! Stacks, saved per folder in a hidden `.index-stacks.json`, so they follow the folder to other PCs (QSync).
//! A stack is a list of lower-case name stems: NEF→DNG conversion keeps it, and RAW+JPEG pairs stay together.
use std::path::Path;

use serde::{Deserialize, Serialize};

const FILE: &str = ".index-stacks.json";

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    stacks: Vec<Vec<String>>,
}

/// The folder's stacks; none when it has no stacks file.
pub fn load(folder: &Path) -> Result<Vec<Vec<String>>, String> {
    Ok(crate::fs::load_json::<Saved>(&folder.join(FILE))?.map_or_else(Vec::new, |s| s.stacks))
}

/// Saves the stacks (stacks of fewer than two drop out); no stacks removes the file.
pub fn save(folder: &Path, stacks: &[Vec<String>]) -> Result<(), String> {
    let stacks: Vec<Vec<String>> = stacks
        .iter()
        .map(|s| s.iter().map(|n| n.to_lowercase()).collect::<Vec<_>>())
        .filter(|s| s.len() > 1)
        .collect();
    let saved = (!stacks.is_empty()).then_some(Saved { version: 1, stacks });
    crate::fs::save_json(&folder.join(FILE), saved.as_ref()).map_err(|e| format!("couldn't save stacks: {e}"))
}

/// Saves the stacks as an operation Ctrl+Z can undo.
pub fn change(folder: &Path, stacks: &[Vec<String>]) -> Result<(), String> {
    let before = load(folder)?;
    save(folder, stacks)?;
    let after = load(folder)?;
    let label = if after.len() < before.len() { "Unstack" } else { "Stack" };
    crate::history::did(label, crate::history::Files::Stacked { folder: folder.to_path_buf(), before, after });
    Ok(())
}

/// Follows a rename: each stem in `pairs` (old, new) gets its new name.
pub fn remap(folder: &Path, pairs: &[(String, String)]) -> Result<(), String> {
    let mut stacks = load(folder)?;
    if stacks.is_empty() {
        return Ok(());
    }
    for stem in stacks.iter_mut().flatten() {
        if let Some((_, new)) = pairs.iter().find(|(old, _)| old.to_lowercase() == *stem) {
            *stem = new.to_lowercase();
        }
    }
    save(folder, &stacks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn stacks_round_trip_and_follow_renames() {
        let dir = std::env::temp_dir().join(format!("index-stacks-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).unwrap().is_empty());
        save(&dir, &[vec!["A_1".into(), "a_2".into()], vec!["lonely".into()]]).unwrap();
        save(&dir, &[vec!["A_1".into(), "a_2".into()], vec!["b".into(), "Ærø".into()]]).unwrap(); // over a hidden file
        remap(&dir, &[("a_2".into(), "Z".into()), ("Ærø".into(), "x".into())]).unwrap();
        let stacks = load(&dir).unwrap();
        save(&dir, &[]).unwrap();
        let gone = !dir.join(FILE).exists();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(stacks, [vec!["a_1", "z"], vec!["b", "x"]], "not only ASCII names follow");
        assert!(gone, "no stacks, no file");
    }
}
