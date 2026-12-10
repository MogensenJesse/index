//! Reads and writes a photo's XMP the way Bridge and Camera Raw do, so ratings, labels and develop settings can be
//! changed without Bridge: the `.xmp` sidecar for raw files, the XMP inside DNG, TIFF and JPEG files.
//! Writes never touch image data: sidecars and JPEGs are written to a temp file and renamed over; a DNG/TIFF gets the
//! new packet appended and its XMP tag pointed at it, so a crash midway leaves the old XMP in place.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::{convert, dng};

/// One read-modify-write at a time, so two quick changes to the same file can't interleave.
pub(crate) static WRITE: Mutex<()> = Mutex::new(());

const NS_XMP: (&str, &str) = ("xmp", "http://ns.adobe.com/xap/1.0/");
const NS_CRS: (&str, &str) = ("crs", "http://ns.adobe.com/camera-raw-settings/1.0/");
const JPEG_XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const EMPTY: &str = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Index\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"/>\n </rdf:RDF>\n</x:xmpmeta>\n";

enum Store {
    Sidecar(PathBuf),
    Tiff,
    Jpeg,
}

fn store(path: &Path) -> Result<Store, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        _ if convert::is_raw(path) => Ok(Store::Sidecar(path.with_extension("xmp"))),
        "dng" | "tif" | "tiff" => Ok(Store::Tiff),
        "jpg" | "jpeg" => Ok(Store::Jpeg),
        _ => Err(format!("Index can't write into .{ext} files; use Camera Raw or Bridge for this one")),
    }
}

/// The photo's XMP packet, if it has one.
pub fn read(path: &Path) -> Result<Option<String>, String> {
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).trim_end_matches('\0').to_string();
    Ok(match store(path)? {
        Store::Sidecar(side) => fs::read_to_string(&side).ok(),
        Store::Tiff => match dng::xmp_location(path).map_err(|e| e.to_string())? {
            Some(at) => Some(text(read_at(path, at.pos, at.len).map_err(|e| e.to_string())?)),
            None => None,
        },
        Store::Jpeg => {
            // The XMP sits in the first segments; 256 KB covers it after an EXIF segment with a thumbnail.
            let mut head = Vec::new();
            File::open(path).and_then(|f| f.take(256 << 10).read_to_end(&mut head)).map_err(|e| e.to_string())?;
            jpeg_xmp(&head).map(|r| text(head[r].to_vec()))
        }
    })
}

/// Reads the photo's XMP (or an empty one), lets `change` rewrite it, and writes it back.
pub fn update(path: &Path, change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let old = read(path)?;
    let new = change(old.as_deref().unwrap_or(EMPTY))?;
    let io = |e: io::Error| e.to_string();
    match store(path)? {
        Store::Sidecar(side) => replace(&side, new.as_bytes()).map_err(io),
        Store::Tiff => {
            if old.is_none() {
                return Err("this file has no XMP block to update".into());
            }
            append_tiff(path, &packet(&new)).map_err(io)
        }
        Store::Jpeg => {
            let bytes = fs::read(path).map_err(io)?;
            replace(path, &with_jpeg_xmp(&bytes, &packet(&new))?).map_err(io)
        }
    }
}

fn read_at(path: &Path, pos: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(pos))?;
    let mut b = vec![0; len];
    f.read_exact(&mut b)?;
    Ok(b)
}

/// Written next to the target and renamed over it, so the target is never half-written.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.index-tmp", path.file_name().unwrap_or_default().to_string_lossy()));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Embedded XMP is wrapped in an xpacket with padding, so Adobe's tools can later grow it in place.
fn packet(xmp: &str) -> Vec<u8> {
    let body = xmp.trim();
    let body = if body.starts_with("<?xpacket") { body.to_string() } else {
        format!("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n{body}\n{}<?xpacket end=\"w\"?>", " ".repeat(2048))
    };
    body.into_bytes()
}

fn append_tiff(path: &Path, packet: &[u8]) -> io::Result<()> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let at = dng::xmp_location(path)?.ok_or_else(|| bad("no XMP tag"))?;
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let mut end = f.seek(SeekFrom::End(0))?;
    if end % 2 == 1 {
        f.write_all(&[0])?; // TIFF values start on a word boundary
        end += 1;
    }
    let off = u32::try_from(end).map_err(|_| bad("file larger than 4 GB"))?;
    let len = u32::try_from(packet.len()).map_err(|_| bad("XMP too large"))?;
    f.write_all(packet)?;
    f.sync_data()?; // the new packet is on disk before the tag points at it
    let (len, off) = if at.le { (len.to_le_bytes(), off.to_le_bytes()) } else { (len.to_be_bytes(), off.to_be_bytes()) };
    f.seek(SeekFrom::Start(at.entry + 4))?;
    f.write_all(&len)?;
    f.write_all(&off)?;
    f.sync_data()
}

/// Byte range of the XMP packet inside a JPEG's APP1 segment.
fn jpeg_xmp(b: &[u8]) -> Option<Range<usize>> {
    jpeg_segments(b).into_iter().find_map(|(marker, r)| {
        (marker == 0xE1 && b[r.clone()].starts_with(JPEG_XMP)).then(|| r.start + JPEG_XMP.len()..r.end)
    })
}

/// (marker, payload range) of each segment before the image data.
pub(crate) fn jpeg_segments(b: &[u8]) -> Vec<(u8, Range<usize>)> {
    let mut out = Vec::new();
    if !b.starts_with(&[0xFF, 0xD8]) {
        return out;
    }
    let mut i = 2;
    while i + 4 <= b.len() && b[i] == 0xFF {
        let marker = b[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            break; // start of scan / end of image
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 || i + 2 + len > b.len() {
            break;
        }
        out.push((marker, i + 4..i + 2 + len));
        i += 2 + len;
    }
    out
}

/// The JPEG with its XMP segment replaced, or inserted after the leading APP0/APP1 segments.
fn with_jpeg_xmp(b: &[u8], packet: &[u8]) -> Result<Vec<u8>, String> {
    let segments = jpeg_segments(b);
    if segments.is_empty() {
        return Err("not a JPEG file".into());
    }
    let len = 2 + JPEG_XMP.len() + packet.len();
    let len = u16::try_from(len).map_err(|_| "the XMP is too large for a JPEG segment".to_string())?;
    let mut seg = vec![0xFF, 0xE1];
    seg.extend(len.to_be_bytes());
    seg.extend(JPEG_XMP);
    seg.extend(packet);
    // Whole segment ranges include the 4 marker and length bytes before the payload.
    let whole = |r: &Range<usize>| r.start - 4..r.end;
    let (cut, at) = match segments.iter().find(|(m, r)| *m == 0xE1 && b[r.clone()].starts_with(JPEG_XMP)) {
        Some((_, r)) => (whole(r), whole(r).start),
        None => {
            let after = segments.iter().take_while(|(m, _)| matches!(m, 0xE0 | 0xE1)).last().map_or(2, |(_, r)| r.end);
            (after..after, after)
        }
    };
    Ok([&b[..at], &seg, &b[cut.end..]].concat())
}

/// A top-level property: `crs:Exposure2012="+0.50"` (value kept escaped) or a whole `<crs:ToneCurvePV2012>` element.
#[derive(Clone, Debug, PartialEq)]
pub enum Prop {
    Attr(String, String),
    Elem(String, String),
}

impl Prop {
    pub fn name(&self) -> &str {
        match self {
            Prop::Attr(n, _) | Prop::Elem(n, _) => n,
        }
    }
}

/// `&`, `<` and `"` escaped for a double-quoted attribute.
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// A tag's attributes as (name, escaped value). A broken attribute is an error: dropping it would lose data.
fn attrs(tag: &BytesStart) -> Result<Vec<(String, String)>, String> {
    tag.attributes()
        .with_checks(false)
        .map(|a| {
            let a = a.map_err(|e| format!("unreadable XMP: {e}"))?;
            Ok((a.key.as_ref().to_string(), a.value.replace('"', "&quot;")))
        })
        .collect()
}

/// A top-level `rdf:Description` (child of `rdf:RDF`): its tag, and its property elements.
struct Walk<'a> {
    xmp: &'a str,
    reader: Reader<&'a [u8]>,
    stack: Vec<String>,
}

enum Item<'a> {
    /// A top-level Description's start tag; `empty` when self-closing.
    Desc { tag: BytesStart<'a>, range: Range<usize>, empty: bool },
    /// A property element directly inside one, with its whole range.
    Child { name: String, range: Range<usize> },
}

impl<'a> Walk<'a> {
    fn new(xmp: &'a str) -> Self {
        Walk { xmp, reader: Reader::from_reader(xmp.as_bytes()), stack: Vec::new() }
    }

    fn next(&mut self) -> Result<Option<Item<'a>>, String> {
        loop {
            let before = self.reader.buffer_position() as usize;
            let event = self.reader.read_event().map_err(|e| format!("unreadable XMP: {e}"))?;
            let after = self.reader.buffer_position() as usize;
            let in_desc = self.stack.len() >= 2
                && self.stack[self.stack.len() - 1] == "rdf:Description"
                && self.stack[self.stack.len() - 2] == "rdf:RDF";
            match event {
                Event::Eof => return Ok(None),
                Event::Start(e) | Event::Empty(e) if in_desc => {
                    let name = e.name().as_ref().to_string();
                    if !self.xmp[before..after].ends_with("/>") {
                        self.skip(&name)?;
                    }
                    let end = self.reader.buffer_position() as usize;
                    return Ok(Some(Item::Child { name, range: before..end }));
                }
                Event::Start(e) => {
                    let name = e.name().as_ref().to_string();
                    let top = name == "rdf:Description" && self.stack.last().is_some_and(|p| p == "rdf:RDF");
                    self.stack.push(name);
                    if top {
                        return Ok(Some(Item::Desc { tag: e, range: before..after, empty: false }));
                    }
                }
                Event::Empty(e) => {
                    if e.name().as_ref() == "rdf:Description" && self.stack.last().is_some_and(|p| p == "rdf:RDF") {
                        return Ok(Some(Item::Desc { tag: e, range: before..after, empty: true }));
                    }
                }
                Event::End(_) => {
                    self.stack.pop();
                }
                _ => {}
            }
        }
    }

    /// Past the end tag of the element just started.
    fn skip(&mut self, name: &str) -> Result<(), String> {
        let mut depth = 1;
        while depth > 0 {
            match self.reader.read_event().map_err(|e| format!("unreadable XMP: {e}"))? {
                Event::Start(e) if e.name().as_ref() == name => depth += 1,
                Event::End(e) if e.name().as_ref() == name => depth -= 1,
                Event::Eof => return Err("unreadable XMP: unclosed element".into()),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Every top-level property whose name passes `keep`, in document order.
pub fn props(xmp: &str, keep: impl Fn(&str) -> bool) -> Result<Vec<Prop>, String> {
    let mut walk = Walk::new(xmp);
    let mut out = Vec::new();
    while let Some(item) = walk.next()? {
        match item {
            Item::Desc { tag, .. } => {
                out.extend(attrs(&tag)?.into_iter().filter(|(k, _)| keep(k)).map(|(k, v)| Prop::Attr(k, v)));
            }
            Item::Child { name, range } if keep(&name) => out.push(Prop::Elem(name, xmp[range].to_string())),
            Item::Child { .. } => {}
        }
    }
    Ok(out)
}

/// Drops every top-level property `drop` names, then adds `add` to the first Description, declaring the namespaces.
pub fn edit(xmp: &str, drop: impl Fn(&str) -> bool, add: &[Prop], namespaces: &[(&str, &str)]) -> Result<String, String> {
    let mut walk = Walk::new(xmp);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut first = true;
    while let Some(item) = walk.next()? {
        match item {
            Item::Desc { tag, range, empty } => {
                let own = attrs(&tag)?;
                let mut text = String::from("<rdf:Description");
                for (key, value) in own.iter().filter(|(k, _)| !drop(k)) {
                    text += &format!(" {key}=\"{value}\"");
                }
                let mut elems = String::new();
                if first {
                    // Declared here, or on x:xmpmeta / rdf:RDF above it.
                    for (prefix, uri) in namespaces {
                        let ns = format!("xmlns:{prefix}");
                        if !own.iter().any(|(k, _)| *k == ns) && !xmp[..range.start].contains(&format!("{ns}=")) {
                            text += &format!(" {ns}=\"{uri}\"");
                        }
                    }
                    for p in add {
                        match p {
                            Prop::Attr(k, v) => text += &format!("\n   {k}=\"{v}\""),
                            Prop::Elem(_, xml) => elems += &format!("\n   {xml}"),
                        }
                    }
                }
                text += match (empty, elems.is_empty()) {
                    (true, true) => "/>".to_string(),
                    (true, false) => format!(">{elems}\n  </rdf:Description>"),
                    (false, _) => format!(">{elems}"),
                }
                .as_str();
                edits.push((range, text));
                first = false;
            }
            Item::Child { name, range } if drop(&name) => edits.push((range, String::new())),
            Item::Child { .. } => {}
        }
    }
    if first {
        return Err("the XMP has no rdf:Description".into());
    }
    let mut out = xmp.to_string();
    for (range, text) in edits.into_iter().rev() {
        out.replace_range(range, &text);
    }
    Ok(out)
}

/// Sets (Some) or removes (None) simple `xmp:` values such as Rating and Label, and stamps MetadataDate.
pub fn set_values(xmp: &str, values: &[(&str, Option<String>)]) -> Result<String, String> {
    let mut add: Vec<Prop> = values.iter().filter_map(|(k, v)| v.as_ref().map(|v| Prop::Attr(k.to_string(), escape(v)))).collect();
    add.push(Prop::Attr("xmp:MetadataDate".into(), now()));
    let names: Vec<&str> = values.iter().map(|(k, _)| *k).chain(["xmp:MetadataDate"]).collect();
    edit(xmp, |n| names.contains(&n), &add, &[NS_XMP])
}

/// Rating and label as Bridge reads them from XMP: no rating is 0, an empty label is none.
pub fn rating_label(xmp: &str) -> (i64, Option<String>) {
    let rating = dng::xmp_value(xmp, "xmp:Rating").and_then(|v| v.parse::<f64>().ok()).map_or(0, |r| r as i64);
    let label = dng::xmp_value(xmp, "xmp:Label").filter(|l| !l.is_empty()).map(str::to_string);
    (rating, label)
}

/// Settings that belong to one photo and never travel: its raw file's name, whether they're baked in.
const OWN: &[&str] = &["crs:RawFileName", "crs:AlreadyApplied", "crs:HasSettings"];

/// Camera Raw's copy/paste groups, matched on the start of the property name (first match wins).
const GROUPS: &[(&str, &[&str])] = &[
    ("Crop", &["Crop", "HasCrop"]),
    ("Spot removal", &["Retouch"]),
    ("Masks", &["MaskGroup", "PaintBased", "GradientBased", "CircularGradient"]),
    ("Lens blur", &["LensBlur"]),
    ("Effects", &["PostCropVignette", "Grain"]),
    ("Color mixer", &["HueAdjustment", "SaturationAdjustment", "LuminanceAdjustment", "GrayMixer", "PointColors"]),
    ("Color grading", &["ColorGrade", "SplitToning"]),
    ("Detail", &["Sharpen", "Sharpness", "LuminanceSmoothing", "LuminanceNoise", "ColorNoise", "NoiseReduction"]),
    ("Calibration", &["ShadowTint", "RedHue", "RedSaturation", "GreenHue", "GreenSaturation", "BlueHue", "BlueSaturation"]),
    ("Optics", &["Lens", "AutoLateralCA", "ChromaticAberration", "Defringe", "Vignette"]),
    ("Geometry", &["Perspective", "Upright"]),
    ("Tone curve", &["ToneCurve", "Parametric", "CurveRefine"]),
    ("White balance", &["WhiteBalance", "Temperature", "Tint", "IncrementalTemperature", "IncrementalTint"]),
    (
        "Basic tone",
        &["Exposure", "Contrast", "Highlights", "Shadows", "Whites", "Blacks", "Texture", "Clarity", "Dehaze", "Vibrance",
          "Saturation", "Brightness", "FillLight", "HighlightRecovery", "AutoTone"],
    ),
    ("Profile & process", &["ProcessVersion", "Version", "CameraProfile", "Look", "ConvertToGrayscale", "Treatment"]),
];
pub const OTHER: &str = "Other";

/// The paste dialog's group for a `crs:` property.
pub fn group(name: &str) -> &'static str {
    let local = name.strip_prefix("crs:").unwrap_or(name);
    GROUPS.iter().find(|(_, starts)| starts.iter().any(|s| local.starts_with(s))).map_or(OTHER, |(g, _)| g)
}

/// The photo's Camera Raw settings that can travel to another photo.
pub fn develop(xmp: &str) -> Result<Vec<Prop>, String> {
    props(xmp, |n| n.starts_with("crs:") && !OWN.contains(&n))
}

/// Replaces the target's settings in `groups` with `settings`' (a group the source lacks resets to default), keeps
/// everything else, and marks the photo as edited.
pub fn paste(xmp: &str, settings: &[Prop], groups: &[String]) -> Result<String, String> {
    let chosen = |n: &str| n.starts_with("crs:") && !OWN.contains(&n) && groups.iter().any(|g| g == group(n));
    let mut add: Vec<Prop> = settings.iter().filter(|p| chosen(p.name())).cloned().collect();
    add.push(Prop::Attr("crs:HasSettings".into(), "True".into()));
    add.push(Prop::Attr("xmp:MetadataDate".into(), now()));
    let edited = edit(xmp, |n| chosen(n) || n == "crs:HasSettings" || n == "xmp:MetadataDate", &add, &[NS_CRS, NS_XMP])?;
    Ok(edited)
}

/// Now as an XMP date, in UTC.
fn now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    iso(secs)
}

/// Unix seconds as `2026-12-10T13:05:09Z` (H. Hinnant's civil_from_days).
fn iso(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDECAR: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
   xmp:Rating="2"
   xmp:Label="Review"
   crs:RawFileName="a.NEF"
   crs:Exposure2012="+0.50"
   crs:CropTop="0.1"
   crs:HasCrop="True">
   <crs:ToneCurvePV2012>
    <rdf:Seq>
     <rdf:li>0, 0</rdf:li>
     <rdf:li>255, 255</rdf:li>
    </rdf:Seq>
   </crs:ToneCurvePV2012>
   <dc:subject><rdf:Bag><rdf:li>kept</rdf:li></rdf:Bag></dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#;

    #[test]
    fn dates() {
        assert_eq!(iso(1796824901), "2026-12-09T14:01:41Z");
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn rating_and_label_are_set_and_removed() {
        let x = set_values(SIDECAR, &[("xmp:Rating", Some("5".into())), ("xmp:Label", None)]).unwrap();
        assert_eq!(rating_label(&x), (5, None));
        assert!(x.contains("crs:Exposure2012=\"+0.50\"") && x.contains("<rdf:li>kept</rdf:li>") && x.contains("xmp:MetadataDate="));
        let fresh = set_values(EMPTY, &[("xmp:Label", Some("Approved & <Done>".into()))]).unwrap();
        assert!(fresh.contains("xmlns:xmp=") && fresh.contains("xmp:Label=\"Approved &amp; &lt;Done>\""), "{fresh}");
        assert!(props(&fresh, |_| true).is_ok(), "still well-formed");
    }

    #[test]
    fn develop_settings_paste_by_group() {
        let source = develop(SIDECAR).unwrap();
        let names: Vec<_> = source.iter().map(Prop::name).collect();
        assert_eq!(names, ["crs:Exposure2012", "crs:CropTop", "crs:HasCrop", "crs:ToneCurvePV2012"]);
        assert_eq!((group("crs:Exposure2012"), group("crs:CropTop"), group("crs:PostCropVignetteAmount")), ("Basic tone", "Crop", "Effects"));
        assert_eq!((group("crs:SaturationAdjustmentRed"), group("crs:Saturation"), group("crs:Whatever")), ("Color mixer", "Basic tone", OTHER));

        let target = SIDECAR.replace("+0.50", "-1.00").replace("0.1", "0.3").replace("<rdf:li>0, 0</rdf:li>", "<rdf:li>9, 9</rdf:li>");
        let groups = vec!["Basic tone".to_string(), "Tone curve".to_string()];
        let out = paste(&target, &source, &groups).unwrap();
        assert!(out.contains("crs:Exposure2012=\"+0.50\"") && out.contains("<rdf:li>0, 0</rdf:li>"), "pasted: {out}");
        assert!(out.contains("crs:CropTop=\"0.3\""), "crop wasn't ticked, so the target keeps its own");
        assert!(out.contains("crs:RawFileName=\"a.NEF\"") && out.contains("xmp:Rating=\"2\"") && out.contains("crs:HasSettings=\"True\""));
        assert_eq!(develop(&out).unwrap().len(), source.len(), "no duplicates: {out}");
    }

    #[test]
    fn jpeg_xmp_is_replaced_or_inserted() {
        // SOI, APP0 (JFIF), a fake scan.
        let jpeg = [&[0xFF, 0xD8, 0xFF, 0xE0, 0, 4, b'J', b'F'][..], &[0xFF, 0xDA, 0, 2, 1, 2, 3]].concat();
        let one = with_jpeg_xmp(&jpeg, b"<x/>").unwrap();
        assert_eq!(&one[one.len() - 7..], &[0xFF, 0xDA, 0, 2, 1, 2, 3], "image data untouched");
        assert_eq!(&one[jpeg_xmp(&one).unwrap()], b"<x/>");
        let two = with_jpeg_xmp(&one, b"<longer/>").unwrap();
        assert_eq!(&two[jpeg_xmp(&two).unwrap()], b"<longer/>");
        assert_eq!(two.len(), one.len() + 5, "replaced, not added");
    }

    /// Rating, label and a pasted setting round-trip through copies of real files; skipped where they're absent.
    #[test]
    fn writes_into_copies_of_real_files() {
        let home = Path::new(&std::env::var("USERPROFILE").unwrap()).to_path_buf();
        let dir = std::env::temp_dir().join(format!("index-xmp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let raw = home.join(r"Pictures\test\raw\20260420_0139.NEF");
        let dng = home.join(r"Downloads\test\20250710_0005-HDR.dng");
        let jpg = fs::read_dir(home.join(r"Pictures\test\jpeg")).ok().and_then(|d| {
            d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")))
        });
        let mut tried = 0;
        for src in [Some(raw.clone()), Some(raw.with_extension("xmp")), Some(dng), jpg].into_iter().flatten() {
            if src.is_file() && !std::fs::metadata(&src).is_ok_and(|m| crate::fs::online_only(&m)) {
                fs::copy(&src, dir.join(src.file_name().unwrap())).unwrap();
            }
        }
        for copy in fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()) {
            if copy.extension().is_some_and(|x| x.eq_ignore_ascii_case("xmp")) {
                continue;
            }
            let before = fs::metadata(&copy).unwrap().len();
            update(&copy, |x| set_values(x, &[("xmp:Rating", Some("4".into())), ("xmp:Label", Some("Second".into()))])).unwrap();
            let settings = vec![Prop::Attr("crs:Exposure2012".into(), "+1.25".into())];
            update(&copy, |x| paste(x, &settings, &["Basic tone".into()])).unwrap();
            let xmp = read(&copy).unwrap().unwrap();
            assert_eq!(rating_label(&xmp), (4, Some("Second".into())), "{}", copy.display());
            assert!(xmp.contains("crs:Exposure2012=\"+1.25\""), "{}", copy.display());
            if copy.extension().is_some_and(|x| x.eq_ignore_ascii_case("dng")) {
                let i = dng::info(&copy, true).unwrap();
                assert!(!i.previews.is_empty() && dng::jpeg(&copy, 256).is_ok(), "previews still decode");
                assert_eq!((i.rating, i.label.as_deref()), (Some(4), Some("Second")));
            } else if !convert::is_raw(&copy) {
                assert!(fs::metadata(&copy).unwrap().len() > before / 2, "image data kept");
            }
            tried += 1;
        }
        fs::remove_dir_all(&dir).unwrap();
        eprintln!("wrote XMP into {tried} copies");
    }
}
