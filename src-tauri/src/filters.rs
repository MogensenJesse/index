//! Filters, saved per folder in a hidden `.index-filters.json`: a folder opens filtered as you left it, on any PC that
//! QSync carries the folder to.
use std::collections::BTreeMap;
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
    Ok(crate::fs::load_json::<Saved>(&folder.join(FILE))?.map_or_else(Filters::new, |s| s.filters))
}

/// Saves the filters; none ticked removes the file.
pub fn save(folder: &Path, filters: Filters) -> Result<(), String> {
    let filters: Filters = filters.into_iter().filter(|(_, values)| !values.is_empty()).collect();
    let saved = (!filters.is_empty()).then_some(Saved { version: 1, filters });
    crate::fs::save_json(&folder.join(FILE), saved.as_ref()).map_err(|e| format!("couldn't save the filters: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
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
