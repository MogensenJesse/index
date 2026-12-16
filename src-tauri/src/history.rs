//! Undo for what Index writes into photos. Each command that writes (rating, label, paste, My Style, reset) is one
//! operation, kept as each photo's XMP from before it and a fingerprint of what it wrote. Undo puts the XMP back on
//! each photo that still holds exactly what the operation wrote; one changed since (in Camera Raw, Bridge) is left as
//! it is. Before photos go to Camera Raw their XMP is kept too (a snapshot), so what was done there can be undone.
//! Kept in the app's local data folder: `index.json` lists the operations, `<id>.json` holds one's photos.
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::{fs, xmp};

/// Operations kept, and the most their photos' XMP may take together; the oldest go first.
const KEEP: usize = 100;
const MAX_BYTES: u64 = 200 << 20;
/// What a snapshot is called: undoing it puts back what the photos held before Camera Raw.
const CAMERA_RAW: &str = "Camera Raw";

static DIR: OnceLock<PathBuf> = OnceLock::new();
/// One change to the list at a time.
static INDEX: Mutex<()> = Mutex::new(());

pub fn init(dir: PathBuf) {
    let _ = DIR.set(dir);
}

/// An operation as the History dialog lists it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Milliseconds since 1970, unique: also its file's name.
    pub id: u64,
    pub label: String,
    pub photos: usize,
    /// Undone since (or found changed since): nothing left to undo.
    pub undone: bool,
    /// Made by undoing that operation; Ctrl+Z steps over these.
    pub undoes: Option<u64>,
    /// Made by undoing an undo (a redo); Ctrl+Y steps over these to the undo before.
    #[serde(default)]
    pub redo: bool,
    /// What the photos held before they went to Camera Raw; wrote nothing itself.
    pub snapshot: bool,
    /// Size of its photos' file.
    pub bytes: u64,
}

#[derive(Serialize, Deserialize)]
struct Photo {
    path: String,
    /// Its XMP before; None: it had none (a raw file without a sidecar).
    before: Option<String>,
    /// Fingerprint of the XMP it was left with (0: none); None in a snapshot.
    after: Option<u64>,
}

struct Open {
    label: String,
    undoes: Option<u64>,
    redo: bool,
    photos: Vec<Photo>,
}

thread_local! {
    /// The operation recording on this thread: commands write on their own thread, so two at once don't mix.
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Records what `xmp::update` writes on this thread until dropped, then keeps it as one operation.
pub struct Recording;

pub fn begin(label: impl Into<String>) -> Recording {
    open(label.into(), None, false)
}

fn open(label: String, undoes: Option<u64>, redo: bool) -> Recording {
    OPEN.with(|o| *o.borrow_mut() = Some(Open { label, undoes, redo, photos: Vec::new() }));
    Recording
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(op) = OPEN.with(|o| o.borrow_mut().take()) {
            save(op.label, op.undoes, op.redo, false, op.photos);
        }
    }
}

/// Called for each XMP written (`after` None: removed). Outside a recording it isn't kept.
pub(crate) fn wrote(path: &Path, before: Option<&str>, after: Option<&str>) {
    if print(before) == print(after) {
        return;
    }
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(op) = o.as_mut() else { return };
        let path = path.to_string_lossy();
        // Written twice in one operation: what it held before the first write is what undo puts back.
        match op.photos.iter_mut().find(|p| p.path == path) {
            Some(p) => p.after = Some(print(after)),
            None => op.photos.push(Photo { path: path.into_owned(), before: before.map(Into::into), after: Some(print(after)) }),
        }
    });
}

/// Keeps what these photos hold before they open in Camera Raw. Online-only files are skipped (reading downloads them).
pub fn snapshot(paths: &[PathBuf]) {
    let photos: Vec<Photo> = paths
        .iter()
        .filter(|p| fs::is_local(p))
        .filter_map(|p| Some(Photo { path: p.to_string_lossy().into_owned(), before: xmp::read(p).ok()?, after: None }))
        .collect();
    if photos.is_empty() {
        return;
    }
    // The last snapshot, when Camera Raw changed nothing since, has nothing to put back: this one replaces it.
    if let Some(last) = list().into_iter().next().filter(|e| e.snapshot && !e.undone) {
        if load(last.id).is_ok_and(|p| plan(&p).0.is_empty()) {
            forget(last.id);
        }
    }
    save(CAMERA_RAW.into(), None, false, true, photos);
}

/// The operations, newest first.
pub fn list() -> Vec<Entry> {
    let Some(dir) = DIR.get() else { return Vec::new() };
    let mut index = read_index(dir);
    index.reverse();
    index
}

/// What Ctrl+Z undoes: the newest operation not undone, stepping over undos and over snapshots Camera Raw changed
/// nothing in (`drop`: forgetting those).
fn target(drop: bool) -> Option<Entry> {
    for e in list().into_iter().filter(|e| !e.undone && e.undoes.is_none()) {
        if untouched(&e) {
            if drop {
                forget(e.id);
            }
            continue;
        }
        return Some(e);
    }
    None
}

pub fn undo_target() -> Option<Entry> {
    target(false)
}

/// A snapshot Camera Raw changed nothing in.
fn untouched(e: &Entry) -> bool {
    e.snapshot && load(e.id).is_ok_and(|p| plan(&p).0.is_empty())
}

/// What Ctrl+Y redoes: the newest undo not redone yet, when only redos (and undos redone already) came after it. Any
/// other change after it, even one undone since, ends redoing it.
pub fn redo_target() -> Option<Entry> {
    let passed = |e: &Entry| e.redo || (e.undone && e.undoes.is_some()) || untouched(e);
    list().into_iter().find(|e| !passed(e)).filter(|e| e.undoes.is_some())
}

/// Does again what the newest undo took back.
pub fn redo() -> Result<Undo, String> {
    undo(Some(redo_target().ok_or("Nothing to redo.")?.id), true)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Undo {
    pub id: u64,
    /// What was undone, or (`redo`) done again.
    pub label: String,
    pub redo: bool,
    /// A snapshot asks first (`sure` false): how many photos Camera Raw changed. Nothing was done yet.
    pub ask: Option<usize>,
    /// The photos put back.
    pub restored: Vec<String>,
    /// Names of photos changed since the operation, left as they are.
    pub changed: Vec<String>,
    /// "name: reason" for each photo that couldn't be put back.
    pub failed: Vec<String>,
}

/// Undoes operation `id`, or (None) what Ctrl+Z undoes. A snapshot only when `sure`; else the answer asks.
pub fn undo(id: Option<u64>, sure: bool) -> Result<Undo, String> {
    let entry = match id {
        Some(id) => list().into_iter().find(|e| e.id == id).ok_or("That's no longer in the history.")?,
        None => target(true).ok_or("Nothing to undo.")?,
    };
    if entry.undone {
        return Err(format!("{} is undone already.", entry.label));
    }
    let photos = load(entry.id)?;
    let (todo, changed, mut failed) = plan(&photos);
    // Undoing an undo does the operation again: that one is an ordinary operation, which Ctrl+Z can undo.
    let redo = entry.undoes.is_some();
    let what = if redo { entry.label.strip_prefix("Undo ").unwrap_or(&entry.label) } else { &entry.label }.to_string();
    let mut undo = Undo { id: entry.id, label: what.clone(), redo, ask: None, restored: Vec::new(), changed, failed: Vec::new() };
    if entry.snapshot && !sure {
        undo.ask = Some(todo.len());
        return Ok(undo);
    }
    {
        let _op = open(if redo { what } else { format!("Undo {what}") }, (!redo).then_some(entry.id), redo);
        for p in todo {
            match xmp::restore(Path::new(&p.path), p.before.as_deref()) {
                Ok(()) => undo.restored.push(p.path.clone()),
                Err(e) => failed.push(format!("{}: {e}", fs::name(Path::new(&p.path)))),
            }
        }
    }
    // A photo that failed (busy, gone for now) can be tried again; the rest is done with.
    if failed.is_empty() {
        mark_undone(entry.id);
    }
    undo.failed = failed;
    Ok(undo)
}

/// Splits an operation's photos into those to put back, the names of those changed since, and the unreadable.
fn plan(photos: &[Photo]) -> (Vec<&Photo>, Vec<String>, Vec<String>) {
    let (mut todo, mut changed, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for p in photos {
        let path = Path::new(&p.path);
        let now = match xmp::read(path) {
            Ok(x) => print(x.as_deref()),
            Err(e) => {
                failed.push(format!("{}: {e}", fs::name(path)));
                continue;
            }
        };
        match p.after {
            Some(after) if after != now => changed.push(fs::name(path)),
            None if now == print(p.before.as_deref()) => {} // a snapshot Camera Raw left as it was
            _ => todo.push(p),
        }
    }
    (todo, changed, failed)
}

/// FNV-1a of the XMP itself, without the packet around it (padding, a JPEG's trailing zeros), which changes on the
/// way into a DNG or JPEG; 0 for none. The same on every run, unlike std's hasher.
fn print(xmp: Option<&str>) -> u64 {
    let Some(x) = xmp else { return 0 };
    let core = match (x.find("<x:xmpmeta"), x.rfind("</x:xmpmeta>")) {
        (Some(a), Some(b)) if a < b => &x[a..b + "</x:xmpmeta>".len()],
        _ => x.trim_matches(|c: char| c.is_whitespace() || c == '\0'),
    };
    core.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)) | 1
}

fn save(label: String, undoes: Option<u64>, redo: bool, snapshot: bool, photos: Vec<Photo>) {
    let Some(dir) = DIR.get() else { return };
    if photos.is_empty() {
        return;
    }
    let _one = INDEX.lock().unwrap();
    let id = next_id();
    let Ok(json) = serde_json::to_vec(&photos) else { return };
    // ponytail: history is best effort; the photos are written already, so a failure here only loses the undo.
    if std::fs::create_dir_all(dir).and_then(|_| fs::write_atomic(&dir.join(format!("{id}.json")), &json)).is_err() {
        return;
    }
    let mut index = read_index(dir);
    index.push(Entry { id, label, photos: photos.len(), undone: false, undoes, redo, snapshot, bytes: json.len() as u64 });
    while index.len() > KEEP || (index.len() > 1 && index.iter().map(|e| e.bytes).sum::<u64>() > MAX_BYTES) {
        let old = index.remove(0);
        let _ = std::fs::remove_file(dir.join(format!("{}.json", old.id)));
    }
    write_index(dir, &index);
}

/// Now in milliseconds, after the last one given.
fn next_id() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    // Two in one millisecond: the second takes the next one.
    let next = |last: u64| now.max(last + 1);
    LAST.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |last| Some(next(last))).map_or(now, next)
}

fn load(id: u64) -> Result<Vec<Photo>, String> {
    let dir = DIR.get().ok_or("no history folder")?;
    let bytes = std::fs::read(dir.join(format!("{id}.json"))).map_err(|e| format!("that undo's file is gone: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("that undo's file is damaged: {e}"))
}

fn mark_undone(id: u64) {
    let Some(dir) = DIR.get() else { return };
    let _one = INDEX.lock().unwrap();
    let mut index = read_index(dir);
    index.iter_mut().filter(|e| e.id == id).for_each(|e| e.undone = true);
    write_index(dir, &index);
}

fn forget(id: u64) {
    let Some(dir) = DIR.get() else { return };
    let _one = INDEX.lock().unwrap();
    let mut index = read_index(dir);
    index.retain(|e| e.id != id);
    write_index(dir, &index);
    let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
}

/// The list, oldest first (none when missing or damaged).
fn read_index(dir: &Path) -> Vec<Entry> {
    std::fs::read(dir.join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_index(dir: &Path, index: &[Entry]) {
    if let Ok(json) = serde_json::to_vec(index) {
        let _ = fs::write_atomic(&dir.join("index.json"), &json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, b"raw").unwrap();
        p
    }

    fn rating(p: &Path) -> i64 {
        xmp::rating_label(&xmp::read(p).unwrap().unwrap_or_default()).0
    }

    fn rate(p: &Path, r: i64) {
        xmp::update(p, |x| xmp::set_values(x, &[("xmp:Rating", Some(r.to_string()))])).unwrap();
    }

    /// Undo puts back what each photo held (a sidecar it created goes), leaves one changed since, and undoing the undo
    /// does it again. One test: the history folder is set once per process.
    #[test]
    fn undo_puts_back_only_what_is_unchanged() {
        let root = std::env::temp_dir().join(format!("index-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        init(root.join("history"));
        let (a, b, c) = (photo(&root, "a.NEF"), photo(&root, "b.NEF"), photo(&root, "c.NEF"));
        rate(&a, 2); // before any recording: not in the history
        {
            let _op = begin("Rating ★★★");
            for p in [&a, &b, &c] {
                rate(p, 3);
            }
        }
        rate(&c, 5); // changed since, outside Index's history
        assert_eq!(undo_target().map(|e| e.label), Some("Rating ★★★".into()));

        let u = undo(None, false).unwrap();
        assert_eq!((u.restored.len(), u.changed.clone()), (2, vec!["c.NEF".to_string()]));
        assert_eq!((rating(&a), rating(&c)), (2, 5));
        assert!(!b.with_extension("xmp").exists(), "b had no sidecar before");
        assert!(undo_target().is_none(), "Ctrl+Z steps over the undo");

        let entries = list();
        assert_eq!((entries[0].label.as_str(), entries[0].undoes), ("Undo Rating ★★★", Some(entries[1].id)));
        let again = undo(Some(entries[0].id), true).unwrap();
        assert_eq!((again.restored.len(), rating(&a), rating(&b)), (2, 3, 3));
        assert_eq!(list()[0].label, "Rating ★★★");

        // A snapshot asks first, and goes once Camera Raw changed nothing in it.
        snapshot(&[a.clone()]);
        rate(&a, 1); // "Camera Raw" edits it
        let ask = undo(None, false).unwrap();
        assert_eq!((ask.label.as_str(), ask.ask), ("Camera Raw", Some(1)));
        undo(Some(ask.id), true).unwrap();
        assert_eq!(rating(&a), 3);
        snapshot(&[b.clone()]);
        assert_eq!(undo_target().map(|e| e.label), Some("Rating ★★★".into()), "an untouched snapshot is stepped over");

        // Ctrl+Z twice, then Ctrl+Y redoes the last undo first, then the one before, then nothing; a new change
        // after an undo ends redoing.
        {
            let _op = begin("Rating ★★★★");
            rate(&a, 4);
        }
        undo(None, false).unwrap();
        undo(None, false).unwrap();
        assert_eq!(rating(&a), 2, "back to before both (the second undid the redo of ★★★)");
        assert_eq!(redo().map(|r| (r.label, r.redo)).unwrap(), ("Rating ★★★".into(), true));
        assert_eq!((redo().unwrap().label, rating(&a)), ("Rating ★★★★".into(), 4));
        assert!(redo().is_err(), "nothing left to redo");
        assert_eq!(undo_target().map(|e| e.label), Some("Rating ★★★★".into()), "Ctrl+Z undoes the redo");
        undo(None, false).unwrap();
        rate(&b, 1);
        {
            let _op = begin("Rating ★");
            rate(&c, 1);
        }
        assert!(redo_target().is_none(), "a new change ends redoing");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prints_ignore_the_packet_around_the_xmp() {
        let core = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF/></x:xmpmeta>";
        let packed = format!("<?xpacket begin=\"\u{feff}\"?>\n{core}\n{}<?xpacket end=\"w\"?>\0\0", " ".repeat(64));
        assert_eq!(print(Some(core)), print(Some(&packed)));
        assert_ne!(print(Some(core)), print(None));
    }
}
