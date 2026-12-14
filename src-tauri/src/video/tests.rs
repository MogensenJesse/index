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
        let pic = picture(&file, 512);
        println!(
            "{:?}: {v:?} in {read:?}; picture {:?} in {:?}",
            file.file_name().unwrap(),
            pic.as_ref().map(|p| jpeg::size(p)).map_err(|e| e.to_string()),
            t.elapsed()
        );
    }
}
