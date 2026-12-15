//! Camera Raw turns its GPU off for its next start when it was cut off while starting on it (Photoshop killed or
//! crashed): it writes `TempDisableGPU…` in `%APPDATA%\Adobe\CameraRaw\GPU\<app>\` at every start on the GPU and
//! removes it about 0.1 s later. One that's older is such a leftover, and Camera Raw quietly runs slower until it goes.
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Older than this, a marker is no start under way.
const SETTLED: Duration = Duration::from_secs(30);

fn root() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Adobe\CameraRaw\GPU"))
}

/// The apps whose Camera Raw starts without the GPU next time ("Photoshop", "Lightroom", "DNG Converter").
pub fn apps() -> Vec<String> {
    let mut apps: Vec<String> = root().map_or(Vec::new(), |r| markers(&r, SystemTime::now())).iter().filter_map(|m| app(m)).collect();
    apps.dedup();
    apps
}

/// Removes the leftover markers; returns how many.
pub fn clear() -> Result<usize, String> {
    let found = root().map_or(Vec::new(), |r| markers(&r, SystemTime::now()));
    for m in &found {
        std::fs::remove_file(m).map_err(|e| format!("couldn't remove {}: {e}", m.display()))?;
    }
    Ok(found.len())
}

/// Removes the marker a render of Index's started since `at` left: cut off as Camera Raw started on the GPU (see
/// camera_raw.rs). The helper is Photoshop to Camera Raw, so it's in Photoshop's folder.
pub fn clear_since(at: SystemTime) {
    let Some(dir) = root().map(|r| r.join("Adobe Photoshop Camera Raw")) else { return };
    let since = at - Duration::from_secs(1);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with("TempDisableGPU") && e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t >= since) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn markers(root: &Path, now: SystemTime) -> Vec<PathBuf> {
    let Ok(apps) = std::fs::read_dir(root) else { return Vec::new() };
    let mut found: Vec<PathBuf> = apps
        .flatten()
        .filter_map(|app| std::fs::read_dir(app.path()).ok())
        .flat_map(|files| files.flatten())
        .filter(|f| f.file_name().to_string_lossy().starts_with("TempDisableGPU"))
        .filter(|f| f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t + SETTLED <= now))
        .map(|f| f.path())
        .collect();
    found.sort();
    found
}

/// "Adobe Photoshop Camera Raw" → "Photoshop", "Adobe DNG Converter" → "DNG Converter".
fn app(marker: &Path) -> Option<String> {
    let folder = marker.parent()?.file_name()?.to_string_lossy();
    Some(folder.trim_start_matches("Adobe ").trim_end_matches(" Camera Raw").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a marker left for a while counts: a fresh one is a start under way.
    #[test]
    fn only_settled_markers_count() {
        let root = std::env::temp_dir().join(format!("index-gpu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ps = root.join("Adobe Photoshop Camera Raw");
        std::fs::create_dir_all(&ps).unwrap();
        std::fs::write(ps.join("TempDisableGPU3"), b"").unwrap();
        std::fs::write(ps.join("Camera Raw GPU Config.txt"), b"").unwrap();
        let now = SystemTime::now();
        assert!(markers(&root, now).is_empty(), "just written");
        let later = markers(&root, now + SETTLED + Duration::from_secs(1));
        assert_eq!(later.iter().filter_map(|m| app(m)).collect::<Vec<_>>(), ["Photoshop"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
