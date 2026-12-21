//! My Style's per-slider model, after Retoucan's: for each slider, the photos most like this one (k nearest, by how
//! their unedited pictures measure and what's in them) blended with a straight-line fit over all of them (ridge
//! regression). How much of each, or whether to trust neither and use your usual value, is chosen by testing on your
//! own edits: each shoot (folder) is predicted from the others, so a shoot can't grade itself. Plain Rust; it trains
//! in milliseconds, so nothing is stored but the learned photos.

/// Photos most like the one being predicted.
const K: usize = 7;
/// Ridge's pull towards "no effect" for each measure, against its pull to fit.
const LAMBDA: f32 = 8.0;
/// Fewer examples than this: just your usual value.
pub const MIN_EXAMPLES: usize = 12;
const FOLDS: usize = 5;
/// How many key photos' worth of doubt a key photo correction starts with.
const SHRINK: f32 = 3.0;
/// A method must miss this much less than the one it replaces when tested: picking the best of several by testing
/// flatters the winner, so small wins are mostly luck.
pub const MARGIN: f32 = 0.95;

/// The learned photos' measures, standardised, with how far apart each pair is.
pub struct Library {
    mean: Vec<f32>,
    sd: Vec<f32>,
    x: Vec<Vec<f32>>,
    /// Row-major n×n.
    dist: Vec<f32>,
    /// The shoot of each photo, numbered in order of first appearance.
    shoot: Vec<usize>,
}

impl Library {
    /// `rows` in time order, each with its `shoot`; NaN is "not recorded" and counts as usual. `clip` (unit length,
    /// one per row, or empty) adds how alike the pictures' content is, `clip_weight` times.
    pub fn new(rows: &[Vec<f32>], clip: &[Vec<f32>], clip_weight: f32, shoot: &[usize]) -> Library {
        let d = rows.first().map_or(0, Vec::len);
        let (mut mean, mut sd) = (vec![0.0; d], vec![1.0; d]);
        for j in 0..d {
            let v: Vec<f32> = rows.iter().map(|r| r[j]).filter(|v| v.is_finite()).collect();
            if v.is_empty() {
                continue;
            }
            mean[j] = v.iter().sum::<f32>() / v.len() as f32;
            let var = v.iter().map(|x| (x - mean[j]).powi(2)).sum::<f32>() / v.len() as f32;
            sd[j] = if var > 1e-12 { var.sqrt() } else { 1.0 };
        }
        let mut lib = Library { mean, sd, x: Vec::new(), dist: Vec::new(), shoot: shoot.to_vec() };
        lib.x = rows.iter().map(|r| lib.scale(r)).collect();
        let n = rows.len();
        lib.dist = vec![0.0; n * n];
        for i in 0..n {
            for j in i + 1..n {
                let mut v = sq_dist(&lib.x[i], &lib.x[j]);
                if !clip.is_empty() {
                    v += clip_weight * clip_dist(&clip[i], &clip[j]);
                }
                lib.dist[i * n + j] = v;
                lib.dist[j * n + i] = v;
            }
        }
        lib
    }

    pub fn len(&self) -> usize {
        self.x.len()
    }

    /// A photo's measures as the model reads them.
    pub fn scale(&self, raw: &[f32]) -> Vec<f32> {
        raw.iter().zip(&self.mean).zip(&self.sd).map(|((v, m), s)| if v.is_finite() { (v - m) / s } else { 0.0 }).collect()
    }

    /// How far a new photo is from each learned one.
    pub fn distances(&self, x: &[f32], clip: Option<(&[f32], &[Vec<f32>])>, clip_weight: f32) -> Vec<f32> {
        let mut out: Vec<f32> = self.x.iter().map(|r| sq_dist(x, r)).collect();
        if let Some((c, all)) = clip {
            for (o, a) in out.iter_mut().zip(all) {
                *o += clip_weight * clip_dist(c, a);
            }
        }
        out
    }

    /// Fits one slider from the rows that have a value (`y[i]`), testing what to trust on the photos themselves.
    pub fn fit(&self, y: &[Option<f32>]) -> Slider {
        let rows: Vec<usize> = (0..y.len()).filter(|&i| y[i].is_some_and(f32::is_finite)).collect();
        let ys: Vec<f32> = rows.iter().map(|&i| y[i].unwrap()).collect();
        let usual = mean(&ys);
        let mut s = Slider { usual, knn: None, ridge: Vec::new(), rows: rows.clone(), y: ys.clone(), miss: f32::NAN, range: range(&ys) };
        if rows.len() < MIN_EXAMPLES {
            s.miss = ys.iter().map(|v| (v - usual).abs()).sum::<f32>() / ys.len().max(1) as f32;
            return s;
        }
        // Folds by shoot when there are a few; otherwise runs in time, so a burst of frames can't grade itself.
        let n = rows.len();
        let shoots: std::collections::BTreeSet<usize> = rows.iter().map(|&r| self.shoot[r]).collect();
        // By the shoot's place among these, not its number: shoots 0, 5 and 10 would all be one fold, with none left
        // to learn from.
        let fold = |i: usize| if shoots.len() >= 3 { shoots.range(..self.shoot[rows[i]]).count() % FOLDS } else { i * FOLDS / n };
        let (mut by_usual, mut by_knn, mut by_ridge) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        for f in 0..FOLDS {
            let train: Vec<usize> = (0..n).filter(|&i| fold(i) != f).collect();
            if train.len() == n {
                continue;
            }
            let train_rows: Vec<usize> = train.iter().map(|&i| rows[i]).collect();
            let train_y: Vec<f32> = train.iter().map(|&i| ys[i]).collect();
            let w = ridge(&train_rows.iter().map(|&r| &self.x[r][..]).collect::<Vec<_>>(), &train_y, LAMBDA);
            let m = mean(&train_y);
            let (lo, hi) = range(&train_y);
            for i in (0..n).filter(|&i| fold(i) == f) {
                let d: Vec<f32> = train_rows.iter().map(|&r| self.dist[rows[i] * self.len() + r]).collect();
                by_usual[i] = m;
                by_knn[i] = knn(&d, &train_y);
                by_ridge[i] = linear(&w, &self.x[rows[i]]).clamp(lo, hi);
            }
        }
        let mae = |guess: &dyn Fn(usize) -> f32| (0..n).map(|i| (guess(i) - ys[i]).abs()).sum::<f32>() / n as f32;
        s.miss = mae(&|i| by_usual[i]);
        let blends = [0.0, 0.25, 0.5, 0.75, 1.0].map(|b| (mae(&|i| b * by_knn[i] + (1.0 - b) * by_ridge[i]), b));
        let (m, b) = blends.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        if m < s.miss * MARGIN {
            (s.miss, s.knn) = (m, Some(b));
        }
        if s.knn.is_some() {
            s.ridge = ridge(&rows.iter().map(|&r| &self.x[r][..]).collect::<Vec<_>>(), &ys, LAMBDA);
        }
        s
    }
}

/// One slider's fit.
pub struct Slider {
    pub usual: f32,
    /// How much k-NN weighs against ridge; None: neither beat your usual value.
    pub knn: Option<f32>,
    ridge: Vec<f32>,
    rows: Vec<usize>,
    y: Vec<f32>,
    /// Average miss when testing on your own edits.
    pub miss: f32,
    range: (f32, f32),
}

impl Slider {
    /// The value for a photo with these (scaled) measures and `dist`ances to every learned photo.
    pub fn predict(&self, x: &[f32], dist: &[f32]) -> f32 {
        let Some(b) = self.knn else { return self.usual };
        let d: Vec<f32> = self.rows.iter().map(|&r| dist[r]).collect();
        let (lo, hi) = self.range;
        b * knn(&d, &self.y) + (1.0 - b) * linear(&self.ridge, x).clamp(lo, hi)
    }
}

/// Corrects a prediction by how far off it was on the shoot's own edited photos ("key photos"): the misses of the
/// key photos most like this one (`(miss, distance)`, as `pair` measures), shrunk towards none while there are few.
pub fn key_correction(misses: &[(f32, f32)]) -> f32 {
    if misses.is_empty() {
        return 0.0;
    }
    let n = misses.len().min(K) as f32;
    like(misses) * n / (n + SHRINK)
}

/// The values of the photos most like this one (`(value, distance)`), nearer ones counting more.
pub fn like(values: &[(f32, f32)]) -> f32 {
    let (y, d): (Vec<f32>, Vec<f32>) = values.iter().copied().unzip();
    knn(&d, &y)
}

/// How far apart two photos are (scaled measures and content), as `Library` measures it.
pub fn pair(a: &[f32], b: &[f32], clip_a: &[f32], clip_b: &[f32], clip_weight: f32) -> f32 {
    sq_dist(a, b) + clip_weight * clip_dist(clip_a, clip_b)
}

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 }
}

fn range(v: &[f32]) -> (f32, f32) {
    v.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &x| (lo.min(x), hi.max(x)))
}

/// Mean squared difference per measure.
fn sq_dist(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() / a.len().max(1) as f32
}

/// 0 for the same content, about 1 for unrelated pictures (fingerprints have length 1).
fn clip_dist(a: &[f32], b: &[f32]) -> f32 {
    1.0 - a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>()
}

/// The K nearest photos' values, nearer ones counting more (Retoucan's 1/(√d + 0.5)).
fn knn(dist: &[f32], y: &[f32]) -> f32 {
    let mut order: Vec<usize> = (0..dist.len()).collect();
    let k = K.min(order.len());
    order.select_nth_unstable_by(k.saturating_sub(1), |&a, &b| dist[a].total_cmp(&dist[b]));
    let (mut sum, mut weight) = (0.0, 0.0);
    for &i in &order[..k] {
        let w = 1.0 / (dist[i].max(0.0).sqrt() + 0.5);
        sum += w * y[i];
        weight += w;
    }
    sum / weight
}

/// Ridge regression: weights for each measure, then the intercept. A tiny `lambda` is plain least squares.
#[allow(clippy::needless_range_loop)] // matrix code reads best with indices
pub fn ridge(x: &[&[f32]], y: &[f32], lambda: f32) -> Vec<f32> {
    let d = x.first().map_or(0, |r| r.len());
    let n = x.len() as f64;
    let xm: Vec<f64> = (0..d).map(|j| x.iter().map(|r| r[j] as f64).sum::<f64>() / n).collect();
    let ym = y.iter().map(|&v| v as f64).sum::<f64>() / n;
    // (XᵀX + λI) w = Xᵀy on centred data, so the intercept isn't pulled.
    let mut a = vec![vec![0.0f64; d + 1]; d];
    for (r, &t) in x.iter().zip(y) {
        for i in 0..d {
            let xi = r[i] as f64 - xm[i];
            for j in i..d {
                a[i][j] += xi * (r[j] as f64 - xm[j]);
            }
            a[i][d] += xi * (t as f64 - ym);
        }
    }
    for i in 0..d {
        for j in 0..i {
            a[i][j] = a[j][i];
        }
        a[i][i] += lambda as f64;
    }
    let w = solve(a);
    let b = ym - w.iter().zip(&xm).map(|(w, m)| w * m).sum::<f64>();
    w.iter().map(|&v| v as f32).chain([b as f32]).collect()
}

pub fn linear(w: &[f32], x: &[f32]) -> f32 {
    w.iter().zip(x).map(|(a, b)| a * b).sum::<f32>() + w.last().copied().unwrap_or(0.0)
}

/// Gauss-Jordan on an augmented, positive definite system.
#[allow(clippy::needless_range_loop)]
fn solve(mut a: Vec<Vec<f64>>) -> Vec<f64> {
    let d = a.len();
    for c in 0..d {
        let p = (c..d).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs())).unwrap();
        a.swap(c, p);
        let pivot = a[c][c];
        for v in &mut a[c][c..] {
            *v /= pivot;
        }
        for r in (0..d).filter(|&r| r != c) {
            let f = a[r][c];
            if f != 0.0 {
                for k in c..=d {
                    a[r][k] -= f * a[c][k];
                }
            }
        }
    }
    a.iter().map(|r| r[d]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixed pseudo-random sequence (xorshift), so tests don't depend on a crate.
    fn noise(seed: &mut u64) -> f32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % 10_000) as f32 / 10_000.0 - 0.5
    }

    #[test]
    fn ridge_finds_a_straight_line() {
        let mut s = 7;
        let x: Vec<Vec<f32>> = (0..200).map(|_| vec![noise(&mut s) * 4.0, noise(&mut s) * 4.0]).collect();
        let y: Vec<f32> = x.iter().map(|r| 3.0 * r[0] - 2.0 * r[1] + 5.0).collect();
        let w = ridge(&x.iter().map(|r| &r[..]).collect::<Vec<_>>(), &y, LAMBDA);
        assert!((w[0] - 3.0).abs() < 0.1 && (w[1] + 2.0).abs() < 0.1 && (w[2] - 5.0).abs() < 0.1, "{w:?}");
    }

    #[test]
    fn nearest_photos_count_most() {
        assert!(knn(&[0.0, 9.0, 9.0], &[1.0, 5.0, 5.0]) < 3.0);
        assert!((knn(&[0.0; 10], &[2.0; 10]) - 2.0).abs() < 1e-6);
        // Only the 7 nearest count.
        let d: Vec<f32> = (0..10).map(|i| i as f32).collect();
        let y = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 100.0, 100.0, 100.0];
        assert_eq!(knn(&d, &y), 0.0);
    }

    #[test]
    fn learns_what_follows_the_light_and_not_what_doesnt() {
        let mut s = 11;
        let rows: Vec<Vec<f32>> = (0..300).map(|_| vec![noise(&mut s), noise(&mut s), f32::NAN]).collect();
        let lib = Library::new(&rows, &[], 0.0, &vec![0; 300]);
        // Exposure goes against brightness; the other slider is noise around 10.
        let exposure: Vec<Option<f32>> = rows.iter().map(|r| Some(-2.0 * r[0])).collect();
        let random: Vec<Option<f32>> = rows.iter().map(|_| Some(10.0 + noise(&mut s))).collect();
        let e = lib.fit(&exposure);
        assert!(e.knn.is_some() && e.miss < 0.1, "miss {}", e.miss);
        let x = lib.scale(&[0.3, 0.0, f32::NAN]);
        let guess = e.predict(&x, &lib.distances(&x, None, 0.0));
        assert!((guess + 0.6).abs() < 0.1, "{guess}");
        let r = lib.fit(&random);
        assert!(r.knn.is_none() && (r.usual - 10.0).abs() < 0.1, "noise falls back to the usual value");
        // Too few examples: usual value.
        let few: Vec<Option<f32>> = (0..300).map(|i| (i < 5).then_some(1.0)).collect();
        assert_eq!(lib.fit(&few).knn, None);
    }

    #[test]
    fn a_shoot_cant_grade_itself() {
        // Bursts of 30 alike frames, each burst with its own value: k-NN would be perfect if a burst's frames were
        // spread over folds. With shoots known, each is predicted from the others only.
        let mut s = 3;
        let (mut rows, mut y, mut shoot) = (Vec::new(), Vec::new(), Vec::new());
        for b in 0..10 {
            let (a, v) = (noise(&mut s), noise(&mut s) * 10.0);
            for _ in 0..30 {
                rows.push(vec![a]);
                y.push(Some(v));
                shoot.push(b);
            }
        }
        let fit = Library::new(&rows, &[], 0.0, &shoot).fit(&y);
        assert!(fit.miss > 1.0, "shoots graded themselves: miss {}", fit.miss);
        // Without shoots, folds are runs in time: only the bursts on a fold's edge leak.
        let fit = Library::new(&rows, &[], 0.0, &vec![0; rows.len()]).fit(&y);
        assert!(fit.miss > 1.0, "bursts graded themselves: miss {}", fit.miss);
    }

    #[test]
    fn shoots_that_share_a_number_mod_folds_still_fit() {
        // Values only in shoots 0, 5 and 10 of 11.
        let mut s = 5;
        let (mut rows, mut y, mut shoot) = (Vec::new(), Vec::new(), Vec::new());
        for b in 0..11 {
            for _ in 0..10 {
                rows.push(vec![noise(&mut s)]);
                y.push((b % 5 == 0).then(|| noise(&mut s)));
                shoot.push(b);
            }
        }
        assert!(Library::new(&rows, &[], 0.0, &shoot).fit(&y).miss.is_finite());
    }

    #[test]
    fn key_photos_pull_the_guess_by_how_many_there_are() {
        assert_eq!(key_correction(&[]), 0.0);
        assert!((key_correction(&[(1.0, 0.0)]) - 0.25).abs() < 1e-6, "one key photo: a quarter of its miss");
        assert!((key_correction(&[(1.0, 0.0); 9]) - 0.7).abs() < 1e-6, "the 7 most alike count");
        // The key photos most like this one count: a similar one that was too dark, not distant ones too bright.
        let mut misses = vec![(1.0, 0.0)];
        misses.extend([(-1.0, 50.0); 7]);
        assert!(key_correction(&misses) > 0.0);
    }
}
