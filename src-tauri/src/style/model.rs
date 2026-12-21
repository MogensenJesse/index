//! What My Style predicts per photo and how: the model trained on your edits (sliders, white balance as a step from
//! the camera's as-shot, named masks' strengths), the look a photo gets, and writing the predictions into it.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::predict::{self, Library};
use super::{Learned, Memory, features, hash, rules};
use crate::xmp::{self, Prop};

/// The sliders predicted for each photo (their ranges are xmp::SLIDERS'). Temperature is predicted in mired (a million
/// over kelvin), where equal steps look equally big.
pub(super) const SLIDERS: &[&str] = &[
    "crs:Exposure2012",
    "crs:Contrast2012",
    "crs:Highlights2012",
    "crs:Shadows2012",
    "crs:Whites2012",
    "crs:Blacks2012",
    "crs:Temperature",
    "crs:Tint",
    "crs:Texture",
    "crs:Clarity2012",
    "crs:Dehaze",
    "crs:Vibrance",
    "crs:Saturation",
];
pub(super) const TEMPERATURE: &str = "crs:Temperature";
pub(super) const TINT: &str = "crs:Tint";
/// How much alike content counts in finding similar photos, against how alike their light and colour are.
pub(super) const CLIP_WEIGHT: f32 = 2.0;
/// Learned photos that vote on the look when the folder has no edited photos.
pub(super) const LOOK_VOTERS: usize = 7;
/// Photos whose camera white balance is this close (mired) are taken to be in the same light: tungsten at 3100 K and
/// 2900 K, but not tungsten at 3100 K and mixed light at 3750 K.
pub(super) const SAME_LIGHT: f32 = 30.0;

/// Everything predicted per photo, trained on learned photos.
pub(super) struct Model {
    pub(super) lib: Library,
    pub(super) clips: Vec<Vec<f32>>,
    pub(super) targets: Vec<(String, predict::Slider)>,
    pub(super) as_shot: AsShot,
    /// Sliders where the look's own value beat any prediction when testing on your edits (as Dehaze can).
    pub(super) follows_look: BTreeSet<String>,
}

/// Per camera: Camera Raw's as-shot temperature (mired) and tint from the camera's red and blue gains, fitted on the
/// photos you left As Shot. White balance is predicted as the step from there, which follows the light far better
/// than the temperature itself.
pub(super) type AsShot = BTreeMap<Option<String>, [Vec<f32>; 2]>;

impl Model {
    pub(super) fn train(photos: &[&Learned], as_shot: AsShot) -> Model {
        let mut rows: Vec<&Learned> = photos.to_vec();
        rows.sort_by_key(|l| l.time.clone());
        let vals: Vec<BTreeMap<String, f32>> = rows.iter().map(|l| target_values(l, &as_shot)).collect();
        let clips: Vec<Vec<f32>> = rows.iter().map(|l| l.clip.clone()).collect();
        // A folder is a shoot: cross-validation holds out whole folders.
        let mut folders: Vec<&Path> = Vec::new();
        let shoot: Vec<usize> = rows
            .iter()
            .map(|l| folders.iter().position(|f| *f == l.folder()).unwrap_or_else(|| {
                folders.push(l.folder());
                folders.len() - 1
            }))
            .collect();
        let lib = Library::new(&rows.iter().map(|l| l.features.clone()).collect::<Vec<_>>(), &clips, CLIP_WEIGHT, &shoot);
        let targets: Vec<(String, predict::Slider)> = targets(&vals)
            .into_iter()
            .map(|t| {
                let y: Vec<Option<f32>> = vals.iter().map(|v| v.get(&t).copied()).collect();
                let fit = lib.fit(&y);
                (t, fit)
            })
            .collect();
        // Each photo against the one most like it in content from another shoot, as a look is picked.
        let dot = |a: usize, b: usize| clips[a].iter().zip(&clips[b]).map(|(x, y)| x * y).sum::<f32>();
        let look_of: Vec<Option<usize>> = (0..rows.len())
            .map(|i| (0..rows.len()).filter(|&j| shoot[j] != shoot[i]).map(|j| (j, dot(i, j))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(j, _)| j))
            .collect();
        let follows_look = targets
            .iter()
            .filter(|(t, fit)| {
                let misses: Vec<f32> = (0..rows.len()).filter_map(|i| Some((vals[i].get(t)? - vals[look_of[i]?].get(t)?).abs())).collect();
                t != TEMPERATURE && t != TINT && misses.len() >= predict::MIN_EXAMPLES && misses.iter().sum::<f32>() / (misses.len() as f32) < fit.miss * predict::MARGIN
            })
            .map(|(t, _)| t.clone())
            .collect();
        Model { targets, lib, clips, as_shot, follows_look }
    }

    pub(super) fn values(&self, l: &Learned) -> BTreeMap<String, f32> {
        target_values(l, &self.as_shot)
    }

    /// Predictions for a photo with these measures (`scale`d) and content.
    pub(super) fn predict(&self, x: &[f32], clip: &[f32]) -> BTreeMap<String, f32> {
        let d = self.lib.distances(x, Some((clip, &self.clips)), CLIP_WEIGHT);
        self.targets.iter().map(|(t, fit)| (t.clone(), fit.predict(x, &d))).collect()
    }

    pub(super) fn fit(&self, target: &str) -> Option<&predict::Slider> {
        self.targets.iter().find(|(t, _)| t == target).map(|(_, f)| f)
    }
}

pub(super) fn white_balance(l: &Learned) -> Option<&str> {
    l.settings.iter().find_map(|p| match p {
        Prop::Attr(n, v) if n == "crs:WhiteBalance" => Some(v.as_str()),
        _ => None,
    })
}

/// The camera's gains as `AsShot` reads them: log red, log blue, and their squares and product.
pub(super) fn gains(features: &[f32]) -> Option<Vec<f32>> {
    let (r, b) = (features[features::LIGHT + 9], features[features::LIGHT + 10]);
    (r.is_finite() && b.is_finite()).then(|| vec![r, b, r * r, b * b, r * b])
}

/// From every measured photo left As Shot, your style or not.
pub(super) fn fit_as_shot(rows: &[&Learned]) -> AsShot {
    // Per camera: its gains, as-shot mired and tint.
    let mut by_camera: BTreeMap<_, Vec<(Vec<f32>, f32, f32)>> = BTreeMap::new();
    for l in rows.iter().filter(|l| l.measured() && white_balance(l) == Some("As Shot")) {
        if let (Some(g), Some(k), Some(t)) = (gains(&l.features), number(&l.settings, TEMPERATURE), number(&l.settings, TINT)) {
            by_camera.entry(l.camera.clone()).or_default().push((g, 1e6 / k.max(1.0), t));
        }
    }
    by_camera
        .into_iter()
        .filter(|(_, v)| v.len() >= predict::MIN_EXAMPLES)
        .map(|(camera, v)| {
            let x: Vec<&[f32]> = v.iter().map(|(g, ..)| &g[..]).collect();
            let fit = |y: Vec<f32>| predict::ridge(&x, &y, 1e-4);
            (camera, [fit(v.iter().map(|r| r.1).collect()), fit(v.iter().map(|r| r.2).collect())])
        })
        .collect()
}

/// A photo's as-shot white balance (mired, tint), when its camera's is known.
pub(super) fn as_shot(fits: &AsShot, camera: &Option<String>, features: &[f32]) -> Option<(f32, f32)> {
    let [m, t] = fits.get(camera)?;
    let g = gains(features)?;
    Some((predict::linear(m, &g), predict::linear(t, &g)))
}

/// A learned photo's values as the model predicts them: white balance as the step from as-shot (none when that's
/// unknown).
pub(super) fn target_values(l: &Learned, fits: &AsShot) -> BTreeMap<String, f32> {
    let mut v = values(l);
    match as_shot(fits, &l.camera, &l.features) {
        Some((m, t)) => {
            v.entry(TEMPERATURE.into()).and_modify(|x| *x -= m);
            v.entry(TINT.into()).and_modify(|x| *x -= t);
        }
        None => {
            v.remove(TEMPERATURE);
            v.remove(TINT);
        }
    }
    v
}

/// A photo to predict, as the model reads it.
pub(super) struct Seen {
    pub(super) x: Vec<f32>,
    pub(super) clip: Vec<f32>,
    /// The camera's as-shot white balance (mired), when its camera's is known.
    pub(super) light: Option<f32>,
}

impl Seen {
    pub(super) fn new(m: &Model, features: &[f32], clip: &[f32], camera: &Option<String>) -> Seen {
        Seen { x: m.lib.scale(features), clip: clip.to_vec(), light: as_shot(&m.as_shot, camera, features).map(|(mired, _)| mired) }
    }
    pub(super) fn distance(&self, other: &Seen) -> f32 {
        predict::pair(&self.x, &other.x, &self.clip, &other.clip, CLIP_WEIGHT)
    }
    pub(super) fn lit_like(&self, other: &Seen) -> bool {
        matches!((self.light, other.light), (Some(a), Some(b)) if (a - b).abs() <= SAME_LIGHT)
    }
}

/// A key photo as `guess` uses it: how the model sees it, its values, and what the model would have guessed.
pub(super) type Key = (Seen, BTreeMap<String, f32>, BTreeMap<String, f32>);

pub(super) fn key_photos(m: &Model, keys: &[&Learned]) -> Vec<Key> {
    keys.iter()
        .map(|k| {
            let seen = Seen::new(m, &k.features, &k.clip, &k.camera);
            let g = m.predict(&seen.x, &seen.clip);
            (seen, m.values(k), g)
        })
        .collect()
}

/// The values for `photo`: with enough key photos, those of the key photos most like it (your edits of this shoot
/// beat any model of your other work); otherwise the model's, corrected by its misses on the most alike key photos,
/// or for sliders that follow the look, the `look`'s own. Temperature is set per light: key photos in the same light
/// as `photo` decide it, however few (tint, tested the same way, did worse).
pub(super) fn guess(m: &Model, photo: &Seen, keys: &[Key], look: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    let mut guess = m.predict(&photo.x, &photo.clip);
    for (t, g) in guess.iter_mut() {
        let near = |lit: bool| -> Vec<(f32, f32, f32)> {
            keys.iter()
                .filter(|(k, ..)| !lit || photo.lit_like(k))
                .filter_map(|(k, truth, kg)| Some((*truth.get(t)?, truth[t] - kg.get(t)?, photo.distance(k))))
                .collect()
        };
        let lit = if t == TEMPERATURE { near(true) } else { Vec::new() };
        let near = near(false);
        *g = if !lit.is_empty() {
            predict::like(&lit.iter().map(|&(v, _, d)| (v, d)).collect::<Vec<_>>())
        } else if near.len() >= predict::MIN_EXAMPLES {
            predict::like(&near.iter().map(|&(v, _, d)| (v, d)).collect::<Vec<_>>())
        } else if let Some(v) = look.get(t).filter(|_| m.follows_look.contains(t)) {
            *v
        } else {
            *g + predict::key_correction(&near.iter().map(|&(_, miss, d)| (miss, d)).collect::<Vec<_>>())
        };
    }
    guess
}

/// What's predicted, from the photos' values: every slider, and each strength of your own named masks that's set on
/// enough photos and not always the same.
pub(super) fn targets(vals: &[BTreeMap<String, f32>]) -> Vec<String> {
    let mut masks: BTreeMap<&String, (usize, BTreeSet<u32>)> = BTreeMap::new();
    for (t, v) in vals.iter().flatten() {
        if t.contains('/') && *v != 0.0 {
            let m = masks.entry(t).or_default();
            m.0 += 1;
            m.1.insert(v.to_bits());
        }
    }
    let masks = masks.into_iter().filter(|(_, (n, kinds))| *n >= predict::MIN_EXAMPLES && kinds.len() > 1).map(|(t, _)| t.clone());
    SLIDERS.iter().map(|s| s.to_string()).chain(masks).collect()
}

/// A learned photo's slider values (temperature in mired), and its named masks' strengths as "name/attribute".
pub(super) fn values(l: &Learned) -> BTreeMap<String, f32> {
    let mut out = BTreeMap::new();
    for &s in SLIDERS {
        if let Some(v) = number(&l.settings, s) {
            out.insert(s.to_string(), if s == TEMPERATURE { 1e6 / v.max(1.0) } else { v });
        }
    }
    for (name, strengths) in rules::corrections(&l.settings) {
        // Camera Raw names new masks "Mask 1", "Mask 2"...: those mean something else on each photo.
        let default = name.strip_prefix("Mask ").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
        if !name.is_empty() && !default {
            for (attr, v) in strengths {
                out.entry(format!("{name}/{attr}")).or_insert(v);
            }
        }
    }
    out
}

pub(super) fn number(settings: &[Prop], name: &str) -> Option<f32> {
    settings.iter().find_map(|p| match p {
        Prop::Attr(n, v) if n == name => v.trim_start_matches('+').parse().ok(),
        _ => None,
    })
}

/// Writes the predictions into `settings` (a look) and says the main ones: "+0.35 EV, 5200 K". White balance is the
/// photo's as-shot (`shot`, mired and tint) plus the predicted step; As Shot when the step is nil or as-shot unknown.
pub(super) fn with_predictions(settings: &mut Vec<Prop>, guess: &BTreeMap<String, f32>, m: &Model, shot: Option<(f32, f32)>) -> Result<String, String> {
    let mut set = |name: &str, value: Option<String>| {
        settings.retain(|p| p.name() != name);
        if let Some(v) = value {
            settings.push(Prop::Attr(name.into(), v));
        }
    };
    // Inside Camera Raw's ranges, written as it writes them (xmp::sliders); white balance below.
    let range = |s: &str| xmp::SLIDERS.iter().find(|(n, ..)| Some(*n) == s.strip_prefix("crs:")).map(|&(_, lo, hi)| (lo as f32, hi as f32));
    let mut values: Vec<(String, f64)> = SLIDERS
        .iter()
        .filter(|&&s| s != TEMPERATURE && s != TINT)
        .filter_map(|&s| {
            let (lo, hi) = range(s)?;
            Some((s["crs:".len()..].to_string(), guess.get(s)?.clamp(lo, hi) as f64))
        })
        .collect();
    let step = (guess.get(TEMPERATURE).copied().unwrap_or(0.0), guess.get(TINT).copied().unwrap_or(0.0));
    let kelvin = match (shot, range(TEMPERATURE), range(TINT)) {
        (Some((mired, tint)), Some((lo, hi)), Some((tint_lo, tint_hi))) if step.0.abs() >= 2.0 || step.1.abs() >= 1.0 => {
            let k = (1e6 / (mired + step.0).clamp(1e6 / hi, 1e6 / lo) / 50.0).round() * 50.0;
            values.extend([("Temperature".into(), k as f64), ("Tint".into(), (tint + step.1).clamp(tint_lo, tint_hi) as f64)]);
            Some(k)
        }
        _ => {
            set(TEMPERATURE, None);
            set(TINT, None);
            set("crs:WhiteBalance", Some("As Shot".into()));
            None
        }
    };
    for p in xmp::sliders(&values)? {
        if let Prop::Attr(n, v) = p {
            set(&n, Some(v));
        }
    }
    // A mask strength only where the model beat your usual value; otherwise the look's own stays.
    let masks: Vec<(String, String, f32)> = guess
        .iter()
        .filter(|(t, _)| m.fit(t).is_some_and(|f| f.knn.is_some()))
        .filter_map(|(t, &v)| t.split_once('/').map(|(c, a)| (c.to_string(), a.to_string(), v)))
        .collect();
    rules::set_corrections(settings, &masks)?;
    let ev = guess.get("crs:Exposure2012").map_or(0.0, |v| v.clamp(-5.0, 5.0));
    Ok(format!("{ev:+.2} EV, {}", kelvin.map_or("as shot".into(), |k| format!("{k} K"))))
}

/// The look a new photo gets: the commonest among the folder's key photos (the nearest in time among those), or else
/// the one most voted for by the learned photos most like it.
pub(super) fn look<'a>(all: &[&'a Learned], keys: &[&'a Learned], clip: &[f32], hours: &dyn Fn(&Learned) -> f32) -> &'a Learned {
    let candidates: Vec<(&Learned, f32)> = if keys.is_empty() {
        let dot = |l: &Learned| l.clip.iter().zip(clip).map(|(a, b)| a * b).sum::<f32>();
        let mut near: Vec<(&Learned, f32)> = all.iter().map(|l| (*l, dot(l))).collect();
        near.sort_by(|a, b| b.1.total_cmp(&a.1));
        near.truncate(LOOK_VOTERS);
        near
    } else {
        keys.iter().map(|k| (*k, 1.0 + 1.0 / (1.0 + hours(k)))).collect() // a vote each, ties to the nearest in time
    };
    let mut votes: BTreeMap<String, f32> = BTreeMap::new();
    for (l, w) in &candidates {
        *votes.entry(look_key(&l.settings)).or_default() += w.max(0.0);
    }
    let best = votes.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(k, _)| k.clone()).unwrap_or_default();
    candidates.iter().filter(|(l, _)| look_key(&l.settings) == best).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(all[0], |(l, _)| l)
}

/// What makes a look: the settings without predicted sliders, and masks by name without their strengths.
pub(super) fn look_key(settings: &[Prop]) -> String {
    let predicted = |n: &str| SLIDERS.contains(&n) || n == "crs:WhiteBalance";
    let rest: Vec<Prop> = settings.iter().filter(|p| !predicted(p.name()) && p.name() != "crs:MaskGroupBasedCorrections").cloned().collect();
    let masks: Vec<String> = rules::corrections(settings).into_iter().map(|(n, _)| n).collect();
    format!("{}{}", hash(&rest), masks.join("|"))
}

/// How far off My Style is on your own edits, each shoot predicted from the others, before any key photos:
/// "Typical miss without edits in the folder: exposure 0.50 EV, white balance 6 mired."
pub(super) fn typical_miss(mem: &Memory) -> Option<String> {
    let all: Vec<&Learned> = mem.photos.values().filter(|l| l.usable()).collect();
    if all.len() < predict::MIN_EXAMPLES {
        return None;
    }
    let m = Model::train(&all, fit_as_shot(&mem.photos.values().collect::<Vec<_>>()));
    let ev = m.fit("crs:Exposure2012")?.miss;
    let wb = m.fit(TEMPERATURE).map_or(String::new(), |f| format!(", white balance {:.0} mired", f.miss));
    Some(format!("Typical miss without edits in the folder: exposure {ev:.2} EV{wb}."))
}
