//! Videos (.mp4, .mov): details from the QuickTime/MP4 box tree (`moov`), and pictures of a frame made by Windows,
//! as Explorer makes its thumbnails.
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::{dates, fs, jpeg};

#[derive(Debug, Default, PartialEq)]
pub struct Video {
    /// Seconds.
    pub duration: f64,
    pub fps: Option<f64>,
    /// As it plays: a phone held upright gives a portrait video.
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub camera: Option<String>,
    /// Local time, "YYYY-MM-DD HH:MM:SS" like a photo's EXIF date.
    pub created: Option<String>,
}

/// The video's details; none without a readable `moov`.
pub fn info(path: &Path) -> Option<Video> {
    parse(&moov(path)?)
}

/// The `moov` box's contents. A camera writes it after the video data, so the boxes before it are skipped by their
/// headers: a few small reads, even on a NAS.
fn moov(path: &Path) -> Option<Vec<u8>> {
    let mut f = fs::open_random(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut pos = 0;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let (size, head) = match be(&h, 0, 4)? {
            1 => (f.read_exact(&mut h[8..]).ok().and_then(|_| be(&h, 8, 8))?, 16),
            0 => (len - pos, 8),
            s => (s, 8),
        };
        if size < head {
            return None;
        }
        if &h[4..8] == b"moov" {
            // ponytail: a moov past 64 MB (many hours of video) isn't read; read its parts instead if that's ever needed.
            let mut body = vec![0; usize::try_from(size - head).ok().filter(|&n| n <= 64 << 20)?];
            f.read_exact(&mut body).ok()?;
            return Some(body);
        }
        pos += size;
    }
    None
}

fn parse(moov: &[u8]) -> Option<Video> {
    let mvhd = child(moov, b"mvhd")?;
    let (since_1904, scale, length) = match mvhd.first()? {
        1 => (be(mvhd, 4, 8)?, be(mvhd, 20, 4)?, be(mvhd, 24, 8)?),
        _ => (be(mvhd, 4, 4)?, be(mvhd, 12, 4)?, be(mvhd, 16, 4)?),
    };
    let mut v = Video { duration: length as f64 / scale.max(1) as f64, ..Video::default() };
    let traks = || boxes(moov).filter(|(t, _)| *t == b"trak").map(|(_, t)| t);
    let handler = |trak| path(trak, &[b"mdia", b"hdlr"]);
    if let Some(trak) = traks().find(|&t| handler(t).and_then(|h| h.get(8..12)) == Some(b"vide")) {
        if let Some(tkhd) = child(trak, b"tkhd") {
            let at = if tkhd.first() == Some(&1) { 52 } else { 40 }; // the matrix, after the times and the volume
            let px = |i: usize| be(tkhd, at + 36 + 4 * i, 4).map(|x| (x >> 16) as i64).filter(|&x| x > 0);
            // A quarter turn in the matrix: the player and Windows' thumbnails turn the frame, so its size is turned.
            let turned = be(tkhd, at, 4) == Some(0) && be(tkhd, at + 16, 4) == Some(0);
            (v.width, v.height) = if turned { (px(1), px(0)) } else { (px(0), px(1)) };
        }
        v.fps = fps(trak);
    }
    // The camera's own record, in local time: a Nikon's tags, a phone's metadata keys.
    let tags = path(moov, &[b"udta", b"NCDT", b"NCTG"]).map(nikon).unwrap_or_default();
    let keys = child(moov, b"meta").map(keyed).unwrap_or_default();
    let text = |name: &str| tags.iter().chain(&keys).find(|(k, _)| k.as_str() == name).map(|(_, v)| v.trim_end_matches('\0').trim().to_string());
    v.camera = text("model").or_else(|| text("com.apple.quicktime.model")).or_else(|| {
        keys.iter().find(|(k, _)| k.ends_with("product.model") || k.as_str() == "com.android.model").map(|(_, v)| v.trim().to_string())
    });
    // GoPro writes its clock's local time where the format wants UTC.
    let gopro = traks().any(|t| handler(t).is_some_and(|h| h.windows(5).any(|w| w == b"GoPro")));
    if gopro && v.camera.is_none() {
        v.camera = Some("GoPro".into());
    }
    let local = text("created").map(|d| d.replacen(':', "-", 2)).or_else(|| text("com.apple.quicktime.creationdate"));
    v.created = local.and_then(|d| Some(d.get(..19)?.replace('T', " "))).or_else(|| {
        let unix = since_1904.checked_sub(2_082_844_800).filter(|&u| u > 0)?; // seconds from 1904 to 1970
        if gopro { Some(dates::iso(unix as i64)[..19].replace('T', " ")) } else { dates::local(unix) }
    });
    Some(v)
}

/// Frames per second, from the duration most frames of the video track have: a phone varies it a little, and its
/// "60 fps" clip would average 59.7.
fn fps(trak: &[u8]) -> Option<f64> {
    let mdhd = path(trak, &[b"mdia", b"mdhd"])?;
    let scale = if mdhd.first()? == &1 { be(mdhd, 20, 4)? } else { be(mdhd, 12, 4)? };
    let stts = path(trak, &[b"mdia", b"minf", b"stbl", b"stts"])?;
    let mut frames = std::collections::HashMap::new(); // frames per duration
    for i in 0..be(stts, 4, 4)? as usize {
        *frames.entry(be(stts, 12 + 8 * i, 4)?).or_insert(0) += be(stts, 8 + 8 * i, 4)?;
    }
    let (tick, _) = frames.into_iter().filter(|&(d, _)| d > 0).max_by_key(|&(d, n)| (n, d))?;
    Some(scale as f64 / tick as f64)
}

/// A Nikon's text tags (tag id, type, count, value), named as the rest of the parser wants them.
fn nikon(mut t: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    while let (Some(tag), Some(kind), Some(count)) = (be(t, 0, 4), be(t, 4, 2), be(t, 6, 2)) {
        let len = count as usize * [1, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8].get(kind as usize).copied().unwrap_or(1);
        let Some(value) = t.get(8..8 + len) else { break };
        let name = match tag {
            2 => "model",
            0x11 => "created", // DateTimeOriginal, "YYYY:MM:DD HH:MM:SS"
            _ => "",
        };
        if kind == 2 && !name.is_empty() {
            out.push((name.into(), String::from_utf8_lossy(value).into_owned()));
        }
        t = &t[8 + len..];
    }
    out
}

/// QuickTime metadata keys as phones write them (`meta` holding `keys` and `ilst`): (key, text) for each text value.
fn keyed(meta: &[u8]) -> Vec<(String, String)> {
    let meta = if meta.get(4..8) == Some(b"hdlr") { meta } else { meta.get(4..).unwrap_or_default() }; // ISO's has a version first
    let (Some(keys), Some(items)) = (child(meta, b"keys"), child(meta, b"ilst")) else { return Vec::new() };
    // Each key is laid out as a box: its namespace ("mdta") where the type goes, then its name.
    let names: Vec<&[u8]> = boxes(keys.get(8..).unwrap_or_default()).map(|(_, name)| name).collect();
    boxes(items)
        .filter_map(|(index, item)| {
            let key = names.get((be(index, 0, 4)? as usize).checked_sub(1)?)?;
            let data = child(item, b"data")?;
            (be(data, 0, 4)? == 1).then(|| (String::from_utf8_lossy(key).into_owned(), String::from_utf8_lossy(&data[8.min(data.len())..]).into_owned()))
        })
        .collect()
}

/// The boxes in `b`, as (type, contents).
fn boxes(mut b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let (size, head) = match be(b, 0, 4)? {
            1 => (be(b, 8, 8)?, 16),
            0 => (b.len() as u64, 8),
            s => (s, 8),
        };
        let size = usize::try_from(size).ok().filter(|&s| s >= head && s <= b.len())?;
        let (one, rest) = b.split_at(size);
        b = rest;
        Some((&one[4..8], &one[head..]))
    })
}

fn child<'a>(b: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    boxes(b).find(|(t, _)| *t == name).map(|(_, c)| c)
}

fn path<'a>(b: &'a [u8], names: &[&[u8]]) -> Option<&'a [u8]> {
    names.iter().try_fold(b, |b, n| child(b, n))
}

/// `n` big-endian bytes at `at`.
fn be(b: &[u8], at: usize, n: usize) -> Option<u64> {
    Some(b.get(at..at.checked_add(n)?)?.iter().fold(0, |v, &x| v << 8 | x as u64))
}

/// The video's first frame, full size, as a JPEG. Explorer's thumbnail is a frame some seconds in, so this asks Media
/// Foundation for frame 0: Windows' own codecs (HEVC through its extension), so a video Windows can't decode has no
/// picture.
pub fn picture(path: &Path) -> io::Result<Vec<u8>> {
    let (rgb, w, h) = first_frame(path)?;
    jpeg::encode(&rgb, w as u16, h as u16, 92)
}

/// The first frame as upright RGB, cropped to what shows (H.264 decodes 1080 rows as 1088).
fn first_frame(path: &Path) -> io::Result<(Vec<u8>, usize, usize)> {
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::core::HSTRING;

    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    // SAFETY: COM and Media Foundation start and stop on this thread, around objects that are all dropped inside;
    // the sample's bytes are copied while its buffer is locked; MFVideoArea is plain data, filled as bytes.
    let (bgrx, w, h, stride, area) = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mf = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        let made = (|| -> windows::core::Result<_> {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
            // Any codec's output as upright RGB32: the advanced processor turns a phone's portrait video and reads the
            // video's range (cameras record 0-255).
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs)?;
            let rgb32 = MFCreateMediaType()?;
            rgb32.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            rgb32.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(stream, None, &rgb32)?;
            let out = reader.GetCurrentMediaType(stream)?;
            let size = out.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((size >> 32) as usize, (size & 0xFFFF_FFFF) as usize);
            let stride = out.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(w as i32 * 4, |s| s as i32);
            let mut area = MFVideoArea::default();
            let bytes = std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
            let area = out.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).ok().map(|_| area);
            loop {
                let (mut flags, mut sample) = (0u32, None);
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if let Some(sample) = sample {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                    buffer.Lock(&mut data, None, Some(&mut len))?;
                    let bgrx = std::slice::from_raw_parts(data, len as usize).to_vec();
                    buffer.Unlock()?;
                    return Ok((bgrx, w, h, stride, area));
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Err(windows::core::Error::empty());
                }
            }
        })();
        if mf.is_ok() {
            let _ = MFShutdown();
        }
        if com.is_ok() {
            CoUninitialize();
        }
        made.map_err(io::Error::other)?
    };
    // The part that shows, as (left, top, width, height) within the decoded frame.
    let (x0, y0, cw, ch) = area.map_or((0, 0, w, h), |a| {
        let (x, y) = (a.OffsetX.value.max(0) as usize, a.OffsetY.value.max(0) as usize);
        (x.min(w), y.min(h), (a.Area.cx.max(0) as usize).min(w - x.min(w)), (a.Area.cy.max(0) as usize).min(h - y.min(h)))
    });
    let row_bytes = stride.unsigned_abs() as usize;
    if cw == 0 || ch == 0 || bgrx.len() < row_bytes * h || row_bytes < w * 4 {
        return Err(io::Error::other("the frame is smaller than its size says"));
    }
    let mut rgb = Vec::with_capacity(cw * ch * 3);
    for y in y0..y0 + ch {
        let row = if stride < 0 { h - 1 - y } else { y } * row_bytes; // a negative stride: bottom row first
        rgb.extend(bgrx[row + x0 * 4..row + (x0 + cw) * 4].chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
    }
    Ok((rgb, cw, ch))
}

#[cfg(test)]
mod tests {
    use super::*;


    /// A box: size, type, contents.
    fn bx(kind: &[u8], body: &[u8]) -> Vec<u8> {
        [&(8 + body.len() as u32).to_be_bytes()[..], kind, body].concat()
    }

    fn be32(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    /// A phone's portrait video: 60 fps, 1920×1080 turned a quarter, made at 2026-10-07 06:15:15 UTC, with its model in
    /// the metadata keys; then a Nikon's, whose own tags give the model and the local time.
    fn phone_moov() -> Vec<u8> {
        let since_1904 = 1_791_353_715 + 2_082_844_800; // 2026-10-07 06:15:15 UTC
        let mvhd = bx(b"mvhd", &be32(&[0, since_1904, since_1904, 10_000, 19_524]));
        let matrix = be32(&[0, 0x10000, 0, 0xFFFF_0000, 0, 0, 0, 0, 0x4000_0000]);
        let tkhd = bx(b"tkhd", &[be32(&[0; 6]), vec![0; 16], matrix, be32(&[1920 << 16, 1080 << 16])].concat());
        let mdhd = bx(b"mdhd", &be32(&[0, 0, 0, 90_000, 172_500]));
        let hdlr = bx(b"hdlr", &[be32(&[0, 0]), b"vide".to_vec(), vec![0; 12]].concat());
        let stts = bx(b"stts", &be32(&[0, 3, 100, 1500, 4, 1536, 15, 1500]));
        let mdia = bx(b"mdia", &[mdhd, hdlr, bx(b"minf", &bx(b"stbl", &stts))].concat());
        let trak = bx(b"trak", &[tkhd, mdia].concat());
        let key = |name: &str| [&(8 + name.len() as u32).to_be_bytes()[..], b"mdta", name.as_bytes()].concat();
        let keys = bx(b"keys", &[be32(&[0, 2]), key("com.android.version"), key("com.oplus.product.model")].concat());
        let item = |i: u32, text: &str| bx(&i.to_be_bytes(), &bx(b"data", &[be32(&[1, 0]), text.as_bytes().to_vec()].concat()));
        let ilst = bx(b"ilst", &[item(1, "16"), item(2, "OnePlus Nord 3 5G")].concat());
        let meta = bx(b"meta", &[bx(b"hdlr", &[0; 25]), keys, ilst].concat());
        [mvhd, meta, trak].concat()
    }

    #[test]
    fn reads_a_phone_video() {
        let v = parse(&phone_moov()).unwrap();
        assert_eq!((v.duration, v.width, v.height), (1.9524, Some(1080), Some(1920)), "turned a quarter: portrait");
        assert!((v.fps.unwrap() - 60.0).abs() < 1e-9, "{:?}", v.fps);
        assert_eq!(v.camera.as_deref(), Some("OnePlus Nord 3 5G"));
        // UTC turned local: the same wall time this PC's own conversion gives.
        assert_eq!(v.created, dates::local(1_791_353_715));
    }

    #[test]
    fn a_nikon_keeps_its_own_local_time() {
        let tag = |id: u32, text: &str| [be32(&[id]), ((2u32 << 16) | text.len() as u32).to_be_bytes().to_vec(), text.as_bytes().to_vec()].concat();
        let tags = [tag(1, "NIKON CORPORATION\0"), tag(2, "NIKON D750\0\0\0"), tag(0x11, "2026:08:18 20:57:31\0")].concat();
        let udta = bx(b"udta", &bx(b"NCDT", &bx(b"NCTG", &tags)));
        let moov = [bx(b"mvhd", &be32(&[0, 3_869_938_651, 0, 30_000, 537_537])), udta].concat();
        let v = parse(&moov).unwrap();
        assert_eq!((v.camera.as_deref(), v.created.as_deref()), (Some("NIKON D750"), Some("2026-08-18 20:57:31")));
        assert!((v.duration - 17.9179).abs() < 1e-3);
    }

    /// The moov is found past the video data, 64-bit sizes too; a file without one has no details.
    #[test]
    fn finds_moov_after_the_data() {
        let dir = std::env::temp_dir().join(format!("index-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.mp4");
        let big_mdat = [be32(&[1]), b"mdat".to_vec(), (16u64 + 1000).to_be_bytes().to_vec(), vec![7; 1000]].concat();
        std::fs::write(&file, [bx(b"ftyp", b"isom"), big_mdat, bx(b"moov", &phone_moov())].concat()).unwrap();
        let found = info(&file);
        std::fs::write(&file, bx(b"ftyp", b"isom")).unwrap();
        let none = info(&file);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.unwrap().camera.as_deref(), Some("OnePlus Nord 3 5G"));
        assert!(none.is_none());
    }

    /// VIDEO_SAMPLES=<folder or video>: each video's details and how long they and a picture take.
    #[test]
    #[ignore]
    fn real_videos() {
        let dir = std::path::PathBuf::from(std::env::var("VIDEO_SAMPLES").expect("VIDEO_SAMPLES"));
        let files = if dir.is_file() { vec![dir] } else { std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect() };
        for file in files {
            let t = std::time::Instant::now();
            let v = info(&file);
            let read = t.elapsed();
            let t = std::time::Instant::now();
            let pic = picture(&file);
            println!(
                "{:?}: {v:?} in {read:?}; picture {:?} in {:?}",
                file.file_name().unwrap(),
                pic.as_ref().map(|p| jpeg::size(p)).map_err(|e| e.to_string()),
                t.elapsed()
            );
        }
    }
}
