//! Downloads online-only photos (QSync placeholders) in the background, a few at a time, in the order the app asks.
//! Reading a placeholder makes the sync client fetch the whole file; the read returns once it is on this PC.
use std::collections::{HashSet, VecDeque};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

use serde::Serialize;

use crate::fs::{is_local, online_only};

/// Downloads at once. Measured through QSync's relay (away from home): 1 at a time 0.27 MB/s, 4 at once 0.44,
/// 8 at once 0.50, but then each photo took 20 s instead of 4. Three keeps most of the gain and photos still
/// appear soon.
const PARALLEL: usize = 3;

#[derive(Default)]
pub struct Queue {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<PathBuf>,
    running: HashSet<PathBuf>,
}

impl Queue {
    /// Replaces whatever is still waiting (another folder's photos); downloads already running finish first.
    pub fn set(&self, files: Vec<PathBuf>) {
        self.state.lock().unwrap().waiting = files.into();
        self.wake.notify_all();
    }

    /// The next file nobody is downloading yet; waits for one.
    fn next(&self) -> PathBuf {
        let mut state = self.state.lock().unwrap();
        loop {
            while let Some(next) = state.waiting.pop_front() {
                if state.running.insert(next.clone()) {
                    return next;
                }
            }
            state = self.wake.wait(state).unwrap();
        }
    }

    fn finished(&self, path: &Path) {
        self.state.lock().unwrap().running.remove(path);
    }
}

#[derive(Clone, Serialize)]
pub struct Event {
    pub path: String,
    /// "downloading", then "done" or "failed".
    pub state: &'static str,
}

/// Starts the `PARALLEL` workers, which tell the page how each download goes (`download` events); the open folder
/// reloads as each one ends, to show the file's previews.
pub fn start(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};
    for _ in 0..PARALLEL {
        let app = app.clone();
        std::thread::spawn(move || {
            worker(&app.state::<Queue>(), |event| {
                let finished = event.state != "downloading";
                let _ = app.emit("download", event);
                if finished {
                    crate::folder_changed(&app);
                }
            })
        });
    }
}

/// Runs for the app's lifetime on its own thread (`PARALLEL` of them), taking files from `queue` and telling
/// `on_event` how each goes.
pub fn worker(queue: &Queue, on_event: impl Fn(Event)) {
    loop {
        let path = queue.next();
        let event = |state| Event { path: path.to_string_lossy().into_owned(), state };
        // Not downloaded meanwhile (by QSync or Explorer), nor gone: those are simply done.
        let end = if std::fs::metadata(&path).is_ok_and(|m| online_only(&m)) {
            on_event(event("downloading"));
            let ok = fetch(&path).is_ok() && is_local(&path);
            if ok { "done" } else { "failed" }
        } else {
            "done"
        };
        // Free before the last event: a listener may hand the file out again at once.
        queue.finished(&path);
        on_event(event(end));
    }
}

/// Reads the file to its end, so the sync client downloads all of it. Never writes.
fn fetch(path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; 1 << 20];
    while file.read(&mut buf)? > 0 {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opening the folder again re-sends files already downloading; no second worker may take those.
    #[test]
    fn a_running_download_is_never_handed_out_twice() {
        let q = Queue::default();
        let p = |s: &str| PathBuf::from(s);
        q.set(vec![p("a"), p("b")]);
        assert_eq!(q.next(), p("a"));
        q.set(vec![p("a"), p("b"), p("c")]);
        assert_eq!(q.next(), p("b"));
        assert_eq!(q.next(), p("c"));
        q.finished(&p("a"));
        q.set(vec![p("a")]);
        assert_eq!(q.next(), p("a"));
    }
}
