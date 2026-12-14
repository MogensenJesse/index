use std::time::Instant;

use super::*;

/// Learn, Apply, Clean and Reset on copies of a real DNG (with its raw original) and raw file, with the image model;
/// skipped where any is missing.
#[test]
#[ignore = "needs the image model and the QSync test photos"]
fn learns_applies_and_forgets_on_copies() {
    let home = PathBuf::from(std::env::var("USERPROFILE").unwrap());
    let raw = home.join(r"Pictures\test\dng");
    let (dng, original) = (raw.join("20260818_0018.dng"), raw.join(r"Originals\20260818_0018.NEF"));
    let nef = home.join(r"Pictures\test\raw\20260420_0139.NEF");
    let dir = std::env::temp_dir().join(format!("index-style-{}", std::process::id()));
    let dirs = Dirs { memory: dir.join("settings").join("style.json"), models: dir.join("models") };
    if clip::find(&dirs.models).is_none() || ![&dng, &original, &nef].iter().all(|p| p.is_file() && fs::is_local(p)) {
        return eprintln!("skipped: needs the image model and the photos on this PC");
    }
    let photos = dir.join("photos");
    std::fs::create_dir_all(photos.join("Originals")).unwrap();
    let copy = |from: &Path, to: PathBuf| {
        std::fs::copy(from, &to).unwrap();
        to
    };
    let dng = copy(&dng, photos.join("20260818_0018.dng"));
    copy(&original, photos.join(r"Originals\20260818_0018.NEF"));
    let nef = copy(&nef, photos.join("20260420_0139.NEF"));
    // The DNG becomes an edit with a look of its own; the NEF has no sidecar, so it's unedited.
    let look = vec![Prop::Attr("crs:Exposure2012".into(), "+0.85".into()), Prop::Attr("crs:CropTop".into(), "0.2".into())];
    xmp::update(&dng, |x| xmp::paste(x, &look, &["Basic tone".into(), "Crop".into()])).unwrap();
    let steps = std::cell::RefCell::new(Vec::new());
    let s = |cmd: &str, paths: &[&Path]| {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        run(cmd, &paths, &dirs, &AtomicBool::new(false), &|step| steps.borrow_mut().push(step)).unwrap()
    };

    let learned = s("learn", &[&photos]);
    assert!(learned.ends_with("Learned 1 edited photo(s) (1 in memory)."), "{learned}");
    let shown: Vec<String> = steps.take().into_iter().map(|p| format!("{} {}/{}", p.text, p.done, p.total)).collect();
    assert_eq!(shown, ["Loading the image model… 0/0", "Learning · 0 of 1 0/1"], "the progress bar's steps");
    let mem = load(&dirs.memory).unwrap();
    let only = mem.photos.values().next().unwrap();
    assert!(only.usable() && only.time.is_some(), "measured from its raw original, with its capture time");
    assert!(s("learn", &[&photos]).starts_with("Learned 0 "), "an unchanged photo isn't read again");

    let applied = s("apply", &[&nef]);
    assert!(steps.take().iter().any(|p| (p.text.as_str(), p.done, p.total) == ("Applying · 0 of 1", 0, 1)), "counted");
    assert!(applied.contains("20260420_0139.NEF: +0.85 EV") && applied.contains("look of 20260818_0018.dng"), "{applied}");
    let sidecar = std::fs::read_to_string(nef.with_extension("xmp")).unwrap();
    assert!(rules::is_edited(&sidecar) && sidecar.contains("crs:Exposure2012=\"+0.85\""), "{sidecar}");
    assert!(!sidecar.contains("CropTop") && sidecar.contains("crs:HasCrop=\"False\""), "the crop stays with its photo");

    let again = s("apply", &[&nef]);
    assert!(again.contains("look of 20260818_0018.dng, redone") && !again.contains("skip"), "its own untouched output is redone: {again}");
    assert!(s("learn", &[&photos]).starts_with("Learned 0 "), "unreviewed output isn't learned");
    xmp::update(&nef, |x| xmp::paste(x, &[Prop::Attr("crs:Contrast2012".into(), "+10".into())], &["Basic tone".into()])).unwrap();
    assert!(s("apply", &[&nef]).contains("skip 20260420_0139.NEF: already edited"), "never overwrites an edit");
    xmp::update(&nef, |x| rules::keywords_changed(x, &[DENOISE], &[])).unwrap();
    assert!(s("clean", &[&nef, &dng]).ends_with("Removed helper keywords from 1 photo(s)."));
    assert!(!std::fs::read_to_string(nef.with_extension("xmp")).unwrap().contains(DENOISE));
    assert_eq!(info(&dirs).unwrap().learned, 1);
    assert!(s("reset", &[]).starts_with("Forgot 1 learned photo(s)."));
    assert_eq!((info(&dirs).unwrap().learned, load(&dirs.memory).unwrap().applied.len()), (0, 1));
    assert!(dirs.memory.with_extension("json.bak").is_file());
    // A photo only brightened to judge it is no edit: Learn skips it, Apply replaces it. Apply reads the edited photos
    // in the folder first, and says so without sounding like a Learn.
    std::fs::remove_file(nef.with_extension("xmp")).unwrap();
    xmp::update(&nef, |x| xmp::paste(x, &[Prop::Attr("crs:Exposure2012".into(), "+2.00".into())], &["Basic tone".into()])).unwrap();
    assert!(s("learn", &[&nef]).starts_with("Learned 0 "), "not your style");
    let applied = s("apply", &[&nef]);
    assert!(applied.contains("First read the 1 photo(s) you edited in this folder") && applied.ends_with("Applied your style to 1 photo(s)."), "{applied}");
    assert!(applied.contains("look of 20260818_0018.dng, replacing its exposure-only edit"), "{applied}");
    assert!(!applied.lines().any(|l| l.starts_with("Learned")), "the status bar shows the first such line");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A learned photo for tests: random measures but for brightness (`light`), and these settings.
fn photo(n: usize, light: f32, settings: Vec<Prop>) -> Learned {
    let mut s = n as u64 * 7919 + 1;
    let mut features: Vec<f32> = (0..features::LEN).map(|_| noise(&mut s)).collect();
    features[7] = light;
    let mut clip = vec![0.0; 4];
    clip[n % 4] = 1.0;
    let time = Some(format!("2026-08-18 {:02}:{:02}:00", 8 + n / 60, n % 60));
    Learned { path: format!(r"C:\shoot{}\{n}.dng", n % 5), camera: None, lens: None, denoise: false, clip, settings, features, time, hash: String::new() }
}

fn noise(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % 10_000) as f32 / 10_000.0 - 0.5
}

fn vignette(strength: f32) -> Prop {
    let li = format!(
        r#"<rdf:li><rdf:Description crs:What="Correction" crs:CorrectionName="Vignette" crs:LocalExposure2012="{strength}"><crs:CorrectionMasks><rdf:Seq><rdf:li crs:What="Mask/CircularGradient" crs:Top="0"/></rdf:Seq></crs:CorrectionMasks></rdf:Description></rdf:li>"#
    );
    Prop::Elem("crs:MaskGroupBasedCorrections".into(), format!("<crs:MaskGroupBasedCorrections><rdf:Seq>{li}</rdf:Seq></crs:MaskGroupBasedCorrections>"))
}

#[test]
fn predicts_each_photo_and_keeps_the_look() {
    // Darker photos got more exposure and a weaker vignette; every one has the same curve and was left As Shot.
    let edits: Vec<Learned> = (0..200)
        .map(|n| {
            let light = (n % 10) as f32 / 10.0;
            photo(n, light, vec![
                Prop::Attr("crs:Exposure2012".into(), format!("{:+.2}", 1.0 - light)),
                Prop::Attr("crs:Temperature".into(), "5000".into()),
                Prop::Attr("crs:Tint".into(), "0".into()),
                Prop::Attr("crs:WhiteBalance".into(), "As Shot".into()),
                Prop::Elem("crs:ToneCurvePV2012".into(), "<crs:ToneCurvePV2012>curve</crs:ToneCurvePV2012>".into()),
                vignette(-0.5 * light),
            ])
        })
        .collect();
    let all: Vec<&Learned> = edits.iter().collect();
    let m = Model::train(&all, fit_as_shot(&all));
    assert!(m.fit("crs:Exposure2012").unwrap().knn.is_some(), "exposure follows the light");
    assert!(m.targets.iter().any(|(t, _)| t == "Vignette/crs:LocalExposure2012"), "a named mask's strength is learned");

    let dark = photo(999, 0.1, Vec::new());
    let guess = m.predict(&Seen::new(&m, &dark.features, &dark.clip, &dark.camera).x, &dark.clip);
    let like = look(&all, &[], &dark.clip, &|_| 24.0);
    let mut settings = like.settings.clone();
    let shot = as_shot(&m.as_shot, &dark.camera, &dark.features);
    assert!(shot.is_some_and(|(mired, tint)| (mired - 200.0).abs() < 0.5 && tint.abs() < 0.5), "as-shot learned from the As Shot photos");
    let said = with_predictions(&mut settings, &guess, &m, shot).unwrap();
    let ev = number(&settings, "crs:Exposure2012").unwrap();
    assert!((ev - 0.9).abs() < 0.2, "a dark photo gets about +0.9 (the average is +0.55): {said}");
    assert!(said.ends_with(", as shot") && number(&settings, "crs:Temperature").is_none(), "you always left it As Shot: {said}");
    assert!(settings.iter().any(|p| p.name() == "crs:ToneCurvePV2012"), "the look stays");
    let strength = rules::corrections(&settings)[0].1[0].1;
    assert!((strength + 0.05).abs() < 0.1, "a dark photo gets a weak vignette: {strength}");
    // A predicted step from as-shot is written as Custom.
    let mut warmer = settings.clone();
    let mut step = guess.clone();
    step.insert(TEMPERATURE.into(), 20.0);
    assert!(with_predictions(&mut warmer, &step, &m, shot).unwrap().ends_with(", 4550 K"));
    assert_eq!((number(&warmer, "crs:Temperature"), number(&warmer, "crs:Tint")), (Some(4550.0), Some(0.0)));
    assert!(warmer.iter().any(|p| matches!(p, Prop::Attr(n, v) if n == "crs:WhiteBalance" && v == "Custom")));
}

#[test]
fn enough_key_photos_outweigh_the_rest_of_your_work() {
    // Elsewhere you never touched exposure; in this shoot you raised dark photos a lot.
    let elsewhere: Vec<Learned> = (0..100).map(|n| photo(n, (n % 10) as f32 / 10.0, vec![Prop::Attr("crs:Exposure2012".into(), "0".into())])).collect();
    let here: Vec<Learned> = (100..120)
        .map(|n| {
            let light = (n % 10) as f32 / 10.0;
            Learned { path: format!(r"C:\here\{n}.dng"), ..photo(n, light, vec![Prop::Attr("crs:Exposure2012".into(), format!("{:+.2}", 2.0 * (1.0 - light)))]) }
        })
        .collect();
    let elsewhere: Vec<&Learned> = elsewhere.iter().collect();
    let m = Model::train(&elsewhere, fit_as_shot(&elsewhere));
    let dark = photo(999, 0.1, Vec::new());
    let seen = Seen::new(&m, &dark.features, &dark.clip, &dark.camera);
    let ev = |keys: &[Learned]| guess(&m, &seen, &key_photos(&m, &keys.iter().collect::<Vec<_>>()), &BTreeMap::new())["crs:Exposure2012"];
    assert!(ev(&[]).abs() < 0.01, "no key photos: your usual 0");
    assert!(ev(&here[..3]) > 0.3, "a few key photos pull it up: {}", ev(&here[..3]));
    assert!(ev(&here) > 0.8, "enough of them decide it (they average +1.1): {}", ev(&here));
}

#[test]
fn key_photos_in_the_same_light_set_its_temperature() {
    // The camera's as-shot white balance follows its red gain: 200 mired + 300 per unit, so -0.3 is daylight
    // (110 mired) and 0.4 tungsten (320 mired).
    let lit = |n: usize, red: f32, settings: Vec<Prop>| {
        let mut p = photo(n, 0.5, settings);
        p.features[features::LIGHT + 9] = red;
        p
    };
    let wb = |mired: f32, how: &str| {
        let kelvin = Prop::Attr("crs:Temperature".into(), format!("{:.0}", 1e6 / mired));
        vec![kelvin, Prop::Attr("crs:Tint".into(), "0".into()), Prop::Attr("crs:WhiteBalance".into(), how.into())]
    };
    let shots: Vec<Learned> = (0..40).map(|n| lit(n, n as f32 / 40.0 - 0.5, wb(200.0 + 300.0 * (n as f32 / 40.0 - 0.5), "As Shot"))).collect();
    let shots: Vec<&Learned> = shots.iter().collect();
    let m = Model::train(&shots, fit_as_shot(&shots));
    // In this shoot you warmed daylight photos by 20 mired and the one under tungsten by 80.
    let here: Vec<Learned> = (100..115)
        .map(|n| lit(n, -0.3, wb(110.0 - 20.0, "Custom")))
        .chain([lit(200, 0.4, wb(320.0 - 80.0, "Custom"))])
        .map(|l| Learned { path: format!(r"C:\here\{}", name(Path::new(&l.path))), ..l })
        .collect();
    let keys = key_photos(&m, &here.iter().collect::<Vec<_>>());
    let step = |red: f32| {
        let p = lit(999, red, Vec::new());
        guess(&m, &Seen::new(&m, &p.features, &p.clip, &p.camera), &keys, &BTreeMap::new())[TEMPERATURE]
    };
    assert!((step(0.38) + 80.0).abs() < 1.0, "tungsten: your one tungsten edit decides: {}", step(0.38));
    assert!((step(-0.28) + 20.0).abs() < 1.0, "daylight: your daylight edits: {}", step(-0.28));
    assert!((-79.0..=-20.0).contains(&step(0.1)), "no key photo in that light: all of them count: {}", step(0.1));
}

#[test]
fn key_photos_choose_the_look() {
    let warm = |n| photo(n, 0.5, vec![Prop::Attr("crs:Saturation".into(), "0".into()), Prop::Attr("crs:SplitToningShadowHue".into(), "40".into())]);
    let cool = |n| photo(n, 0.5, vec![Prop::Attr("crs:Saturation".into(), "0".into()), Prop::Attr("crs:SplitToningShadowHue".into(), "220".into())]);
    let (a, b, c) = (warm(1), cool(2), cool(3));
    let all = [&a, &b, &c];
    assert_ne!(look(&all, &[&a, &b, &c], &[0.0; 4], &|_| 1.0).path, a.path, "the commonest look among key photos");
    assert_eq!(look(&all, &[&a, &b], &[0.0; 4], &|l: &Learned| if l.path == a.path { 0.0 } else { 5.0 }).path, a.path, "a tie: nearest in time");
    // No key photos: the content most like it votes.
    assert_ne!(look(&all, &[], &[0.0, 0.5, 0.6, 0.6], &|_| 24.0).path, a.path, "two cool photos outvote a slightly less alike warm one");
    assert_eq!(look(&all, &[], &a.clip, &|_| 24.0).path, a.path, "but not the same picture");
}

#[test]
fn memory_from_before_index_measured_photos_is_relearned() {
    let old = r#"{"photos":{"c:\\a.dng":{"path":"C:\\a.dng","camera":null,"lens":null,"denoise":false,"clip":[1.0],"settings":[]}},"applied":{}}"#;
    let dir = std::env::temp_dir().join(format!("index-style-mem-{}", std::process::id()));
    let dirs = Dirs { memory: dir.join("style.json"), models: dir.join("models") };
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&dirs.memory, old).unwrap();
    let mut mem = load(&dirs.memory).unwrap();
    assert!(!mem.photos.values().next().unwrap().usable());
    assert_eq!(info(&dirs).unwrap().learned, 0, "counts only what Apply can use");
    mem.photos.insert("c:\\b.dng".into(), photo(1, 0.5, vec![Prop::Attr("crs:Contrast2012".into(), "+10".into())]));
    assert!(!photo(2, 0.5, vec![Prop::Attr("crs:Exposure2012".into(), "+2.00".into())]).usable(), "an exposure change alone isn't your style");
    save(&dirs.memory, &mem).unwrap();
    let again = load(&dirs.memory).unwrap();
    assert!(again.photos["c:\\b.dng"].usable() && again.photos["c:\\b.dng"].time.is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn settings_hash_tells_settings_apart() {
    let a = |v: &str| vec![Prop::Attr("crs:Exposure2012".into(), v.into())];
    assert_eq!((hash(&a("+1")), hash(&a("+1")).len()), (hash(&a("+1")), 16));
    assert_ne!(hash(&a("+1")), hash(&a("+2")));
    assert_ne!(hash(&[Prop::Attr("a".into(), "bc".into())]), hash(&[Prop::Attr("ab".into(), "c".into())]));
}

/// Learns `$STYLE_LEARN` (a folder, read only) into a temp memory and applies it to the photos in `$STYLE_APPLY`
/// (copies), printing the report and times. `cargo test real_folders -- --ignored --nocapture`
#[test]
#[ignore]
fn real_folders() {
    let (Some(learn), Some(apply)) = (std::env::var_os("STYLE_LEARN"), std::env::var_os("STYLE_APPLY")) else { return };
    let dir = std::env::temp_dir().join(format!("index-style-real-{}", std::process::id()));
    let models = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join(r"com.jessemogensen.index\models");
    // `$STYLE_MEMORY` to start from (and keep) a memory of your own.
    let dirs = Dirs { memory: std::env::var_os("STYLE_MEMORY").map_or(dir.join("style.json"), PathBuf::from), models };
    for (cmd, path) in [("learn", learn), ("apply", apply)] {
        let start = Instant::now();
        let report = run(cmd, &[path.to_string_lossy().into_owned()], &dirs, &AtomicBool::new(false), &|_| ()).unwrap();
        eprintln!("{report}\n{cmd}: {:.1} s", start.elapsed().as_secs_f64());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// How well My Style predicts your own edits. Learns `$STYLE_EVAL` (folders, read only, split by `;`) into `$STYLE_EVAL_MEMORY`
/// (kept, so the next run reads only what changed), then predicts each folder from all the others: without key
/// photos, and with 3, 10 or half of its photos as key photos (five draws; the other half is graded). Prints the
/// average miss per slider. `cargo test --release --lib evaluate_on_library -- --ignored --nocapture`
#[test]
#[ignore]
fn evaluate_on_library() {
    let (Some(folder), Some(memory)) = (std::env::var_os("STYLE_EVAL"), std::env::var_os("STYLE_EVAL_MEMORY")) else { return };
    let models = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join(r"com.jessemogensen.index\models");
    let dirs = Dirs { memory: memory.into(), models };
    let start = Instant::now();
    let report = run("learn", &folder.to_string_lossy().split(';').map(str::to_string).collect::<Vec<_>>(), &dirs, &AtomicBool::new(false), &|_| ()).unwrap();
    let mut skips: BTreeMap<String, usize> = BTreeMap::new();
    for l in report.lines().filter_map(|l| l.strip_prefix("skip ")) {
        *skips.entry(l.split_once(": ").map_or(l, |(_, why)| why).to_string()).or_default() += 1;
    }
    eprintln!("{}\nskipped: {skips:?}\nlearn: {:.1} s", report.lines().rev().take(2).collect::<Vec<_>>().join("\n"), start.elapsed().as_secs_f64());

    let mem = load(&dirs.memory).unwrap();
    let mut rows: Vec<&Learned> = mem.photos.values().filter(|l| l.usable()).collect();
    rows.sort_by_key(|l| l.time.clone());
    let measured: Vec<&Learned> = mem.photos.values().filter(|l| l.measured()).collect();
    let shots = fit_as_shot(&measured);
    for (camera, [m, t]) in &shots {
        let shot: Vec<&&Learned> = measured.iter().filter(|l| l.camera == *camera && white_balance(l) == Some("As Shot")).collect();
        let miss = |w: &Vec<f32>, name: &str, f: &dyn Fn(f32) -> f32| {
            let v: Vec<f32> = shot.iter().filter_map(|l| Some((predict::linear(w, &gains(&l.features)?) - f(number(&l.settings, name)?)).abs())).collect();
            v.iter().sum::<f32>() / v.len().max(1) as f32
        };
        eprintln!("as-shot from {camera:?}'s gains: miss {:.2} mired, {:.2} tint on {} photos left As Shot", miss(m, TEMPERATURE, &|k| 1e6 / k), miss(t, TINT, &|t| t), shot.len());
    }

    const COLS: [&str; 6] = ["usual", "nearest", "model", "+3 keys", "+10 keys", "+half keys"];
    let mut by_folder: BTreeMap<&Path, Vec<usize>> = BTreeMap::new();
    for (i, l) in rows.iter().enumerate() {
        by_folder.entry(l.folder()).or_default().push(i);
    }
    let mut miss: BTreeMap<String, [Vec<f32>; 6]> = BTreeMap::new();
    let mut seed = 42u64;
    for (f, idx) in &by_folder {
        if idx.len() < 10 {
            eprintln!("not graded (too few photos): {} ({})", f.display(), idx.len());
            continue;
        }
        let train: Vec<&Learned> = rows.iter().copied().filter(|l| l.folder() != *f).collect();
        if train.is_empty() {
            continue; // nothing else to predict it from
        }
        let m = Model::train(&train, shots.clone());
        let dot = |a: &Learned, b: &Learned| a.clip.iter().zip(&b.clip).map(|(x, y)| x * y).sum::<f32>();
        // Five draws of which photos were edited first, so one lucky pick doesn't decide.
        for _ in 0..5 {
            let mut order = idx.clone();
            for i in (1..order.len()).rev() {
                let j = (noise(&mut seed) + 0.5).clamp(0.0, 0.9999) * (i + 1) as f32;
                order.swap(i, j as usize);
            }
            let half = order.len() / 2;
            let keys = |n: usize| key_photos(&m, &order[..n.min(half)].iter().map(|&i| rows[i]).collect::<Vec<_>>());
            let (k3, k10, kh) = (keys(3), keys(10), keys(half));
            for &e in &order[half..] {
                let truth = m.values(rows[e]);
                let seen = Seen::new(&m, &rows[e].features, &rows[e].clip, &rows[e].camera);
                // Today's Apply copies the nearest photo's own values (white balance as it was, not as a step); now it
                // can keep its look's.
                let near = train.iter().max_by(|a, b| dot(a, rows[e]).total_cmp(&dot(b, rows[e]))).unwrap();
                let nearest = values(near);
                let look = m.values(near);
                let guesses = [guess(&m, &seen, &[], &look), guess(&m, &seen, &k3, &look), guess(&m, &seen, &k10, &look), guess(&m, &seen, &kh, &look)];
                let raw = values(rows[e]);
                for (t, fit) in &m.targets {
                    let Some(&y) = truth.get(t) else { continue };
                    let row = miss.entry(t.clone()).or_default();
                    row[0].push((fit.usual - y).abs());
                    if let (Some(n), Some(r)) = (nearest.get(t), raw.get(t)) {
                        row[1].push((n - r).abs());
                    }
                    for (c, g) in guesses.iter().enumerate() {
                        row[2 + c].push((g[t] - y).abs());
                    }
                }
            }
        }
    }
    let n = miss.get("crs:Exposure2012").map_or(0, |m| m[2].len());
    eprintln!("\nAverage miss (EV for exposure, mired for temperature, slider units otherwise) over {n} gradings, each photo predicted from the other folders:");
    eprintln!("{:<38}{:>5}{}", "", "n", COLS.iter().map(|c| format!("{c:>12}")).collect::<String>());
    for (t, m) in &miss {
        let avg = |v: &Vec<f32>| if v.is_empty() { "-".to_string() } else { format!("{:.3}", v.iter().sum::<f32>() / v.len() as f32) };
        eprintln!("{t:<38}{:>5}{}", m[2].len(), m.iter().map(|v| format!("{:>12}", avg(v))).collect::<String>());
    }
    eprintln!("\nWhole library, as Learn reports it: {}", typical_miss(&mem).unwrap_or_default());
    let whole = Model::train(&rows, shots);
    for (t, fit) in &whole.targets {
        let how = if whole.follows_look.contains(t) { "the look's".into() } else { fit.knn.map_or("usual".into(), |b| format!("k-NN share {b:.2}")) };
        eprintln!("  {t:<38} {how:<16} miss {:.3}", fit.miss);
    }
}

/// Times training on the memory in `$STYLE_BENCH_MEMORY` (read only), as it is and grown five times with jittered
/// copies, as a library of a few thousand photos would be. `cargo test --release --lib bench_train -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_train() {
    let Some(memory) = std::env::var_os("STYLE_BENCH_MEMORY") else { return };
    let mem = load(Path::new(&memory)).unwrap();
    let rows: Vec<&Learned> = mem.photos.values().filter(|l| l.usable()).collect();
    let shots = fit_as_shot(&mem.photos.values().collect::<Vec<_>>());
    let start = Instant::now();
    Model::train(&rows, shots.clone());
    eprintln!("train on {}: {:.2?}", rows.len(), start.elapsed());
    let mut seed = 7u64;
    let grown: Vec<Learned> = (0..5)
        .flat_map(|k| rows.iter().map(move |l| (k, *l)))
        .map(|(k, l)| {
            let mut c = l.clone();
            c.path = format!("{}-{k}", l.path);
            c.features.iter_mut().for_each(|f| *f += noise(&mut seed) * 0.01);
            c.clip.iter_mut().for_each(|f| *f += noise(&mut seed) * 0.01);
            c
        })
        .collect();
    let grown: Vec<&Learned> = grown.iter().collect();
    let start = Instant::now();
    Model::train(&grown, shots);
    eprintln!("train on {}: {:.2?}", grown.len(), start.elapsed());
}
