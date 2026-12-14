//! Shrinks a DNG's raw data the way Dotphoton's Rawsie did, without a visible change. Each raw value is rounded to
//! steps of one noise sigma at its brightness, from the DNG's NoiseProfile (Adobe's noise model per camera and ISO), and
//! stored as its step's number; a LinearizationTable (DNG 1.0) maps the numbers back. The rounding error is per pixel
//! and under the noise, which grows ~4%: no blocks or smearing, unlike lossy JPEG XL. Lossless compression after it
//! (convert.rs) then halves the file, because the noise no longer has to be stored to the last bit.
use std::io;
use std::path::Path;

use crate::bad;

/// Rounding step in noise sigmas. 1.0 halved a D750 ISO 110 DNG (21.2 to 10.6 MB with lossless JPEG XL) and looked
/// the same as lossless at 400%; 0.5 saved 37% (noise +1%), 1.5 58% (noise +9%).
const STEP: f64 = 1.0;
const SUB_IFDS: u16 = 330;
const LINEARIZATION_TABLE: u16 = 50712;
const NOISE_PROFILE: u16 = 51041;
/// RawImageDigest and NewRawImageDigest: checksums of the raw data, which changes on purpose. DNG Converter's second
/// pass writes new ones.
const DIGESTS: [u16; 2] = [50721, 51111];

/// One IFD entry as stored: `field` holds the value when it fits in 4 bytes, else where it is.
struct Entry {
    tag: u16,
    typ: u16,
    count: u32,
    field: [u8; 4],
}

/// A whole DNG in memory; new IFDs and the table go at its end, so every offset already in it stays right.
struct Dng {
    b: Vec<u8>,
    le: bool,
}

impl Dng {
    fn slice(&self, at: usize, len: usize) -> io::Result<&[u8]> {
        at.checked_add(len).and_then(|end| self.b.get(at..end)).ok_or_else(|| bad("DNG cut short"))
    }
    /// Swaps a number's bytes between little-endian and the file's order (either way round).
    fn order<const N: usize>(&self, mut b: [u8; N]) -> [u8; N] {
        if !self.le {
            b.reverse();
        }
        b
    }
    fn u16(&self, b: &[u8]) -> u16 {
        u16::from_le_bytes(self.order([b[0], b[1]]))
    }
    fn u32(&self, b: &[u8]) -> u32 {
        u32::from_le_bytes(self.order([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&self, b: &[u8]) -> u64 {
        u64::from_le_bytes(self.order(b[..8].try_into().unwrap()))
    }
    fn ifd(&self, at: usize) -> io::Result<(Vec<Entry>, u32)> {
        let n = self.u16(self.slice(at, 2)?) as usize;
        let b = self.slice(at + 2, n * 12 + 4)?;
        let entries = b.chunks_exact(12).take(n);
        let entries = entries.map(|e| Entry { tag: self.u16(e), typ: self.u16(&e[2..]), count: self.u32(&e[4..]), field: [e[8], e[9], e[10], e[11]] });
        Ok((entries.collect(), self.u32(&b[n * 12..])))
    }
    /// A tag's values as numbers.
    fn get(&self, entries: &[Entry], tag: u16) -> io::Result<Option<Vec<f64>>> {
        let Some(e) = entries.iter().find(|e| e.tag == tag) else { return Ok(None) };
        let size = match e.typ {
            1 => 1,
            3 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => return Err(bad(format!("DNG tag {tag} has an unexpected type"))),
        };
        let len = size * e.count as usize;
        let data = if len <= 4 { &e.field[..len] } else { self.slice(self.u32(&e.field) as usize, len)? };
        let value = |c: &[u8]| match e.typ {
            1 => c[0] as f64,
            3 => self.u16(c) as f64,
            9 => self.u32(c) as i32 as f64,
            11 => f32::from_bits(self.u32(c)) as f64,
            12 => f64::from_bits(self.u64(c)),
            5 => self.u32(c) as f64 / self.u32(&c[4..]) as f64,
            10 => self.u32(c) as i32 as f64 / self.u32(&c[4..]) as i32 as f64,
            _ => self.u32(c) as f64,
        };
        Ok(Some(data.chunks_exact(size).map(value).collect()))
    }
    /// Writes an IFD at the end, its entries sorted as TIFF wants, and returns where.
    fn append_ifd(&mut self, mut entries: Vec<Entry>, next: u32) -> u32 {
        entries.sort_by_key(|e| e.tag);
        if self.b.len() % 2 == 1 {
            self.b.push(0); // IFDs start on a word boundary
        }
        let at = self.b.len() as u32;
        let mut out = self.order((entries.len() as u16).to_le_bytes()).to_vec();
        for e in &entries {
            out.extend(self.order(e.tag.to_le_bytes()));
            out.extend(self.order(e.typ.to_le_bytes()));
            out.extend(self.order(e.count.to_le_bytes()));
            out.extend(e.field);
        }
        out.extend(self.order(next.to_le_bytes()));
        self.b.extend(out);
        at
    }
}

/// Rounds the raw data of DNG Converter's uncompressed output (-u) in place. Ok(false) when it leaves the file alone:
/// not uncompressed 16-bit CFA data, already linearized, or no NoiseProfile to go by.
pub fn quantize(path: &Path) -> io::Result<bool> {
    let b = std::fs::read(path)?;
    let le = match b.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(bad("not a DNG")),
    };
    let mut d = Dng { b, le };
    let (mut ifd0, next0) = d.ifd(d.u32(d.slice(4, 4)?) as usize)?;
    let subs = d.get(&ifd0, SUB_IFDS)?.unwrap_or_default();
    let mut found = None;
    for (slot, &at) in subs.iter().enumerate() {
        let (entries, next) = d.ifd(at as usize)?;
        // NewSubFileType 0: the main image, not a preview.
        if d.get(&entries, 254)?.is_some_and(|t| t.first() == Some(&0.0)) {
            found = Some((slot, entries, next));
            break;
        }
    }
    let Some((slot, mut raw, raw_next)) = found else { return Ok(false) };
    let first = |tag| d.get(&raw, tag).map(|v| v.and_then(|v| v.first().copied()));
    // CFA (32803), uncompressed, 16 bits, one sample per pixel, not linearized yet.
    if first(262)? != Some(32803.0)
        || first(259)? != Some(1.0)
        || first(258)? != Some(16.0)
        || first(277)?.is_some_and(|n| n != 1.0)
        || first(LINEARIZATION_TABLE)?.is_some()
    {
        return Ok(false);
    }
    let black = d.get(&raw, 50714)?.map_or(0.0, |v| v.into_iter().fold(f64::INFINITY, f64::min));
    let white = first(50717)?.unwrap_or(65535.0);
    let Some(noise) = d.get(&raw, NOISE_PROFILE)?.or(d.get(&ifd0, NOISE_PROFILE)?) else { return Ok(false) };
    // The quietest colour plane's pair: never a step coarser than any plane's noise.
    let s = noise.iter().step_by(2).copied().fold(f64::INFINITY, f64::min);
    let o = noise.iter().skip(1).step_by(2).copied().fold(f64::INFINITY, f64::min);
    if noise.len() < 2 || noise.len() % 2 == 1 || !(s > 0.0 && s.is_finite() && o > 0.0 && o.is_finite() && white > black) {
        return Ok(false);
    }
    let (Some(offsets), Some(lengths)) = (d.get(&raw, 273)?.or(d.get(&raw, 324)?), d.get(&raw, 279)?.or(d.get(&raw, 325)?))
    else {
        return Ok(false);
    };
    let parts: Vec<(usize, usize)> = offsets.iter().zip(&lengths).map(|(&o, &l)| (o as usize, l as usize / 2 * 2)).collect();
    let mut hist = vec![0u64; 1 << 16];
    for &(at, len) in &parts {
        for c in d.slice(at, len)?.chunks_exact(2) {
            hist[d.u16(c) as usize] += 1;
        }
    }
    let (code_of, table, grow) = steps(&hist, black, white, s, o);
    if table.len() <= 2 {
        return Ok(false); // a table that short would have to sit inside its entry
    }

    for &(at, len) in &parts {
        for i in (at..at + len).step_by(2) {
            let code = d.order(code_of[d.u16(&d.b[i..]) as usize].to_le_bytes());
            d.b[i..i + 2].copy_from_slice(&code);
        }
    }
    // The rounding adds noise of its own, and raw converters denoise by NoiseProfile: say how much there now is.
    let mut scaled = Vec::new();
    for e in ifd0.iter().chain(&raw).filter(|e| e.tag == NOISE_PROFILE && e.typ == 12) {
        let at = d.u32(&e.field) as usize;
        if scaled.contains(&at) {
            continue;
        }
        scaled.push(at);
        for (i, v) in d.get(std::slice::from_ref(e), NOISE_PROFILE)?.unwrap_or_default().into_iter().enumerate() {
            let b = d.order((v * grow).to_bits().to_le_bytes());
            d.b[at + 8 * i..at + 8 * i + 8].copy_from_slice(&b);
        }
    }
    if d.b.len() % 2 == 1 {
        d.b.push(0);
    }
    let table_at = d.b.len() as u32;
    for t in &table {
        let b = d.order(t.to_le_bytes());
        d.b.extend(b);
    }
    raw.push(Entry { tag: LINEARIZATION_TABLE, typ: 3, count: table.len() as u32, field: d.order(table_at.to_le_bytes()) });
    let raw_at = d.append_ifd(raw, raw_next);
    let sub = ifd0.iter_mut().find(|e| e.tag == SUB_IFDS).ok_or_else(|| bad("no SubIFDs"))?;
    if subs.len() == 1 {
        sub.field = d.order(raw_at.to_le_bytes());
    } else {
        let at = d.u32(&sub.field) as usize + 4 * slot;
        let b = d.order(raw_at.to_le_bytes());
        d.b[at..at + 4].copy_from_slice(&b);
    }
    ifd0.retain(|e| !DIGESTS.contains(&e.tag));
    let ifd0_at = d.append_ifd(ifd0, next0);
    let b = d.order(ifd0_at.to_le_bytes());
    d.b[4..8].copy_from_slice(&b);
    std::fs::write(path, &d.b)?;
    Ok(true)
}

/// Each value's step number (`hist` counts how often each value occurs), the table back to each step's mean value,
/// and how much the rounding grows the noise variance (1 + the mean squared error in sigmas). `s` and `o` are a
/// NoiseProfile pair: the noise variance at signal x (0 black, 1 white) is s·x + o.
fn steps(hist: &[u64], black: f64, white: f64, s: f64, o: f64) -> (Vec<u16>, Vec<u16>, f64) {
    let range = white - black;
    let sigma = |v: f64| range * (s * ((v - black) / range).max(0.0) + o).sqrt();
    // Brightness counted in noise sigmas (the integral of 1/sigma); below black the noise keeps its black-level size.
    let sigmas = |v: f64| {
        let x = (v - black) / range;
        if x >= 0.0 { 2.0 / s * (s * x + o).sqrt() } else { 2.0 * o.sqrt() / s + x / o.sqrt() }
    };
    let mut code_of = vec![0u16; hist.len()];
    let (mut sums, mut counts, mut step) = (Vec::<f64>::new(), Vec::<f64>::new(), None);
    for (v, &n) in hist.iter().enumerate().filter(|(_, n)| **n > 0) {
        // Clipped highlights get a step of their own, decoded to exactly white: raw converters clip there anyway.
        let this = if v as f64 >= white { i64::MAX } else { (sigmas(v as f64) / STEP).floor() as i64 };
        if step != Some(this) {
            step = Some(this);
            sums.push(0.0);
            counts.push(0.0);
        }
        *sums.last_mut().unwrap() += v as f64 * n as f64;
        *counts.last_mut().unwrap() += n as f64;
        code_of[v] = (sums.len() - 1) as u16;
    }
    let mut table: Vec<u16> = sums.iter().zip(&counts).map(|(s, n)| (s / n).round() as u16).collect();
    if step == Some(i64::MAX) {
        *table.last_mut().unwrap() = white as u16;
    }
    let (mut err2, mut total) = (0.0, 0.0);
    for (v, &n) in hist.iter().enumerate().filter(|(v, n)| **n > 0 && (*v as f64) < white) {
        let e = (table[code_of[v] as usize] as f64 - v as f64) / sigma(v as f64);
        err2 += n as f64 * e * e;
        total += n as f64;
    }
    (code_of, table, 1.0 + if total > 0.0 { err2 / total } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A D750 at ISO 110 (black 600, white 15520, its green NoiseProfile pair), every value from a little below black
    /// to the top of 14 bits: each comes back within one step of noise, clipped ones exactly at white.
    #[test]
    fn steps_stay_under_the_noise() {
        let (black, white, s, o) = (600.0, 15520.0, 1.51e-5, 4.25e-9);
        let mut hist = vec![0u64; 1 << 16];
        hist[580..16384].fill(1);
        let (code_of, table, grow) = steps(&hist, black, white, s, o);
        assert!(table.windows(2).all(|w| w[0] < w[1]), "table must rise");
        assert!(table.len() < 600, "{} steps for 15804 values", table.len());
        for v in 580..16384 {
            let back = table[code_of[v] as usize] as f64;
            if v as f64 >= white {
                assert_eq!(back, white, "{v}");
                continue;
            }
            let sigma = (white - black) * (s * ((v as f64 - black) / (white - black)).max(0.0) + o).sqrt();
            assert!((back - v as f64).abs() <= STEP * sigma + 0.5, "{v} came back as {back} (sigma {sigma})");
        }
        assert!(grow > 1.0 && grow < 1.1, "noise variance grows {grow}");
    }
}
