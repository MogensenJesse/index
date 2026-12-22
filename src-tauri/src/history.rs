//! Undo for what Index writes into photos. Each command that writes (rating, label, paste, My Style, reset) is one
//! operation, kept as each photo's XMP from before it and a fingerprint of what it wrote. Undo puts the XMP back on
//! each photo that still holds exactly what the operation wrote; one changed since (in Camera Raw, Bridge) is left as
//! it is. Before photos go to Camera Raw their XMP is kept too (a snapshot), so what was done there can be undone.
//! Renames, moves and stacks are operations as well (`Files`). A delete, a copy, a new folder and a conversion are only
//! noted: Ctrl+Z then says where to look, rather than undo something older that nobody thinks of.
//! Kept in the app's local data folder: `index.json` lists the operations, `<id>.json` holds one's photos or files.
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use serde::{Deserialize, Serialize};

use crate::{files, fs, rename, stacks, xmp};

/// Operations kept, and the most their photos' XMP may take together; the oldest go first.
const KEEP: usize = 100;
const MAX_BYTES: u64 = 200 << 20;
/// What a snapshot is called: undoing it puts back what the photos held before Camera Raw.
const CAMERA_RAW: &str = "Camera Raw";

/// Where the history is kept, and the id this run of Index starts from: Ctrl+Z goes back no further.
#[derive(Clone)]
struct Home {
    dir: PathBuf,
    since: u64,
}

#[cfg(not(test))]
static HOME: OnceLock<Home> = OnceLock::new();
#[cfg(test)]
thread_local! {
    /// Each test its own: they run side by side.
    static HOME: OnceLock<Home> = const { OnceLock::new() };
}
/// One change to the list at a time.
static INDEX: Mutex<()> = Mutex::new(());
/// One operation at a time, so undo sees the one being written when it's asked, not the one before.
static ORDER: Mutex<()> = Mutex::new(());

pub fn init(dir: PathBuf) {
    let home = Home { dir, since: next_id() };
    #[cfg(not(test))]
    let _ = HOME.set(home);
    #[cfg(test)]
    HOME.with(|h| drop(h.set(home)));
}

#[cfg(not(test))]
fn home() -> Option<Home> {
    HOME.get().cloned()
}
#[cfg(test)]
fn home() -> Option<Home> {
    HOME.with(|h| h.get().cloned())
}

fn dir() -> Option<PathBuf> {
    home().map(|h| h.dir)
}

/// An operation as the History dialog lists it.
#[derive(Clone, Default, Serialize, Deserialize)]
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
    /// The folder it was in (the first photo's).
    #[serde(default)]
    pub folder: Option<String>,
    /// It changed files or stacks, not what photos hold: its file is a `Files`.
    #[serde(default)]
    pub files: bool,
    /// Undo can't take it back; this says what to do instead.
    #[serde(default)]
    pub advice: Option<String>,
}

/// What a file action did, so undoing it can take it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Files {
    /// Name stems of a folder, (old, new) each, with every file of that name (see rename.rs).
    Renamed { folder: PathBuf, pairs: Vec<(String, String)> },
    /// Files and folders, (from, to) each: moved into another folder, or a folder renamed.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// A folder's stacks.
    Stacked { folder: PathBuf, before: Vec<Vec<String>>, after: Vec<Vec<String>> },
}

impl Files {
    /// How many photos (or files and folders) it changed.
    fn count(&self) -> usize {
        match self {
            Files::Renamed { pairs, .. } => pairs.len(),
            Files::Moved(pairs) => pairs.len(),
            Files::Stacked { before, after, .. } => {
                let changed = |a: &[Vec<String>], b: &[Vec<String>]| a.iter().filter(|s| !b.contains(s)).flatten().cloned().collect::<Vec<_>>();
                let mut names = [changed(before, after), changed(after, before)].concat();
                names.sort();
                names.dedup();
                names.len()
            }
        }
    }

    fn folder(&self) -> Option<&Path> {
        match self {
            Files::Renamed { folder, .. } | Files::Stacked { folder, .. } => Some(folder),
            Files::Moved(pairs) => pairs.first().and_then(|(from, _)| from.parent()),
        }
    }

    /// Takes it back where it still can: what was done, to undo that in turn. What's gone and why the rest stayed goes
    /// into `undo`. Never over another file.
    fn back(&self, hwnd: isize, undo: &mut Undo) -> Option<Files> {
        match self {
            Files::Renamed { folder, pairs } => {
                if !folder.is_dir() {
                    undo.failed.push(format!("{} isn't there anymore", folder.display()));
                    return None;
                }
                let back: Vec<_> = pairs.iter().map(|(old, new)| (new.clone(), old.clone())).collect();
                let (back, taken, gone) = rename::possible(folder, back);
                undo.gone.extend(gone);
                undo.failed.extend(taken.iter().map(|(now, was)| format!("{now}: there's another {was} now")));
                if back.is_empty() {
                    return None;
                }
                match rename::run(folder, &back) {
                    Ok(()) => Some(Files::Renamed { folder: folder.clone(), pairs: back }),
                    Err(e) => {
                        undo.failed.push(e);
                        None
                    }
                }
            }
            Files::Moved(pairs) => {
                let mut todo = Vec::new();
                for (from, to) in pairs {
                    if !to.exists() {
                        missing(to, undo);
                    } else if from.exists() && !same_file(from, to) {
                        undo.failed.push(format!("{}: there's another one in {} now", fs::name(to), from.parent().unwrap_or(from).display()));
                    } else {
                        todo.push((to.clone(), from.clone()));
                    }
                }
                let (done, why) = files::put_back(hwnd, &todo);
                undo.failed.extend(why);
                (!done.is_empty()).then_some(Files::Moved(done))
            }
            Files::Stacked { folder, before, after } => {
                let done = match stacks::load(folder) {
                    Ok(now) if now == *after => stacks::save(folder, before),
                    Ok(_) => Err("the stacks changed since".into()),
                    Err(e) => Err(e),
                };
                match done {
                    Ok(()) => Some(Files::Stacked { folder: folder.clone(), before: after.clone(), after: before.clone() }),
                    Err(e) => {
                        undo.failed.push(format!("{}: {e}", fs::name(folder)));
                        None
                    }
                }
            }
        }
    }
}

/// Two spellings of one path: a rename that only changed the letter case.
fn same_file(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// A photo or file that isn't there: gone for good (deleted, renamed or moved since), or out of reach with its drive,
/// which can be tried again.
fn missing(path: &Path, undo: &mut Undo) {
    if fs::reachable(path) {
        undo.gone.push(fs::name(path));
    } else {
        undo.failed.push(format!("{}: its drive isn't connected", fs::name(path)));
    }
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
    /// The DNGs whose Camera Raw settings changed: path, and the settings before and after as `xmp::fingerprint`s.
    /// As text: the page, which hears of them, has numbers that don't hold 64 bits.
    settings: Vec<(String, String, String)>,
}

thread_local! {
    /// The operation recording on this thread: commands write on their own thread, so two at once don't mix.
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Records what `xmp::update` writes on this thread until dropped, then keeps it as one operation; the next one waits.
pub struct Recording(#[allow(dead_code)] Option<MutexGuard<'static, ()>>);

/// This operation's turn, after the one being written.
fn turn() -> MutexGuard<'static, ()> {
    ORDER.lock().unwrap_or_else(|e| e.into_inner()) // a panic in the last one is no reason to stop here
}

pub fn begin(label: impl Into<String>) -> Recording {
    let turn = turn();
    open(label.into(), None, false, Some(turn))
}

/// As `begin`, for a run that can take minutes (My Style): ratings don't wait for it.
pub fn begin_long(label: impl Into<String>) -> Recording {
    open(label.into(), None, false, None)
}

fn open(label: String, undoes: Option<u64>, redo: bool, turn: Option<MutexGuard<'static, ()>>) -> Recording {
    OPEN.with(|o| *o.borrow_mut() = Some(Open { label, undoes, redo, photos: Vec::new(), settings: Vec::new() }));
    Recording(turn)
}

/// Keeps a file action that was done.
pub fn did(label: &str, what: Files) {
    keep(label.into(), None, false, what);
}

/// Notes a file action undo can't take back, on `count` items in `folder`, with what to do instead.
pub fn note(label: &str, folder: Option<&Path>, count: usize, advice: String) {
    if count > 0 {
        let folder = folder.map(|f| f.to_string_lossy().into_owned());
        add(Entry { label: label.into(), photos: count, folder, files: true, advice: Some(advice), ..Entry::default() }, None);
    }
}

fn keep(label: String, undoes: Option<u64>, redo: bool, what: Files) {
    let count = what.count();
    if count == 0 {
        return;
    }
    // Favorites, tabs and what the page knows about these photos follow. A name stem stands for all its files.
    match &what {
        Files::Moved(pairs) => crate::tell("paths-moved", (pairs, false)),
        Files::Renamed { folder, pairs } => {
            let pairs: Vec<_> = pairs.iter().map(|(old, new)| (folder.join(old), folder.join(new))).collect();
            crate::tell("paths-moved", (pairs, true));
        }
        Files::Stacked { .. } => {}
    }
    let folder = what.folder().map(|f| f.to_string_lossy().into_owned());
    if let Ok(json) = serde_json::to_vec(&what) {
        add(Entry { label, photos: count, undoes, redo, folder, files: true, ..Entry::default() }, Some(json));
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(op) = OPEN.with(|o| o.borrow_mut().take()) {
            if !op.settings.is_empty() {
                crate::tell("settings-changed", op.settings); // the preview inside these DNGs shows the ones from before
            }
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
        let dng = fs::ext(path) == "dng";
        let path = path.to_string_lossy();
        if dng {
            let settings = |x: Option<&str>| x.and_then(|x| xmp::develop(x).ok()).map_or(0, |s| xmp::fingerprint(&s));
            let (was, now) = (settings(before), settings(after));
            if was != now {
                op.settings.push((path.to_string(), was.to_string(), now.to_string()));
            }
        }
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
        if unchanged(last.id) {
            forget(last.id);
        }
    }
    save(CAMERA_RAW.into(), None, false, true, photos);
}

/// The operations, newest first.
pub fn list() -> Vec<Entry> {
    let Some(dir) = dir() else { return Vec::new() };
    let mut index = read_index(&dir);
    index.reverse();
    index
}

/// The operations since Index started, newest first.
fn recent() -> impl Iterator<Item = Entry> {
    let since = home().map_or(0, |h| h.since);
    list().into_iter().filter(move |e| e.id > since)
}

/// What Ctrl+Z undoes: the newest operation not undone, stepping over undos and over snapshots Camera Raw changed
/// nothing in (`drop`: forgetting those). None from before Index started: nobody presses Ctrl+Z for yesterday's.
fn target(drop: bool) -> Option<Entry> {
    for e in recent().filter(|e| !e.undone && e.undoes.is_none()) {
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
    e.snapshot && unchanged(e.id)
}

/// What Ctrl+Y redoes: the newest undo not redone yet, when only redos (and undos redone already) came after it. Any
/// other change after it, even one undone since, ends redoing it.
pub fn redo_target() -> Option<Entry> {
    let passed = |e: &Entry| e.redo || (e.undone && e.undoes.is_some()) || untouched(e);
    recent().find(|e| !passed(e)).filter(|e| e.undoes.is_some())
}

/// Does again what the newest undo took back.
pub fn redo(hwnd: isize) -> Result<Undo, String> {
    undo(Some(redo_target().ok_or("Nothing to redo.")?.id), true, hwnd)
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Undo {
    pub id: u64,
    /// What was undone, or (`redo`) done again.
    pub label: String,
    pub redo: bool,
    /// A snapshot asks first (`sure` false): how many photos Camera Raw changed. Nothing was done yet.
    pub ask: Option<usize>,
    /// It can't be undone here: what to do instead. Nothing was done.
    pub advice: Option<String>,
    /// It was about files and folders (`count` of them), or stacks, not what photos hold.
    pub files: bool,
    /// How many were put back.
    pub count: usize,
    /// The photos whose XMP was put back.
    pub restored: Vec<String>,
    /// Names of photos changed since the operation, left as they are.
    pub changed: Vec<String>,
    /// Names of photos and files no longer where the operation left them (deleted, renamed or moved since).
    pub gone: Vec<String>,
    /// "name: reason" for each photo that couldn't be put back.
    pub failed: Vec<String>,
}

/// Undoes operation `id`, or (None) what Ctrl+Z undoes. A snapshot only when `sure`; else the answer asks. `hwnd`:
/// Index's window, for the dialogs Windows may show while files move back.
pub fn undo(id: Option<u64>, sure: bool, hwnd: isize) -> Result<Undo, String> {
    let turn = turn(); // after the operation being written, so that one is what's undone
    let entry = match id {
        Some(id) => list().into_iter().find(|e| e.id == id).ok_or("That's no longer in the history.")?,
        None => target(true).ok_or_else(|| {
            let older = list().iter().any(|e| !e.undone && e.undoes.is_none() && e.advice.is_none());
            if older { "Nothing to undo since Index started. Older changes are in History." } else { "Nothing to undo." }
        })?,
    };
    if entry.undone {
        return Err(format!("{} is undone already.", entry.label));
    }
    // Undoing an undo does the operation again: that one is an ordinary operation, which Ctrl+Z can undo.
    let redo = entry.undoes.is_some();
    let what = if redo { entry.label.strip_prefix("Undo ").unwrap_or(&entry.label) } else { &entry.label }.to_string();
    let mut undo = Undo { id: entry.id, label: what.clone(), redo, files: entry.files, ..Undo::default() };
    if entry.advice.is_some() {
        undo.advice = entry.advice;
        return Ok(undo);
    }
    let (label, undoes) = (if redo { what } else { format!("Undo {what}") }, (!redo).then_some(entry.id));
    if entry.files {
        if let Some(done) = load::<Files>(entry.id)?.back(hwnd, &mut undo) {
            undo.count = done.count();
            keep(label, undoes, redo, done);
        }
    } else {
        let photos: Vec<Photo> = load(entry.id)?;
        let todo = plan(&photos, &mut undo);
        if entry.snapshot && !sure {
            undo.ask = Some(todo.len());
            return Ok(undo);
        }
        let _op = open(label, undoes, redo, Some(turn));
        for p in todo {
            match xmp::restore(Path::new(&p.path), p.before.as_deref()) {
                Ok(()) => undo.restored.push(p.path.clone()),
                Err(e) => undo.failed.push(format!("{}: {e}", fs::name(Path::new(&p.path)))),
            }
        }
        undo.count = undo.restored.len();
    }
    // What failed (busy, out of reach for now) can be tried again; the rest is done with. Picked in History and nothing
    // put back, it stays as it was: the changes after it may be undone first.
    if undo.failed.is_empty() && (undo.count > 0 || id.is_none()) {
        mark_undone(entry.id);
    }
    Ok(undo)
}

/// An operation's photos to put back; the names of those changed since, gone or unreadable go into `undo`.
fn plan<'a>(photos: &'a [Photo], undo: &mut Undo) -> Vec<&'a Photo> {
    let mut todo = Vec::new();
    for p in photos {
        let path = Path::new(&p.path);
        if !path.exists() {
            missing(path, undo);
            continue;
        }
        let now = match xmp::read(path) {
            Ok(x) => print(x.as_deref()),
            Err(e) => {
                undo.failed.push(format!("{}: {e}", fs::name(path)));
                continue;
            }
        };
        match p.after {
            Some(after) if after != now => undo.changed.push(fs::name(path)),
            None if now == print(p.before.as_deref()) => {} // a snapshot Camera Raw left as it was
            _ => todo.push(p),
        }
    }
    todo
}

/// Whether Camera Raw left all these photos as they were.
fn unchanged(id: u64) -> bool {
    load::<Vec<Photo>>(id).is_ok_and(|p| plan(&p, &mut Undo::default()).is_empty())
}

/// FNV-1a of the XMP itself, without the packet around it (padding, a JPEG's trailing zeros), which changes on the
/// way into a DNG or JPEG; 0 for none. The same on every run, unlike std's hasher.
fn print(xmp: Option<&str>) -> u64 {
    let Some(x) = xmp else { return 0 };
    let core = match (x.find("<x:xmpmeta"), x.rfind("</x:xmpmeta>")) {
        (Some(a), Some(b)) if a < b => &x[a..b + "</x:xmpmeta>".len()],
        _ => x.trim_matches(|c: char| c.is_whitespace() || c == '\0'),
    };
    crate::fnv(core.bytes()) | 1
}

fn save(label: String, undoes: Option<u64>, redo: bool, snapshot: bool, photos: Vec<Photo>) {
    let Some(first) = photos.first() else { return };
    let folder = Path::new(&first.path).parent().map(|f| f.to_string_lossy().into_owned());
    if let Ok(json) = serde_json::to_vec(&photos) {
        add(Entry { label, photos: photos.len(), undoes, redo, snapshot, folder, ..Entry::default() }, Some(json));
    }
}

/// Adds the operation to the list, with its id, and its photos or files as JSON.
fn add(mut entry: Entry, json: Option<Vec<u8>>) {
    let Some(dir) = dir() else { return };
    let dir = dir.as_path();
    let _one = INDEX.lock().unwrap();
    entry.id = next_id();
    entry.bytes = json.as_ref().map_or(0, |j| j.len() as u64);
    // ponytail: history is best effort; the photos are written already, so a failure here only loses the undo.
    if std::fs::create_dir_all(dir).is_err() || json.is_some_and(|j| fs::write_atomic(&dir.join(format!("{}.json", entry.id)), &j).is_err()) {
        return;
    }
    let mut index = read_index(dir);
    index.push(entry);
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

/// The photos or files of an operation.
fn load<T: serde::de::DeserializeOwned>(id: u64) -> Result<T, String> {
    let dir = dir().ok_or("no history folder")?;
    let bytes = std::fs::read(dir.join(format!("{id}.json"))).map_err(|e| format!("that undo's file is gone: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("that undo's file is damaged: {e}"))
}

fn mark_undone(id: u64) {
    let Some(dir) = dir() else { return };
    let _one = INDEX.lock().unwrap();
    let mut index = read_index(&dir);
    index.iter_mut().filter(|e| e.id == id).for_each(|e| e.undone = true);
    write_index(&dir, &index);
}

fn forget(id: u64) {
    let Some(dir) = dir() else { return };
    let _one = INDEX.lock().unwrap();
    let mut index = read_index(&dir);
    index.retain(|e| e.id != id);
    write_index(&dir, &index);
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
    /// does it again.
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

        let u = undo(None, false, 0).unwrap();
        assert_eq!((u.restored.len(), u.changed.clone()), (2, vec!["c.NEF".to_string()]));
        assert_eq!((rating(&a), rating(&c)), (2, 5));
        assert!(!b.with_extension("xmp").exists(), "b had no sidecar before");
        assert!(undo_target().is_none(), "Ctrl+Z steps over the undo");

        let entries = list();
        assert_eq!((entries[0].label.as_str(), entries[0].undoes), ("Undo Rating ★★★", Some(entries[1].id)));
        let again = undo(Some(entries[0].id), true, 0).unwrap();
        assert_eq!((again.restored.len(), rating(&a), rating(&b)), (2, 3, 3));
        assert_eq!(list()[0].label, "Rating ★★★");

        // A snapshot asks first, and goes once Camera Raw changed nothing in it.
        snapshot(&[a.clone()]);
        rate(&a, 1); // "Camera Raw" edits it
        let ask = undo(None, false, 0).unwrap();
        assert_eq!((ask.label.as_str(), ask.ask), ("Camera Raw", Some(1)));
        undo(Some(ask.id), true, 0).unwrap();
        assert_eq!(rating(&a), 3);
        snapshot(&[b.clone()]);
        assert_eq!(undo_target().map(|e| e.label), Some("Rating ★★★".into()), "an untouched snapshot is stepped over");

        // Ctrl+Z twice, then Ctrl+Y redoes the last undo first, then the one before, then nothing; a new change
        // after an undo ends redoing.
        {
            let _op = begin("Rating ★★★★");
            rate(&a, 4);
        }
        undo(None, false, 0).unwrap();
        undo(None, false, 0).unwrap();
        assert_eq!(rating(&a), 2, "back to before both (the second undid the redo of ★★★)");
        assert_eq!(redo(0).map(|r| (r.label, r.redo)).unwrap(), ("Rating ★★★".into(), true));
        assert_eq!((redo(0).unwrap().label, rating(&a)), ("Rating ★★★★".into(), 4));
        assert!(redo(0).is_err(), "nothing left to redo");
        assert_eq!(undo_target().map(|e| e.label), Some("Rating ★★★★".into()), "Ctrl+Z undoes the redo");
        undo(None, false, 0).unwrap();
        rate(&b, 1);
        {
            let _op = begin("Rating ★");
            rate(&c, 1);
        }
        assert!(redo_target().is_none(), "a new change ends redoing");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn started(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("index-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        init(root.join("history"));
        root
    }

    /// Renames, moves and stacks go back with Ctrl+Z, sidecars along, and again with Ctrl+Y.
    #[test]
    fn undo_takes_file_actions_back() {
        let root = started("files");
        let (a, sub) = (photo(&root, "a.NEF"), root.join("sub"));
        std::fs::create_dir(&sub).unwrap();
        rate(&a, 4);
        files::rename(&a, "house").unwrap();
        stacks::change(&root, &[vec!["house".into(), "b".into()]]).unwrap();
        files::transfer(0, &[root.join("house.NEF")], &sub, false).unwrap();
        files::rename(&sub, "Best").unwrap();
        let moved = root.join("Best");
        assert!(moved.join("house.xmp").is_file());

        let u = undo(None, false, 0).unwrap();
        assert_eq!((u.label.as_str(), u.files, u.count, sub.join("house.NEF").is_file()), ("Rename", true, 1, true));
        assert_eq!(undo(None, false, 0).unwrap().label, "Move to sub");
        assert_eq!((rating(&root.join("house.NEF")), sub.join("house.xmp").exists()), (4, false), "its sidecar came back too");
        assert_eq!(undo(None, false, 0).unwrap().label, "Stack");
        assert!(stacks::load(&root).unwrap().is_empty());
        undo(None, false, 0).unwrap();
        assert_eq!(rating(&a), 4);
        assert_eq!(undo(None, false, 0).err().unwrap(), "Nothing to undo.");

        for _ in 0..4 {
            redo(0).unwrap();
        }
        assert!(moved.join("house.NEF").is_file() && moved.join("house.xmp").is_file() && !a.exists());
        assert!(redo(0).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Undo never writes over a file: one whose old name or place is taken stays, and can be tried again.
    #[test]
    fn undo_never_replaces_a_file() {
        let root = started("taken");
        let (a, sub) = (photo(&root, "a.jpg"), root.join("sub"));
        std::fs::create_dir(&sub).unwrap();
        files::transfer(0, &[a.clone(), photo(&root, "b.jpg")], &sub, false).unwrap();
        std::fs::write(&a, b"another").unwrap();
        std::fs::remove_file(sub.join("b.jpg")).unwrap();
        let u = undo(None, false, 0).unwrap();
        assert_eq!((u.count, u.gone.clone(), u.failed.len()), (0, vec!["b.jpg".to_string()], 1));
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(sub.join("a.jpg")).unwrap()), (b"another".to_vec(), b"raw".to_vec()));
        std::fs::remove_file(&a).unwrap();
        assert_eq!(undo(None, false, 0).unwrap().count, 1, "out of the way: now it goes back");

        files::rename(&a, "c").unwrap();
        photo(&root, "a.png");
        let u = undo(None, false, 0).unwrap();
        assert_eq!((u.count, u.failed.len(), root.join("c.jpg").is_file()), (0, 1, true));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Ctrl+Z stops at what it can't take back, at photos that are gone (once), and at what was there when Index started.
    #[test]
    fn undo_says_what_it_cannot_do() {
        let root = started("limits");
        let a = photo(&root, "a.NEF");
        {
            let _op = begin("Rating ★");
            rate(&a, 1);
        }
        note("Delete", Some(&root), 2, "They're in the Recycle Bin".into());
        for _ in 0..2 {
            let u = undo(None, false, 0).unwrap();
            assert_eq!((u.advice.as_deref(), u.count, rating(&a)), (Some("They're in the Recycle Bin"), 0, 1), "the rating before stays");
        }

        let b = photo(&root, "b.NEF");
        {
            let _op = begin("Rating ★★");
            rate(&b, 2);
        }
        std::fs::remove_file(&b).unwrap();
        let from_history = undo(Some(list()[0].id), true, 0).unwrap();
        assert_eq!((from_history.gone, list()[0].undone), (vec!["b.NEF".to_string()], false), "nothing put back: not undone");
        let u = undo(None, false, 0).unwrap();
        assert_eq!((u.gone.len(), u.failed.len()), (1, 0));
        assert!(undo(None, false, 0).unwrap().advice.is_some(), "the next Ctrl+Z is past it");

        // Index starts again: another thread stands in for the new run.
        let (dir, first) = (root.join("history"), list().last().unwrap().id);
        std::thread::spawn(move || {
            init(dir);
            assert!(undo(None, false, 0).err().unwrap().contains("since Index started"));
            assert_eq!(undo(Some(first), true, 0).unwrap().count, 1, "History still undoes it");
        })
        .join()
        .unwrap();
        assert_eq!(rating(&a), 0);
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
