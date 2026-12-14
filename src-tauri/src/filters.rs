//! Filters, saved per folder in a hidden `.index-filters.json`: a folder opens filtered as you left it, on any PC that
//! QSync carries the folder to.
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

const FILE: &str = ".index-filters.json";

/// Ticked values per facet (label, rating, type, orientation), as the Filter panel shows them.
pub type Filters = BTreeMap<String, Vec<String>>;

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    filters: Filters,
}

/// The folder's filters; none when it has no filters file.
pub fn load(folder: &Path) -> Result<Filters, String> {
    match fs::read_to_string(folder.join(FILE)) {
        Ok(text) => serde_json::from_str::<Saved>(&text).map(|s| s.filters).map_err(|e| format!("{FILE} is damaged: {e}")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Filters::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Saves the filters; none ticked removes the file.
pub fn save(folder: &Path, filters: Filters) -> Result<(), String> {
    let filters: Filters = filters.into_iter().filter(|(_, values)| !values.is_empty()).collect();
    let path = folder.join(FILE);
    let io = |e: std::io::Error| format!("couldn't save the filters: {e}");
    if filters.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(io(e)),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string_pretty(&Saved { version: 1, filters }).map_err(|e| e.to_string())?;
    crate::fs::write_hidden(&path, text.as_bytes()).map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::MetadataExt;

    /// Saved hidden and read back; no ticked value removes the file.
    #[test]
    fn filters_round_trip() {
        let dir = std::env::temp_dir().join(format!("index-filters-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut filters = Filters::new();
        filters.insert("label".into(), vec!["Select".into()]);
        filters.insert("rating".into(), vec![]);
        save(&dir, filters).unwrap();
        let hidden = fs::metadata(dir.join(FILE)).unwrap().file_attributes() & 2 != 0;
        let loaded = load(&dir).unwrap();
        save(&dir, loaded.clone()).unwrap(); // a hidden file is replaced too
        save(&dir, Filters::new()).unwrap();
        let gone = !dir.join(FILE).exists();
        fs::remove_dir_all(&dir).unwrap();
        assert!(hidden, "the file is hidden");
        assert_eq!(loaded.into_iter().collect::<Vec<_>>(), [("label".to_string(), vec!["Select".to_string()])]);
        assert!(gone, "no filters, no file");
    }
}
