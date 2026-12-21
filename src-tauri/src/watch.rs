//! Tells the page what changed outside it: the folder on screen, and drives and memory cards that come and go.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{Emitter, Manager};

use crate::{AppState, fs};

/// When the page was last told to reload the folder, and whether another reload waits for the poller.
static RELOAD: Mutex<(Option<Instant>, bool)> = Mutex::new((None, false));

/// Asks the page to reload the open folder: at once, or within a second of the last time on the poller's next tick,
/// so a run of downloads or conversions reloads it about once a second instead of once a file.
pub fn folder_changed(app: &tauri::AppHandle) {
    let mut reload = RELOAD.lock().unwrap();
    if reload.0.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
        *reload = (Some(Instant::now()), false);
        let _ = app.emit("folder-changed", ());
    } else {
        reload.1 = true;
    }
}

/// Once a second (every few for a slow network folder), tells the page when the folder on screen changes: a photo
/// edited elsewhere (Camera Raw re-renders a DNG's previews), added or removed. Reported once the folder has been still
/// from one check to the next, so a file still being written isn't read half-way.
pub fn poll_changes(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    let (mut last, mut settling, mut skip) = ((PathBuf::new(), 0), false, 0);
    let mut drives = fs::drive_mask();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if std::mem::take(&mut RELOAD.lock().unwrap().1) {
            folder_changed(&app);
        }
        // A drive came or went (no drive is read for this): Places updates, and a memory card put in is announced.
        let now = fs::drive_mask();
        if now != drives {
            let _ = app.emit("drives-changed", ());
            for root in fs::drive_roots(now & !drives) {
                if fs::is_card(Path::new(&root)) {
                    let _ = app.emit("card-inserted", root);
                }
            }
            drives = now;
        }
        let folder = state.watched.lock().unwrap().clone();
        if folder == last.0 && skip > 0 {
            skip -= 1;
            continue;
        }
        let t = Instant::now();
        let sig = crate::listing::signature(&folder);
        // A folder that takes long to list (2,000 photos on a NAS over Wi-Fi: 0.9 s) is listed every few seconds, so
        // watching it never keeps the share busy.
        skip = (t.elapsed().as_secs_f64() * 3.0) as u32;
        if folder != last.0 {
            settling = false;
        } else if sig != last.1 {
            settling = true;
        } else if settling {
            settling = false;
            folder_changed(&app);
        }
        last = (folder, sig);
    }
}
