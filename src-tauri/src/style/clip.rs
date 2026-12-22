//! The image model My Style matches photos with: open_clip's ViT-B/32 trained on LAION-2B, which turns a photo into 512
//! numbers that say what's in it (a garden, a hallway, a face), so photos of the same kind of scene land close together.
//! Only its image half runs, on the CPU, written out here against open_clip's own weight names. The weights come from
//! the Hugging Face cache (where Python's open_clip keeps them) or are downloaded once into Index's own folder.
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vips_pipeline::libvips::ops::{self, Angle, BandFormat, Interesting, Interpretation, Size, ThumbnailBufferOptions};
use vips_pipeline::libvips::VipsImage;

const FILE: &str = "open_clip_model.safetensors";
const REPO: &str = "models--laion--CLIP-ViT-B-32-laion2B-s34B-b79K";
/// Pinned to one revision, so the file and its size never change under us.
const URL: &str = "https://huggingface.co/laion/CLIP-ViT-B-32-laion2B-s34B-b79K/resolve/1a25a446712ba5ee05982a381eed697ef9b435cf/open_clip_model.safetensors";
pub const SIZE: u64 = 605_143_316;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const SIDE: usize = 224;
const PATCH: usize = 32;
const GRID: usize = SIDE / PATCH; // 7×7 patches
const TOKENS: usize = GRID * GRID + 1; // and the class token
const WIDTH: usize = 768;
const HEADS: usize = 12;
const LAYERS: usize = 12;
pub const DIM: usize = 512;
const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
#[allow(clippy::excessive_precision)] // open_clip's constants as it writes them
const STD: [f32; 3] = [0.268_629_54, 0.261_302_58, 0.275_777_1];

/// The weights on this PC: the Hugging Face cache first, then Index's own `dir`.
pub fn find(dir: &Path) -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let hub = var("HF_HUB_CACHE")
        .or_else(|| var("HF_HOME").map(|h| h.join("hub")))
        .or_else(|| var("USERPROFILE").map(|u| u.join(r".cache\huggingface\hub")));
    let cached = hub.and_then(|h| std::fs::read_dir(h.join(REPO).join("snapshots")).ok()).into_iter().flatten();
    cached
        .flatten()
        .map(|e| e.path().join(FILE))
        .chain([dir.join(FILE)])
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.len() == SIZE)) // follows the cache's links to its blobs
}

/// Downloads the weights into `dir` with Windows' own curl, calling `progress` with the share done (0–1).
pub fn download(dir: &Path, progress: impl Fn(f64)) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    let (part, path) = (dir.join(format!("{FILE}.part")), dir.join(FILE));
    let curl = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join(r"System32\curl.exe");
    let mut child = Command::new(curl)
        .args(["--fail", "--location", "--silent", "--show-error", "--retry", "3", "--output"])
        .arg(&part)
        .arg(URL)
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("the image model didn't start downloading ({e})"))?;
    let status = loop {
        if crate::STYLING.stopped() {
            let _ = child.kill().and_then(|()| child.wait()); // lets go of the file
            let _ = std::fs::remove_file(&part);
            return Err("Stopped: the image model isn't downloaded yet.".into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        progress(std::fs::metadata(&part).map_or(0, |m| m.len()) as f64 / SIZE as f64);
        std::thread::sleep(std::time::Duration::from_millis(500));
    };
    let fail = |why: String| {
        let _ = std::fs::remove_file(&part);
        Err(format!("the image model didn't download: {why}"))
    };
    if !status.success() {
        let mut err = String::new();
        child.stderr.take().map(|mut s| s.read_to_string(&mut err));
        return fail(err.lines().last().unwrap_or("curl failed").trim().to_string());
    }
    let size = std::fs::metadata(&part).map_or(0, |m| m.len());
    if size != SIZE {
        return fail(format!("got {size} bytes instead of {SIZE}"));
    }
    if let Err(e) = Model::load(&part) {
        return fail(e);
    }
    std::fs::rename(&part, &path).map_err(|e| format!("couldn't keep the image model: {e}"))?;
    Ok(path)
}

/// The image half of the model, read from a safetensors file.
pub struct Model {
    w: HashMap<String, Vec<f32>>,
}

impl Model {
    /// Reads the `visual.*` weights (351 MB of the 605 MB file); the text half is never read.
    pub fn load(path: &Path) -> Result<Model, String> {
        let bad = |why: &str| format!("the image model at {} is unusable: {why}", path.display());
        let mut f = File::open(path).map_err(|e| bad(&e.to_string()))?;
        let mut n = [0u8; 8];
        f.read_exact(&mut n).map_err(|e| bad(&e.to_string()))?;
        let n = u64::from_le_bytes(n);
        if n > 100 << 20 {
            return Err(bad("no safetensors header"));
        }
        let mut header = vec![0u8; n as usize];
        f.read_exact(&mut header).map_err(|e| bad(&e.to_string()))?;
        let header: HashMap<String, serde_json::Value> = serde_json::from_slice(&header).map_err(|e| bad(&e.to_string()))?;
        let mut w = HashMap::new();
        for (name, info) in header.iter().filter(|(k, _)| k.starts_with("visual.")) {
            let range = info["data_offsets"].as_array().and_then(|o| Some((o.first()?.as_u64()?, o.get(1)?.as_u64()?)));
            let (Some((start, end)), Some("F32")) = (range, info["dtype"].as_str()) else { return Err(bad(name)) };
            let mut bytes = vec![0u8; (end - start) as usize];
            f.seek(SeekFrom::Start(8 + n + start)).and_then(|_| f.read_exact(&mut bytes)).map_err(|e| bad(&e.to_string()))?;
            w.insert(name["visual.".len()..].to_string(), bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect());
        }
        let model = Model { w };
        // Every weight the forward pass reads, at its size.
        let mut need = vec![("conv1.weight", WIDTH * 3 * PATCH * PATCH), ("class_embedding", WIDTH), ("positional_embedding", TOKENS * WIDTH)];
        need.extend([("ln_pre.weight", WIDTH), ("ln_post.weight", WIDTH), ("proj", WIDTH * DIM)]);
        let blocks: Vec<String> = (0..LAYERS).map(|l| format!("transformer.resblocks.{l}.mlp.c_proj.weight")).collect();
        need.extend(blocks.iter().map(|b| (b.as_str(), WIDTH * 4 * WIDTH)));
        match need.iter().find(|(name, len)| model.w.get(*name).map(Vec::len) != Some(*len)) {
            Some((name, _)) => Err(bad(&format!("{name} is missing or the wrong size"))),
            None => Ok(model),
        }
    }

    fn get(&self, name: &str) -> &[f32] {
        &self.w[name]
    }

    /// What's in each picture (`SIDE`×`SIDE` RGB, 8-bit, row by row, from `input`), as `DIM` numbers of length 1.
    pub fn embed(&self, pictures: &[Vec<u8>]) -> Vec<Vec<f32>> {
        let b = pictures.len();
        if b == 0 {
            return Vec::new();
        }
        // conv1 (32×32 patches, stride 32, no bias) as a matrix product: one row per patch, laid out like its weights.
        let k = 3 * PATCH * PATCH;
        let mut patches = vec![0f32; b * GRID * GRID * k];
        for (i, px) in pictures.iter().enumerate() {
            for (p, row) in patches[i * GRID * GRID * k..(i + 1) * GRID * GRID * k].chunks_mut(k).enumerate() {
                let (gy, gx) = (p / GRID, p % GRID);
                for c in 0..3 {
                    for y in 0..PATCH {
                        for x in 0..PATCH {
                            let v = px[((gy * PATCH + y) * SIDE + gx * PATCH + x) * 3 + c] as f32 / 255.0;
                            row[(c * PATCH + y) * PATCH + x] = (v - MEAN[c]) / STD[c];
                        }
                    }
                }
            }
        }
        let patches = linear(&patches, b * GRID * GRID, self.get("conv1.weight"), WIDTH, None);

        // The class token, then the patches, each plus its position.
        let (class, pos) = (self.get("class_embedding"), self.get("positional_embedding"));
        let mut x = vec![0f32; b * TOKENS * WIDTH];
        for i in 0..b {
            for t in 0..TOKENS {
                let src = if t == 0 { class } else { &patches[(i * GRID * GRID + t - 1) * WIDTH..][..WIDTH] };
                let dst = &mut x[(i * TOKENS + t) * WIDTH..][..WIDTH];
                for d in 0..WIDTH {
                    dst[d] = src[d] + pos[t * WIDTH + d];
                }
            }
        }
        let mut x = self.norm(&x, "ln_pre");

        for l in 0..LAYERS {
            let w = |name: &str| self.get(&format!("transformer.resblocks.{l}.{name}"));
            let h = self.norm(&x, &format!("transformer.resblocks.{l}.ln_1"));
            let qkv = linear(&h, b * TOKENS, w("attn.in_proj_weight"), 3 * WIDTH, Some(w("attn.in_proj_bias")));
            let a = linear(&attention(&qkv, b), b * TOKENS, w("attn.out_proj.weight"), WIDTH, Some(w("attn.out_proj.bias")));
            x.iter_mut().zip(&a).for_each(|(x, a)| *x += a);
            let h = self.norm(&x, &format!("transformer.resblocks.{l}.ln_2"));
            let mut m = linear(&h, b * TOKENS, w("mlp.c_fc.weight"), 4 * WIDTH, Some(w("mlp.c_fc.bias")));
            parallel(&mut m, 1, |_, part| part.iter_mut().for_each(|v| *v = 0.5 * *v * (1.0 + libm::erff(*v * std::f32::consts::FRAC_1_SQRT_2)))); // exact GELU
            let m = linear(&m, b * TOKENS, w("mlp.c_proj.weight"), WIDTH, Some(w("mlp.c_proj.bias")));
            x.iter_mut().zip(&m).for_each(|(x, m)| *x += m);
        }

        // The class token, normed and projected to DIM, scaled to length 1.
        let class: Vec<f32> = (0..b).flat_map(|i| x[i * TOKENS * WIDTH..][..WIDTH].to_vec()).collect();
        let class = self.norm(&class, "ln_post");
        let mut out = vec![0f32; b * DIM];
        matmul(&class, b, WIDTH, self.get("proj"), DIM, 1, DIM as isize, &mut out); // proj is WIDTH × DIM, used as is
        out.chunks(DIM)
            .map(|e| {
                let len = e.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
                e.iter().map(|v| v / len).collect()
            })
            .collect()
    }

    /// LayerNorm over each WIDTH-long row (eps 1e-5, as PyTorch).
    fn norm(&self, x: &[f32], name: &str) -> Vec<f32> {
        let (g, bias) = (self.get(&format!("{name}.weight")), self.get(&format!("{name}.bias")));
        let mut out = vec![0f32; x.len()];
        parallel(&mut out, WIDTH, |at, part| {
            for (row, o) in x[at..].chunks(WIDTH).zip(part.chunks_mut(WIDTH)) {
                let mean = row.iter().sum::<f32>() / WIDTH as f32;
                let var = row.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / WIDTH as f32;
                let inv = 1.0 / (var + 1e-5).sqrt();
                o.iter_mut().zip(row).zip(g).zip(bias).for_each(|(((o, v), g), b)| *o = (v - mean) * inv * g + b);
            }
        });
        out
    }
}

/// Runs `f` on `out` cut into about one piece per core, each a whole number of `unit`s, with where each piece starts.
/// For the steps gemm doesn't spread over the cores itself; every value comes out as it would one piece at a time.
fn parallel(out: &mut [f32], unit: usize, f: impl Fn(usize, &mut [f32]) + Sync) {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let piece = out.len().div_ceil(unit).div_ceil(cores).max(1) * unit;
    std::thread::scope(|s| {
        for (n, part) in out.chunks_mut(piece).enumerate() {
            let f = &f;
            s.spawn(move || f(n * piece, part));
        }
    });
}

/// Multi-head self-attention over each picture's tokens, from the `qkv` rows (query, key and value side by side).
/// The pictures run side by side: each one's tokens attend only to each other.
fn attention(qkv: &[f32], pictures: usize) -> Vec<f32> {
    let one = TOKENS * WIDTH;
    let mut out = vec![0f32; pictures * one];
    parallel(&mut out, one, |at, part| {
        for (k, o) in part.chunks_mut(one).enumerate() {
            attend(&qkv[(at / one + k) * 3 * one..][..3 * one], o);
        }
    });
    out
}

/// attention() for one picture's `qkv` rows, into its `out` rows.
fn attend(qkv: &[f32], out: &mut [f32]) {
    let head = WIDTH / HEADS;
    let scale = 1.0 / (head as f32).sqrt();
    let mut scores = [0f32; TOKENS];
    let row = |t: usize| &qkv[t * 3 * WIDTH..][..3 * WIDTH];
    for h in 0..HEADS {
        let cols = h * head..(h + 1) * head;
        for t in 0..TOKENS {
            let q = &row(t)[cols.clone()];
            for (s, score) in scores.iter_mut().enumerate() {
                let k = &row(s)[WIDTH..][cols.clone()];
                *score = q.iter().zip(k).map(|(a, b)| a * b).sum::<f32>() * scale;
            }
            let max = scores.iter().fold(f32::MIN, |a, &b| a.max(b));
            scores.iter_mut().for_each(|s| *s = (*s - max).exp());
            let sum: f32 = scores.iter().sum();
            let dst = &mut out[t * WIDTH..][cols.clone()];
            for (s, p) in scores.iter().enumerate() {
                let v = &row(s)[2 * WIDTH..][cols.clone()];
                dst.iter_mut().zip(v).for_each(|(d, v)| *d += p / sum * v);
            }
        }
    }
}

/// `x` (rows × k) times `w` transposed (`w` is n × k, as PyTorch keeps it), plus `bias`.
fn linear(x: &[f32], rows: usize, w: &[f32], n: usize, bias: Option<&[f32]>) -> Vec<f32> {
    let k = x.len() / rows;
    let mut out = vec![0f32; rows * n];
    matmul(x, rows, k, w, n, k as isize, 1, &mut out);
    if let Some(bias) = bias {
        out.chunks_mut(n).for_each(|row| row.iter_mut().zip(bias).for_each(|(o, b)| *o += b));
    }
    out
}

/// `out` (rows × n) = `x` (rows × k, row by row) × the k × n matrix `rhs`, whose element (r, c) is at `c × cs + r × rs`.
#[allow(clippy::too_many_arguments)]
fn matmul(x: &[f32], rows: usize, k: usize, rhs: &[f32], n: usize, cs: isize, rs: isize, out: &mut [f32]) {
    assert!(x.len() == rows * k && out.len() == rows * n && rhs.len() == k * n);
    // SAFETY: the sizes are checked above, and every stride stays inside its slice.
    unsafe {
        gemm::gemm(
            rows, n, k, out.as_mut_ptr(), 1, n as isize, false, x.as_ptr(), 1, k as isize, rhs.as_ptr(), cs, rs, 0.0, 1.0,
            false, false, false, gemm::Parallelism::Rayon(0),
        );
    }
}

/// A photo's preview as the model sees it: the middle square, upright, at `SIDE` px, as 8-bit RGB row by row.
pub fn input(jpeg: &[u8], orientation: u32) -> Result<Vec<u8>, String> {
    let (px, w, h) = upright_rgb(jpeg, orientation, SIDE, true)?;
    if (w, h) != (SIDE, SIDE) {
        return Err(format!("the preview came out {w}×{h}"));
    }
    Ok(px)
}

/// A JPEG upright as 8-bit RGB row by row, with its width and height: `side` px on the long edge, or (`square`) the
/// middle square of `side` px.
pub fn upright_rgb(jpeg: &[u8], orientation: u32, side: usize, square: bool) -> Result<(Vec<u8>, usize, usize), String> {
    crate::start_vips();
    let err = |what: &'static str| move |e: vips_pipeline::libvips::error::Error| format!("{what} failed ({e:?})");
    let crop = if square { Interesting::Centre } else { Interesting::None };
    let opts = ThumbnailBufferOptions { height: side as i32, size: Size::Both, crop, no_rotate: true, ..Default::default() };
    let mut img = ops::thumbnail_buffer_with_opts(jpeg, side as i32, &opts).map_err(err("Reading the preview"))?;
    if img.get_bands() != 3 {
        img = ops::colourspace(&img, Interpretation::Srgb).map_err(err("Converting to RGB"))?;
        if img.get_bands() > 3 {
            img = ops::extract_band_with_opts(&img, 0, &ops::ExtractBandOptions { n: 3 }).map_err(err("Dropping alpha"))?;
        }
    }
    let img = ops::cast(&img, BandFormat::Uchar).map_err(err("Converting to 8-bit"))?;
    let angle = match orientation {
        3 => Some(Angle::D180),
        6 => Some(Angle::D90),
        8 => Some(Angle::D270),
        _ => None,
    };
    let img = match angle {
        // rot reads out of order, and thumbnail loads for sequential reads only.
        Some(a) => VipsImage::image_copy_memory(img).and_then(|whole| ops::rot(&whole, a)).map_err(err("Turning"))?,
        None => img,
    };
    let (w, h) = (img.get_width() as usize, img.get_height() as usize);
    let px = img.image_write_to_memory();
    if px.len() != w * h * 3 {
        return Err(format!("the preview came out {w}×{h}×{}", img.get_bands()));
    }
    Ok((px, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs where the weights are on this PC (they're 605 MB, so not in the repo).
    fn model() -> Option<Model> {
        Some(Model::load(&find(Path::new("missing"))?).unwrap())
    }

    /// For checking against open_clip itself: for each photo in `$CLIP_DUMP`, writes the model's input (`.rgb`) and
    /// what it made of it (`.emb`, little-endian f32). `cargo test dump_for_open_clip -- --ignored`
    #[test]
    #[ignore]
    fn dump_for_open_clip() {
        let (Some(model), Some(dir)) = (model(), std::env::var_os("CLIP_DUMP")) else { return };
        for e in std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().is_file()) {
            let path = e.path();
            let (Ok(jpeg), Ok(info)) = (crate::tiff::jpeg(&path, SIDE as u32), crate::tiff::info(&path, false)) else { continue };
            let rgb = input(&jpeg, info.orientation).unwrap();
            let emb = model.embed(std::slice::from_ref(&rgb)).remove(0);
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            std::fs::write(Path::new(&dir).join(format!("{name}.rgb")), &rgb).unwrap();
            std::fs::write(Path::new(&dir).join(format!("{name}.emb")), emb.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
        }
    }

    /// Downloads the weights into `$CLIP_DOWNLOAD` the way the app does (605 MB from huggingface.co).
    /// `cargo test download_for_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn download_for_real() {
        let Some(dir) = std::env::var_os("CLIP_DOWNLOAD") else { return };
        let start = std::time::Instant::now();
        let last = std::cell::Cell::new(0);
        let path = download(Path::new(&dir), |share| {
            let tenth = (share * 10.0) as u32;
            if tenth > last.get() {
                last.set(tenth);
                eprintln!("{}% after {:.0} s", tenth * 10, start.elapsed().as_secs_f64());
            }
        })
        .unwrap();
        Model::load(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), SIZE);
        assert!(!Path::new(&dir).join(format!("{FILE}.part")).exists());
        eprintln!("downloaded in {:.0} s", start.elapsed().as_secs_f64());
    }

    #[test]
    fn same_scene_closer_than_a_different_one() {
        let Some(model) = model() else { return };
        let picture = |f: fn(usize, usize) -> [u8; 3]| -> Vec<u8> {
            (0..SIDE * SIDE).flat_map(|i| f(i % SIDE, i / SIDE)).collect()
        };
        let stripes = picture(|x, _| if x / 16 % 2 == 0 { [250, 250, 250] } else { [10, 10, 10] });
        let stripes_shifted = picture(|x, _| if (x + 5) / 16 % 2 == 0 { [250, 250, 250] } else { [10, 10, 10] });
        let sky = picture(|_, y| [90, 140, (200 + y / 8).min(255) as u8]);
        let e = model.embed(&[stripes, stripes_shifted, sky]);
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        assert!(e.iter().all(|v| (dot(v, v) - 1.0).abs() < 1e-4), "length 1");
        assert!(dot(&e[0], &e[1]) > dot(&e[0], &e[2]), "{} vs {}", dot(&e[0], &e[1]), dot(&e[0], &e[2]));
    }
}
