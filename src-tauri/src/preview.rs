//! The `preview` image protocol: `http://preview.localhost/<thumb|medium|full>/<encoded path>?v=<date>`. Every
//! preview comes from the photo itself: a DNG's rendered previews, a raw file's camera JPEG, a JPEG or PNG as it is.
//! "thumb" (grid tiles) and "large" (Preview and the loupe) are made once from the photo's own JPEG and kept in the
//! app's cache folder, so neither ever decodes a 24 MP image; "full" is the full-size preview, for zooming to 100 %.
use std::hash::{Hash, Hasher};
use std::io;
use std::path::Path;
use std::sync::{Condvar, Mutex};

use tauri::http::{Request, Response, StatusCode};
use tauri::{Manager, UriSchemeContext, UriSchemeResponder, Wry};

use crate::{AppState, fs, jpeg, tiff, video};

/// Long edge a grid thumbnail is decoded to at least (tiles are up to 320 px, on high-DPI screens).
const EDGE: u32 = 512;
/// Long edge of "large": sharp in a full-screen loupe, an eighth of the pixels of a full-size preview.
const LARGE: u32 = 2048;

/// Preview requests waiting, newest last. Workers take the newest first: after a scroll the tiles in view load before
/// the ones scrolled past. Files on this PC get a worker per core; ones on a network share four, which move as much over
/// Wi-Fi as more would, so fewer requests scrolled past are already on their way when you stop.
struct Previews {
    waiting: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    added: Condvar,
}

/// On this PC, on a network share.
static PREVIEWS: [Previews; 2] = [Previews::new(), Previews::new()];

impl Previews {
    const fn new() -> Previews {
        Previews { waiting: Mutex::new(Vec::new()), added: Condvar::new() }
    }
    fn add(&self, job: impl FnOnce() + Send + 'static) {
        self.waiting.lock().unwrap().push(Box::new(job));
        self.added.notify_one();
    }
    fn work(&self) {
        loop {
            let mut waiting = self.added.wait_while(self.waiting.lock().unwrap(), |w| w.is_empty()).unwrap();
            let job = waiting.pop().unwrap();
            drop(waiting);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)); // a bad file fails its request only
        }
    }
}

/// Starts the workers of both preview queues.
pub fn start_workers() {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    for (queue, workers) in PREVIEWS.iter().zip([cores, 4]) {
        (0..workers).for_each(|_| drop(std::thread::spawn(move || queue.work())));
    }
}

/// Answers the `preview` protocol: a video's range at once, a picture through the preview queues.
pub fn protocol(ctx: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = ctx.app_handle().clone();
    let path = request.uri().path().to_string();
    // A video plays straight from the file, a range at a time, apart from the picture queues: playing never
    // waits behind thumbnails.
    if path.starts_with("/video/") {
        let range = request.headers().get("range").and_then(|r| r.to_str().ok()).map(str::to_string);
        std::thread::spawn(move || responder.respond(video_response(&path, range.as_deref())));
        return;
    }
    let file = path.trim_start_matches('/').split_once('/').map(|(_, f)| percent_encoding::percent_decode_str(f).decode_utf8_lossy().into_owned());
    let queue = &PREVIEWS[file.is_some_and(|f| fs::on_network(Path::new(&f))) as usize];
    queue.add(move || responder.respond(image_response(&app.state::<AppState>(), &path)));
}

/// `http://preview.localhost/<thumb|medium|full>/<encoded path>?v=<date>`: a photo's preview (see `serve`).
fn image_response(state: &AppState, path: &str) -> Response<Vec<u8>> {
    match serve(&state.thumbs, path) {
        Some((bytes, kind)) => Response::builder()
            .header("Content-Type", kind)
            // The URL carries ?v=<date>, so a new render gets a new URL.
            .header("Cache-Control", "max-age=31536000, immutable")
            .body(bytes),
        None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
    }
    .unwrap()
}

/// A range of a video for the player (see `video_range`).
fn video_response(path: &str, range: Option<&str>) -> Response<Vec<u8>> {
    match video_range(path, range) {
        Some((bytes, start, total)) => Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header("Content-Type", "video/mp4") // a .mov too: the player reads both the same way
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {start}-{}/{total}", start + bytes.len() as u64 - 1))
            .body(bytes),
        None => Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE).body(Vec::new()),
    }
    .unwrap()
}

/// The image bytes and their content type, or None for anything that isn't a local photo Index previews.
pub fn serve(thumbs: &Path, url_path: &str) -> Option<(Vec<u8>, &'static str)> {
    let (size, file) = url_path.trim_start_matches('/').split_once('/')?;
    let file = std::path::PathBuf::from(percent_encoding::percent_decode_str(file).decode_utf8().ok()?.as_ref());
    let meta = std::fs::metadata(&file).ok()?;
    // Never a file that would download (online-only), never a folder.
    if !meta.is_file() || fs::online_only(&meta) {
        return None;
    }
    let ext = fs::ext(&file);
    let raw = fs::is_raw(&file);
    let jpeg = |b: Vec<u8>| Some((jpeg::without_exif(b), "image/jpeg"));
    // Camera Raw's render of the photo as its settings are now, when Index made one; "full" stays the photo's own.
    if let (Some(r), "thumb" | "medium" | "large") = (crate::camera_raw::rendered(&file), size) {
        let meta = std::fs::metadata(&r).ok()?;
        return match size {
            "large" => jpeg(std::fs::read(&r).ok()?),
            _ => jpeg(cached(thumbs, &r, &meta, if size == "thumb" { EDGE } else { 1024 }, || std::fs::read(&r))?),
        };
    }
    if let Some(mime) = fs::web_mime(&ext) {
        return Some((std::fs::read(&file).ok()?, mime));
    }
    match (ext.as_str(), size) {
        // The first frame (see video.rs), kept once per size.
        ("mp4" | "mov", "thumb" | "medium" | "large") => {
            let edge = match size { "thumb" => EDGE, "medium" => 1024, _ => LARGE };
            jpeg(cached(thumbs, &file, &meta, edge, || video::picture(&file))?)
        }
        // A JPEG preview is sent as it is (faster than shrinking it); a JPEG XL one is decoded once and kept.
        ("dng", "thumb" | "medium") => {
            let edge = if size == "thumb" { EDGE } else { 1024 };
            if let Some(kept) = kept(&cache_file(thumbs, &file, &meta, edge)) {
                return jpeg(kept);
            }
            let shown = tiff::preview(&file, edge).ok()?;
            if shown.jxl { jpeg(cached(thumbs, &file, &meta, edge, || Ok(shown.jpeg))?) } else { jpeg(shown.jpeg) }
        }
        ("dng", "large") => jpeg(cached(thumbs, &file, &meta, LARGE, || tiff::jpeg(&file, LARGE))?),
        ("dng", "full") => jpeg(tiff::jpeg(&file, u32::MAX).ok()?),
        ("jpg" | "jpeg", "medium") => jpeg(cached(thumbs, &file, &meta, 1024, || std::fs::read(&file))?),
        ("jpg" | "jpeg", "full") => jpeg(std::fs::read(&file).ok()?),
        // NEF: the camera's medium JPEG (1620 px) for "medium", its full-size one for "full".
        (_, "medium") if raw => jpeg(tiff::jpeg(&file, 1024).ok()?),
        (_, "full") if raw => jpeg(tiff::jpeg(&file, u32::MAX).ok()?),
        ("jpg" | "jpeg", "thumb") => jpeg(cached(thumbs, &file, &meta, EDGE, || std::fs::read(&file))?),
        ("jpg" | "jpeg", "large") => jpeg(cached(thumbs, &file, &meta, LARGE, || std::fs::read(&file))?),
        (_, "thumb") if raw => jpeg(cached(thumbs, &file, &meta, EDGE, || tiff::jpeg(&file, EDGE))?),
        (_, "large") if raw => jpeg(cached(thumbs, &file, &meta, LARGE, || tiff::jpeg(&file, LARGE))?),
        _ => None,
    }
}

/// Most of a video sent per range request: the player asks for the rest.
const CHUNK: u64 = 4 << 20;

/// Part of a video for the player: the bytes the Range header asks for ("bytes=START-" or "bytes=START-END"; none is
/// the start), at most CHUNK of them, with where they start and the file's size. Only videos, never online-only ones.
pub fn video_range(url_path: &str, range: Option<&str>) -> Option<(Vec<u8>, u64, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    let file = url_path.trim_start_matches('/').strip_prefix("video/")?;
    let file = std::path::PathBuf::from(percent_encoding::percent_decode_str(file).decode_utf8().ok()?.as_ref());
    let meta = std::fs::metadata(&file).ok()?;
    if !meta.is_file() || fs::online_only(&meta) || !fs::is_video(&file) {
        return None;
    }
    let total = meta.len();
    let (start, end) = range.and_then(|r| r.trim().strip_prefix("bytes=")?.split_once('-')).unwrap_or(("0", ""));
    let start: u64 = start.parse().ok().filter(|&s| s < total)?;
    let end = end.parse::<u64>().map_or(total, |e| e.saturating_add(1)).min(total).min(start + CHUNK);
    if end <= start {
        return None; // an end before the start
    }
    let mut f = std::fs::File::open(&file).ok()?;
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::with_capacity((end - start) as usize);
    f.take(end - start).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty()).then_some((bytes, start, total))
}

/// `file`'s preview at least `edge` px long, made from `source` (a JPEG) the first time and kept in `dir`. Keyed by
/// path, size and modified time, so an edited file gets a new one.
fn cached(dir: &Path, file: &Path, meta: &std::fs::Metadata, edge: u32, source: impl FnOnce() -> io::Result<Vec<u8>>) -> Option<Vec<u8>> {
    let cached = cache_file(dir, file, meta, edge);
    if let Some(b) = kept(&cached) {
        return Some(b);
    }
    let source = source().ok()?;
    let small = match jpeg::size(&source) {
        // Small already (a small JPEG, a DNG's only preview): kept as it is, which spares a JPEG XL decode next time.
        Some((w, h)) if w.max(h) <= edge => Some(source.clone()),
        _ if edge == EDGE => jpeg::scale(&source, edge).ok(),
        _ => shrink(&source, edge).ok(),
    };
    // A JPEG the decoder can't handle (CMYK, damaged) is shown as it is.
    let Some(small) = small else { return Some(source) };
    let _ = std::fs::create_dir_all(dir).and_then(|_| fs::write_atomic(&cached, &small));
    Some(small)
}

/// A kept preview, its modified time moved to now (once a day at most) to say it's in use: `prune` keeps those.
fn kept(f: &Path) -> Option<Vec<u8>> {
    let b = std::fs::read(f).ok()?;
    let now = std::time::SystemTime::now();
    let day = std::time::Duration::from_secs(24 * 3600);
    if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| now.duration_since(t).unwrap_or_default() > day) {
        let _ = std::fs::File::options().write(true).open(f).and_then(|f| f.set_modified(now));
    }
    Some(b)
}

/// Deletes the kept previews used longest ago until the rest fit in `keep` bytes. Camera Raw's renders (the folder
/// within) stay: one a photo, and slow to make again.
// ponytail: runs at start and when the limit changes, so one long session can go past it until the next start.
pub fn prune(dir: &Path, keep: u64) {
    let mut files = kept_files(dir);
    files.sort_unstable_by(|a, b| b.0.cmp(&a.0)); // used last first
    let mut total = 0;
    for (_, len, path) in files {
        total += len;
        if total > keep {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// How much room the kept previews take, Camera Raw's renders left out as in `prune`.
pub fn size(dir: &Path) -> u64 {
    kept_files(dir).iter().map(|f| f.1).sum()
}

/// The kept previews: when each was last used, its size and where it is.
fn kept_files(dir: &Path) -> Vec<(std::time::SystemTime, u64, std::path::PathBuf)> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then_some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect()
}

/// Where `cached` keeps `file`'s preview `edge` px long.
fn cache_file(dir: &Path, file: &Path, meta: &std::fs::Metadata, edge: u32) -> std::path::PathBuf {
    let mut h = std::hash::DefaultHasher::new(); // fixed keys: the same file maps to the same name every run
    (file.to_string_lossy().to_lowercase(), meta.len(), meta.modified().ok()).hash(&mut h);
    if fs::is_video(file) {
        "first frame".hash(&mut h); // a video's picture was Explorer's, a frame some seconds in: made anew
    }
    // Thumbnails keep the names they had before other sizes were cached.
    dir.join(if edge == EDGE { format!("{:016x}.jpg", h.finish()) } else { format!("{:016x}-{edge}.jpg", h.finish()) })
}

/// The JPEG `edge` px on its long edge, by libvips (which decodes it smaller as it loads): its colour profile kept,
/// its EXIF dropped, so the page turns it upright by the photo's orientation alone.
fn shrink(source: &[u8], edge: u32) -> Result<Vec<u8>, vips_pipeline::libvips::error::Error> {
    use vips_pipeline::libvips::ops;
    crate::start_vips();
    let opts = ops::ThumbnailBufferOptions { height: edge as i32, size: ops::Size::Down, no_rotate: true, ..Default::default() };
    let img = ops::thumbnail_buffer_with_opts(source, edge as i32, &opts)?;
    ops::jpegsave_buffer_with_opts(&img, &ops::JpegsaveBufferOptions { q: 85, keep: ops::ForeignKeep::Icc, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Requests that wait are served newest first, and a crashing one leaves its worker running.
    #[test]
    fn previews_newest_first() {
        let previews: &'static Previews = Box::leak(Box::new(Previews::new()));
        let (tx, rx) = std::sync::mpsc::channel();
        for n in 1..=3 {
            let tx = tx.clone();
            previews.add(move || tx.send(n).unwrap());
        }
        previews.add(|| panic!("a bad file"));
        previews.add(move || tx.send(4).unwrap());
        std::thread::spawn(|| previews.work());
        let order: Vec<i32> = rx.iter().take(4).collect();
        assert_eq!(order, [4, 3, 2, 1]);
    }

    /// Ranges of a video: as asked, capped at the file, and a backwards or overflowing one refused or capped, not a
    /// crash.
    #[test]
    fn video_ranges() {
        let dir = std::env::temp_dir().join(format!("index-range-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("clip.mp4");
        std::fs::write(&file, b"0123456789").unwrap();
        let url = format!("/video/{}", percent_encoding::utf8_percent_encode(&file.to_string_lossy(), percent_encoding::NON_ALPHANUMERIC));
        let got = |range: &str| video_range(&url, Some(range)).map(|(b, start, total)| (String::from_utf8(b).unwrap(), start, total));
        let results = [got("bytes=2-4"), got("bytes=8-"), got("bytes=6-3"), got("bytes=0-18446744073709551615"), got("bytes=10-")];
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(results[0], Some(("234".into(), 2, 10)));
        assert_eq!(results[1], Some(("89".into(), 8, 10)));
        assert_eq!(results[2], None);
        assert_eq!(results[3], Some(("0123456789".into(), 0, 10)));
        assert_eq!(results[4], None, "past the end");
    }

    /// The previews used longest ago go until the rest fit; renders in the folder within stay; a preview served
    /// counts as used.
    #[test]
    fn prune_keeps_the_ones_used_last() {
        use std::time::{Duration, SystemTime};
        let dir = std::env::temp_dir().join(format!("index-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("rendered")).unwrap();
        let days_ago = |name: &str, days: u64| {
            let f = dir.join(name);
            std::fs::write(&f, [0u8; 100]).unwrap();
            let t = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(t).unwrap();
        };
        days_ago("new.jpg", 1);
        days_ago("old.jpg", 30);
        days_ago("older.jpg", 60);
        days_ago("rendered/r.jpg", 90);
        kept(&dir.join("older.jpg")).unwrap(); // served: used now
        assert_eq!(size(&dir), 300, "renders left out");
        prune(&dir, 250);
        let left = |n: &str| dir.join(n).exists();
        let got = [left("new.jpg"), left("old.jpg"), left("older.jpg"), left("rendered/r.jpg")];
        prune(&dir, 0); // Empty
        let emptied = (size(&dir), left("rendered/r.jpg"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got, [true, false, true, true]);
        assert_eq!(emptied, (0, true));
    }

    /// A camera JPEG from a NEF becomes a small thumbnail once, then comes from the cache; skipped where absent.
    #[test]
    #[ignore = "needs the test photos (INDEX_TEST_RAW)"]
    fn raw_thumbnails_are_made_once() {
        let nef = crate::test_photos("INDEX_TEST_RAW").join("20260420_0139.NEF");
        if !fs::is_local(&nef) {
            return eprintln!("skipped: {} not on this PC", nef.display());
        }
        let dir = std::env::temp_dir().join(format!("index-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let url = format!("/thumb/{}", percent_encoding::utf8_percent_encode(&nef.to_string_lossy(), percent_encoding::NON_ALPHANUMERIC));
        let (first, kind) = serve(&dir, &url).unwrap();
        let files = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
        let (again, _) = serve(&dir, &url).unwrap();
        let (full, _) = serve(&dir, &url.replacen("/thumb/", "/full/", 1)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kind, "image/jpeg");
        let (w, h) = jpeg::size(&first).unwrap();
        assert!(w.max(h) >= EDGE && w.max(h) < 1620, "thumbnail {w}x{h}");
        assert_eq!((files, first), (1, again), "one cached file, served again");
        assert_eq!(jpeg::size(&full), Some((6016, 4016)), "full is the camera's own JPEG");
        assert!(serve(&dir, "/thumb/C%3A%5CWindows%5Cwin.ini").is_none(), "only photos");
    }

    /// Times listing and serving the folder in INDEX_BENCH (read only; thumbnails go to a temporary folder):
    /// `cargo test --release --lib bench_folder -- --ignored --nocapture`; with `$INDEX_BENCH_LIST` set, the listing only.
    #[test]
    #[ignore]
    fn bench_folder() {
        use std::time::Instant;
        let folder = std::path::PathBuf::from(std::env::var("INDEX_BENCH").expect("INDEX_BENCH: a folder of photos"));
        let cache = fs::MetaCache::default();
        let t = Instant::now();
        let files = fs::list(&folder, &cache).unwrap();
        let cold = t.elapsed();
        let t = Instant::now();
        fs::list(&folder, &cache).unwrap();
        eprintln!("list: {} files, {cold:.2?} first, {:.2?} again", files.len(), t.elapsed());
        eprintln!("list checksum: {:016x}", std::hash::BuildHasher::hash_one(&std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(), serde_json::to_string(&files).unwrap()));
        let t = Instant::now();
        fs::signature(&folder);
        eprintln!("change check: {:.2?}", t.elapsed());
        if let Some(parent) = folder.parent() {
            let t = Instant::now();
            let n = fs::subfolders(parent).map_or(0, |f| f.len());
            eprintln!("folder tree, parent's {n} subfolders: {:.2?}", t.elapsed());
        }
        if std::env::var_os("INDEX_BENCH_LIST").is_some() {
            return; // the listing only
        }
        let dir = std::env::temp_dir().join(format!("index-bench-{}", std::process::id()));
        let url = |size: &str, path: &str| format!("/{size}/{}", percent_encoding::utf8_percent_encode(path, percent_encoding::NON_ALPHANUMERIC));
        for ext in ["nef", "dng", "jpg"] {
            let some: Vec<_> = files.iter().filter(|f| fs::ext(Path::new(&f.path)) == ext).take(60).collect();
            if some.is_empty() {
                continue;
            }
            for size in ["thumb", "thumb", "medium", "large", "large", "full"] {
                let t = Instant::now();
                let bytes: usize = some.iter().map(|f| serve(&dir, &url(size, &f.path)).map_or(0, |(b, _)| b.len())).sum();
                let each = t.elapsed() / some.len() as u32;
                eprintln!("{ext} {size}: {each:.2?} and {} KB each ({} files)", bytes / some.len() / 1024, some.len());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
