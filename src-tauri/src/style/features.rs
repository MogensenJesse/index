//! What My Style knows about a photo as it was before anyone edited it: its light and colour, and what the camera
//! recorded. A DNG's own preview shows its edited look once Camera Raw has saved it, so the unedited picture comes from
//! the raw file it was converted from (its camera JPEG), which Index's convert keeps in `Originals`.
use std::path::{Path, PathBuf};

use super::clip;
use crate::{fs, tiff};

/// Long edge of the picture the light numbers are measured on.
const SIDE: usize = 256;
/// Name endings of the DNGs Camera Raw makes from a raw file: merges, Enhanced copies and duplicates.
const MADE_FROM: &[&str] = &["hdr", "pano", "enhanced", "nr", "sr", "copy", "edit"];
/// How many numbers `read` gives: `light`'s, then `camera`'s.
pub const LIGHT: usize = 32;
pub const CAMERA: usize = 11;
pub const LEN: usize = LIGHT + CAMERA;

/// A photo before it was edited: where that came from, the model's picture of it, and its numbers.
pub struct Before {
    pub source: PathBuf,
    pub picture: Vec<u8>,
    pub features: Vec<f32>,
    /// What the camera recorded, from `source`.
    pub exif: tiff::Exif,
}

/// The file that shows `photo` unedited: a raw file itself (its camera JPEG never changes), a DNG's original raw file
/// (in `Originals` or next to it, by name without "-HDR", "-Enhanced-NR" and the like), or an unedited DNG itself.
/// None for an edited DNG whose original isn't here. Online-only files don't count: reading them downloads them.
pub fn before(photo: &Path, edited: bool) -> Option<PathBuf> {
    if fs::is_raw(photo) {
        return Some(photo.to_path_buf());
    }
    let dir = photo.parent()?;
    let stem = photo.file_stem()?.to_string_lossy().into_owned();
    let original = [stem.clone(), base_name(&stem)]
        .iter()
        .flat_map(|name| [dir.join(crate::convert::ORIGINALS), dir.to_path_buf()].map(|d| d.join(name)))
        .flat_map(|p| fs::RAW_EXT.iter().map(move |e| p.with_extension(e)))
        .find(|p| p.is_file() && fs::is_local(p));
    original.or_else(|| (!edited && fs::ext(photo) == "dng").then(|| photo.to_path_buf()))
}

/// "20190704_0031" from "20190704_0031-HDR-Pano" or "20190704_0031-Enhanced-NR-2".
fn base_name(stem: &str) -> String {
    let mut base = stem;
    while let Some((head, tail)) = base.rsplit_once('-') {
        let word = |w: &str| MADE_FROM.contains(&w.to_ascii_lowercase().as_str());
        let counter = tail.chars().all(|c| c.is_ascii_digit()) && head.rsplit_once('-').is_some_and(|(_, w)| word(w));
        if !(word(tail) || counter) {
            break;
        }
        base = head;
    }
    base.to_string()
}

/// Reads the photo before it was edited (see `before`).
pub fn read(photo: &Path, edited: bool) -> Result<Before, String> {
    let source = before(photo, edited).ok_or("its unedited original isn't on this PC")?;
    let info = tiff::info(&source, false).map_err(|e| e.to_string())?;
    let jpeg = tiff::jpeg(&source, SIDE as u32).map_err(|e| e.to_string())?;
    let shot = tiff::shot(&source).unwrap_or_default();
    let (px, w, h) = clip::upright_rgb(&jpeg, info.orientation, SIDE, false)?;
    let mut features = light(&px, w, h);
    features.extend(camera(&info.exif, &shot));
    Ok(Before { picture: clip::input(&jpeg, info.orientation)?, source, features, exif: info.exif })
}

/// sRGB 0–255 to linear light.
fn linear(v: u8) -> f32 {
    let c = v as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// How bright, contrasty and coloured the picture is (`LIGHT` numbers), measured on its sRGB values as you see them.
fn light(px: &[u8], w: usize, h: usize) -> Vec<f32> {
    let n = w * h;
    let lum: Vec<f32> = px.chunks_exact(3).map(|p| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0).collect();
    let mut sorted = lum.clone();
    sorted.sort_by(f32::total_cmp);
    let pct = |q: f32| sorted[((n - 1) as f32 * q) as usize];
    let mean = lum.iter().sum::<f32>() / n as f32;
    let spread = (lum.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / n as f32).sqrt();
    let share = |f: &dyn Fn(usize) -> bool| (0..n).filter(|&i| f(i)).count() as f32 / n as f32;
    let mut out = vec![pct(0.01), pct(0.05), pct(0.25), pct(0.5), pct(0.75), pct(0.95), pct(0.99), mean, spread];
    out.push(share(&|i| lum[i] < 2.0 / 255.0));
    out.push(share(&|i| px[i * 3..i * 3 + 3].iter().any(|&c| c >= 250)));
    out.extend((0..8).map(|b| share(&|i| (lum[i] * 8.0).min(7.0) as usize == b)));
    // Colour cast in linear light, overall and in the brightest and darkest parts (window light against lamps).
    let cast = |pick: &dyn Fn(usize) -> bool| {
        let (mut r, mut g, mut b) = (1e-4f32, 1e-4f32, 1e-4f32);
        for i in (0..n).filter(|&i| pick(i)) {
            r += linear(px[i * 3]);
            g += linear(px[i * 3 + 1]);
            b += linear(px[i * 3 + 2]);
        }
        [(r / g).ln(), (b / g).ln()]
    };
    let (high, low) = (pct(0.9), pct(0.3));
    out.extend(cast(&|_| true));
    out.extend(cast(&|i| lum[i] >= high));
    out.extend(cast(&|i| lum[i] <= low));
    let sat: Vec<f32> = px
        .chunks_exact(3)
        .map(|p| {
            let (max, min) = (*p.iter().max().unwrap() as f32, *p.iter().min().unwrap() as f32);
            if max > 0.0 { (max - min) / max } else { 0.0 }
        })
        .collect();
    let mut sat_sorted = sat.clone();
    sat_sorted.sort_by(f32::total_cmp);
    out.push(sat.iter().sum::<f32>() / n as f32);
    out.push(sat_sorted[((n - 1) as f32 * 0.9) as usize]);
    // Where the light is: middle third, outer ring, top and bottom quarter.
    let region = |inside: &dyn Fn(usize, usize) -> bool| {
        let (mut sum, mut count) = (0.0f32, 0usize);
        for y in 0..h {
            for x in (0..w).filter(|&x| inside(x, y)) {
                sum += lum[y * w + x];
                count += 1;
            }
        }
        if count == 0 { mean } else { sum / count as f32 }
    };
    out.push(region(&|x, y| x >= w / 3 && x < 2 * w / 3 && y >= h / 3 && y < 2 * h / 3));
    out.push(region(&|x, y| x < w / 8 || x >= w - w / 8 || y < h / 8 || y >= h - h / 8));
    out.push(region(&|_, y| y < h / 4));
    out.push(region(&|_, y| y >= h - h / 4));
    // Local contrast: how much neighbouring pixels differ.
    let detail = (0..h).flat_map(|y| (1..w).map(move |x| (y, x))).map(|(y, x)| (lum[y * w + x] - lum[y * w + x - 1]).abs()).sum::<f32>();
    out.push(detail / (h * (w - 1)).max(1) as f32);
    out
}

/// What the camera recorded (`CAMERA` numbers); NaN where it didn't say, which the model reads as "usual". The last
/// two are the camera's white balance gains (log red, log blue), which My Style turns into Camera Raw's as-shot.
fn camera(exif: &tiff::Exif, shot: &tiff::Shot) -> Vec<f32> {
    let log2 = |v: Option<f64>| v.filter(|v| *v > 0.0).map_or(f32::NAN, |v| v.log2() as f32);
    let ev100 = match (exif.aperture, exif.shutter, exif.iso) {
        (Some(n), Some(t), Some(iso)) if n > 0.0 && t > 0.0 && iso > 0 => ((n * n / t).log2() - (iso as f64 / 100.0).log2()) as f32,
        _ => f32::NAN,
    };
    let hour = exif.created.as_deref().and_then(|c| c.get(11..13)?.parse::<f32>().ok());
    let turn = hour.map(|h| h / 24.0 * std::f32::consts::TAU);
    let (r, b) = shot.wb.map_or((f32::NAN, f32::NAN), |(r, b)| ((r as f32).ln(), (b as f32).ln()));
    vec![
        ev100,
        exif.compensation.map_or(f32::NAN, |c| c as f32),
        log2(exif.iso.map(f64::from)),
        log2(exif.shutter),
        log2(exif.aperture),
        log2(exif.focal_length),
        shot.flash as u8 as f32,
        turn.map_or(f32::NAN, f32::sin),
        turn.map_or(f32::NAN, f32::cos),
        r,
        b,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn originals_are_found_by_their_name() {
        assert_eq!(base_name("20190704_0031-HDR-Pano"), "20190704_0031");
        assert_eq!(base_name("20260818_0005-Enhanced-NR-2"), "20260818_0005");
        assert_eq!(base_name("20250710_0006-copy"), "20250710_0006");
        assert_eq!(base_name("IMG-2034"), "IMG-2034", "a number alone isn't a suffix");
        assert_eq!(base_name("house-front"), "house-front");

        let dir = std::env::temp_dir().join(format!("index-before-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Originals")).unwrap();
        for f in ["a.dng", "Originals/a.NEF", "b-HDR.dng", "b.NEF", "c.dng", "d.NEF"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let found = |name: &str, edited| before(&dir.join(name), edited).map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().to_lowercase());
        assert_eq!(found("a.dng", true).as_deref(), Some(r"originals\a.nef"));
        assert_eq!(found("b-HDR.dng", true).as_deref(), Some("b.nef"));
        assert_eq!(found("c.dng", true), None, "edited, and no original");
        assert_eq!(found("c.dng", false).as_deref(), Some("c.dng"), "unedited: its own preview is unedited");
        assert_eq!(found("d.NEF", true).as_deref(), Some("d.nef"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn light_numbers_follow_the_picture() {
        let (w, h) = (64, 48);
        let picture = |f: &dyn Fn(usize, usize) -> [u8; 3]| -> Vec<u8> { (0..w * h).flat_map(|i| f(i % w, i / w)).collect() };
        let dark = light(&picture(&|_, _| [30, 30, 30]), w, h);
        let bright = light(&picture(&|_, _| [220, 220, 220]), w, h);
        let warm = light(&picture(&|_, _| [200, 150, 100]), w, h);
        let sky = light(&picture(&|_, y| if y < h / 4 { [250, 250, 255] } else { [60, 60, 60] }), w, h);
        assert_eq!(dark.len(), LIGHT);
        assert!(bright[7] > dark[7] + 0.5, "mean");
        assert!(warm[19] > 0.3 && warm[20] < -0.3, "warm: more red, less blue: {:?}", &warm[19..21]);
        assert!(sky[29] > sky[30] + 0.5, "the top is brighter than the bottom");
        assert!(sky[10] > 0.2, "the sky clips");
    }

    #[test]
    fn camera_numbers() {
        let exif = tiff::Exif { aperture: Some(8.0), shutter: Some(1.0 / 125.0), iso: Some(100), created: Some("2026-08-18 18:00:00".into()), ..Default::default() };
        let c = camera(&exif, &tiff::Shot { flash: true, wb: Some((2.0, 1.5)) });
        assert_eq!(c.len(), CAMERA);
        assert!((c[0] - (64.0f32 * 125.0).log2()).abs() < 1e-3, "EV100 at f/8, 1/125 s, ISO 100");
        assert_eq!(c[6], 1.0);
        assert!((c[7] + 1.0).abs() < 1e-5, "18:00 is three quarters round the clock");
        assert!(c[1].is_nan(), "no compensation recorded");
        assert!((c[9] - 2.0f32.ln()).abs() < 1e-6);
    }
}
