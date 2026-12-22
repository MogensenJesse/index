//! Reads and writes a photo's XMP the way Camera Raw does, so ratings, labels and develop settings change without an
//! Adobe app: the `.xmp` sidecar for raw files, the XMP inside DNG, TIFF and JPEG files. Any other file's is kept in
//! its folder's labels file (labels.rs), which only Index reads.
//! Writes never touch image data: sidecars and JPEGs are written to a temp file and renamed over; a DNG/TIFF gets the
//! new packet appended and its XMP tag pointed at it, so a crash midway leaves the old XMP in place.
use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::fs::{is_raw, write_durable};
use crate::{bad, dates, jpeg, labels, tiff};

/// One read-modify-write at a time, so two quick changes to the same file can't interleave.
pub(crate) static WRITE: Mutex<()> = Mutex::new(());

pub(crate) const NS_XMP: (&str, &str) = ("xmp", "http://ns.adobe.com/xap/1.0/");
pub(crate) const NS_CRS: (&str, &str) = ("crs", "http://ns.adobe.com/camera-raw-settings/1.0/");
const JPEG_XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const EMPTY: &str = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Index\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"/>\n </rdf:RDF>\n</x:xmpmeta>\n";

enum Store {
    Sidecar(PathBuf),
    Tiff,
    Jpeg,
    Folder,
}

fn store(path: &Path) -> Store {
    match crate::fs::ext(path).as_str() {
        _ if is_raw(path) => Store::Sidecar(path.with_extension("xmp")),
        "dng" | "tif" | "tiff" => Store::Tiff,
        "jpg" | "jpeg" => Store::Jpeg,
        _ => Store::Folder,
    }
}

/// Whether the file's XMP is kept in its folder's labels file rather than in or next to the file.
pub fn in_folder(path: &Path) -> bool {
    matches!(store(path), Store::Folder)
}

/// Camera Raw settings only go where Camera Raw reads them: not into the folder's labels file.
pub fn develops(path: &Path) -> Result<(), String> {
    match in_folder(path) {
        true => Err(format!("Camera Raw doesn't open .{} files", crate::fs::ext(path))),
        false => Ok(()),
    }
}

/// The photo's XMP packet, if it has one. Only a missing sidecar counts as none: one that can't be read is an error,
/// or the next write would replace its settings. A photo holding its XMP isn't read while it's online-only: that would
/// download it, and every other write would wait.
pub fn read(path: &Path) -> Result<Option<String>, String> {
    let io = |e: io::Error| e.to_string();
    match store(path) {
        Store::Sidecar(side) => match fs::read_to_string(&side) {
            Ok(x) => Ok(Some(x)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("couldn't read {}: {e}", crate::fs::name(&side))),
        },
        Store::Folder => labels::get(path),
        _ if !path.exists() => Err("it isn't there anymore".into()),
        _ if !crate::fs::is_local(path) => Err("it's online-only: download it first".into()),
        Store::Tiff => tiff::xmp(path).map_err(io),
        Store::Jpeg => jpeg_xmp(path, &jpeg::head(path).map_err(io)?).map_err(io),
    }
}

/// A JPEG's XMP, from its first segments (`head`), or from the whole file when they run on past it (big EXIF or
/// Photoshop data before the XMP).
pub fn jpeg_xmp(path: &Path, head: &[u8]) -> io::Result<Option<String>> {
    match in_jpeg(head) {
        None if jpeg::cut_short(head) => Ok(in_jpeg(&fs::read(path)?)),
        x => Ok(x),
    }
}

/// The XMP in a JPEG's segments.
fn in_jpeg(jpeg: &[u8]) -> Option<String> {
    jpeg::app1(jpeg, JPEG_XMP).map(|r| String::from_utf8_lossy(&jpeg[r]).trim_end_matches('\0').to_string())
}

/// The photo's Camera Raw settings; none without XMP.
pub fn develop_of(path: &Path) -> Result<Vec<Prop>, String> {
    match read(path)? {
        Some(x) if !x.is_empty() => develop(&x),
        _ => Ok(Vec::new()),
    }
}

/// Settings as one number, the same on every run and version (see `crate::fnv`): what a render is of, what My Style
/// wrote.
pub fn fingerprint(settings: &[Prop]) -> u64 {
    crate::fnv(settings.iter().flat_map(|p| {
        let (Prop::Attr(n, v) | Prop::Elem(n, v)) = p;
        n.bytes().chain([0]).chain(v.bytes()).chain([0])
    }))
}

/// Reads the photo's XMP (or an empty one), lets `change` rewrite it, and writes it back. The history keeps what it
/// held before (see history.rs).
pub fn update(path: &Path, change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let _one = WRITE.lock().unwrap();
    let io = |e: io::Error| e.to_string();
    let store = store(path);
    // A JPEG is read whole, once: it's written back whole, and its XMP is taken from what's written back.
    let jpeg = match store {
        Store::Jpeg if crate::fs::is_local(path) => fs::read(path).map_err(io)?,
        _ => Vec::new(),
    };
    let old = if jpeg.is_empty() { read(path)? } else { in_jpeg(&jpeg) };
    let new = change(old.as_deref().unwrap_or(EMPTY))?;
    match store {
        Store::Sidecar(side) => write_durable(&side, new.as_bytes()).map_err(io)?,
        Store::Tiff => {
            if old.is_none() {
                return Err("this file has no XMP block to update".into());
            }
            append_tiff(path, &packet(&new)).map_err(io)?
        }
        Store::Jpeg => write_durable(path, &with_jpeg_xmp(&jpeg, &packet(&new))?).map_err(io)?,
        Store::Folder => labels::set(path, Some(&new))?,
    }
    crate::history::wrote(path, old.as_deref(), Some(&new));
    Ok(())
}

/// Puts `xmp` back as the photo's XMP, as undo does; None: it had none, so a raw file's sidecar goes.
pub fn restore(path: &Path, xmp: Option<&str>) -> Result<(), String> {
    match (store(path), xmp) {
        (_, Some(x)) => update(path, |_| Ok(x.to_string())),
        (Store::Sidecar(side), None) => {
            let _one = WRITE.lock().unwrap();
            let old = read(path)?;
            match fs::remove_file(&side) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => crate::history::wrote(path, old.as_deref(), None),
            }
            Ok(())
        }
        (Store::Folder, None) => {
            let _one = WRITE.lock().unwrap();
            let old = read(path)?;
            labels::set(path, None)?;
            crate::history::wrote(path, old.as_deref(), None);
            Ok(())
        }
        // ponytail: a JPEG that had no XMP gets an empty one back, not none: no XMP to lose either way.
        (_, None) => update(path, |_| Ok(EMPTY.to_string())),
    }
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
    let at = tiff::xmp_location(path)?.ok_or_else(|| bad("no XMP tag"))?;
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

/// The JPEG with its XMP segment replaced, or inserted after the leading APP0/APP1 segments.
fn with_jpeg_xmp(b: &[u8], packet: &[u8]) -> Result<Vec<u8>, String> {
    let segments = jpeg::segments(b);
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
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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
pub(crate) fn attrs(tag: &BytesStart) -> Result<Vec<(String, String)>, String> {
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
pub(crate) fn props(xmp: &str, keep: impl Fn(&str) -> bool) -> Result<Vec<Prop>, String> {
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
pub(crate) fn edit(xmp: &str, drop: impl Fn(&str) -> bool, add: &[Prop], namespaces: &[(&str, &str)]) -> Result<String, String> {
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
    add.push(Prop::Attr("xmp:MetadataDate".into(), dates::now_iso()));
    let names: Vec<&str> = values.iter().map(|(k, _)| *k).chain(["xmp:MetadataDate"]).collect();
    edit(xmp, |n| names.contains(&n), &add, &[NS_XMP])
}

/// Rating and label as Bridge reads them from XMP: no rating is 0, an empty label is none.
pub fn rating_label(xmp: &str) -> (i64, Option<String>) {
    let rating = value(xmp, "xmp:Rating").and_then(|v| v.parse::<f64>().ok()).map_or(0, |r| r as i64);
    let label = value(xmp, "xmp:Label").filter(|l| !l.is_empty()).map(str::to_string);
    (rating, label)
}

/// `key="value"` or `<key>value</key>`: a quick look that needs no XML parse (the listing reads every photo's).
pub(crate) fn value<'a>(xmp: &'a str, key: &str) -> Option<&'a str> {
    if let Some(i) = xmp.find(&format!("{key}=\"")) {
        return xmp[i + key.len() + 2..].split('"').next();
    }
    let open = format!("<{key}>");
    let i = xmp.find(&open)?;
    xmp[i + open.len()..].split('<').next()
}

/// Settings that belong to one photo and never travel: its raw file's name, whether they're baked in.
pub(crate) const OWN: &[&str] = &["crs:RawFileName", "crs:AlreadyApplied", "crs:HasSettings"];

/// What Copy settings can paste, in Camera Raw's panel order: (group, setting, pasted unless unticked, the property names
/// it starts). Off by default: what belongs to one photo's framing and content, and settings Index doesn't know.
const PARTS: &[(&str, &str, bool, &[&str])] = &[
    ("Profile & process", "Process version", true, &["ProcessVersion", "Version", "CompatibleVersion"]),
    ("Profile & process", "Profile", true, &["CameraProfile", "Look", "OverrideLookVignette"]),
    ("Profile & process", "Black & white", true, &["ConvertToGrayscale", "Treatment"]),
    ("Profile & process", "HDR", true, &["HDR", "SDR"]),
    ("White balance", "White balance", true, &["WhiteBalance", "Temperature", "Tint", "IncrementalTemperature", "IncrementalTint"]),
    ("Light", "Exposure", true, &["Exposure", "Brightness"]),
    ("Light", "Contrast", true, &["Contrast"]),
    ("Light", "Highlights", true, &["Highlights", "HighlightRecovery"]),
    ("Light", "Shadows", true, &["Shadows", "FillLight"]),
    ("Light", "Whites", true, &["Whites"]),
    ("Light", "Blacks", true, &["Blacks"]),
    ("Presence", "Texture", true, &["Texture"]),
    ("Presence", "Clarity", true, &["Clarity"]),
    ("Presence", "Dehaze", true, &["Dehaze"]),
    ("Presence", "Vibrance", true, &["Vibrance"]),
    ("Presence", "Saturation", true, &["Saturation"]),
    ("Tone curve", "Tone curve", true, &["ToneCurve", "Parametric", "CurveRefine"]),
    ("Color", "Color mixer", true, &["HueAdjustment", "SaturationAdjustment", "LuminanceAdjustment", "GrayMixer"]),
    ("Color", "Point color", true, &["PointColors", "ColorVariance"]),
    ("Color", "Color grading", true, &["ColorGrade", "SplitToning"]),
    ("Detail", "Sharpening", true, &["Sharpen", "Sharpness"]),
    ("Detail", "Noise reduction", true, &["LuminanceSmoothing", "LuminanceNoise"]),
    ("Detail", "Color noise reduction", true, &["ColorNoise"]),
    // Camera Raw's Enhance filters (AI Denoise, Raw Details, Super Resolution), worked out per photo.
    ("Detail", "AI Denoise and Enhance", false, &["FilterList", "AllowFilters"]),
    ("Optics", "Lens corrections", true, &["LensProfile", "LensManual"]),
    ("Optics", "Chromatic aberration", true, &["AutoLateralCA", "ChromaticAberration", "Defringe"]),
    ("Optics", "Lens vignetting", true, &["Vignette"]),
    ("Geometry", "Upright", false, &["PerspectiveUpright", "Upright"]),
    ("Geometry", "Transform", false, &["Perspective"]),
    ("Effects", "Post-crop vignetting", true, &["PostCropVignette"]),
    ("Effects", "Grain", true, &["Grain"]),
    ("Effects", "Glow", true, &["Glow"]),
    ("Calibration", "Calibration", true, &["ShadowTint", "RedHue", "RedSaturation", "GreenHue", "GreenSaturation", "BlueHue", "BlueSaturation"]),
    ("Crop", "Crop", false, &["Crop", "HasCrop"]),
    ("Spot removal", "Spot removal", false, &["Retouch"]),
    ("Masks", "Masks", false, &["MaskGroup"]), // one part per mask: see `masks`
    ("Masks", "Older local adjustments", false, &["PaintBased", "GradientBased", "CircularGradient"]),
    ("Lens blur", "Lens blur", false, &["LensBlur"]),
];
const OTHER: (&str, &str, bool, &[&str]) = ("Other", "Other", false, &[]);

/// The setting a `crs:` property belongs to: the longest matching start wins (SaturationAdjustmentRed is Color mixer,
/// not Saturation).
fn part(name: &str) -> &'static (&'static str, &'static str, bool, &'static [&'static str]) {
    let local = name.strip_prefix("crs:").unwrap_or(name);
    PARTS
        .iter()
        .flat_map(|p| p.3.iter().filter(|s| local.starts_with(**s)).map(move |s| (s.len(), p)))
        .max_by_key(|(n, _)| *n)
        .map_or(&OTHER, |(_, p)| p)
}

/// The photo's Camera Raw settings that can travel to another photo.
pub fn develop(xmp: &str) -> Result<Vec<Prop>, String> {
    props(xmp, |n| n.starts_with("crs:") && !OWN.contains(&n))
}

/// Camera Raw's masks (version 14 on): an `rdf:Seq` with one `rdf:li` per mask, named by its CorrectionName.
const MASKS: &str = "crs:MaskGroupBasedCorrections";

/// Each mask in a MaskGroupBasedCorrections element, as (its part's name, its whole `rdf:li`). The part is named
/// `Mask “Sky”` (an unnamed one `Mask 2`), so a mask can't share a name with a setting; a repeat gets " (2)".
fn masks(xml: &str) -> Result<Vec<(String, &str)>, String> {
    let mut reader = Reader::from_reader(xml.as_bytes());
    let (mut depth, mut start, mut items) = (0, 0, Vec::new());
    loop {
        let before = reader.buffer_position() as usize;
        match reader.read_event().map_err(|e| format!("unreadable XMP: {e}"))? {
            Event::Start(e) => {
                depth += 1;
                if depth == 3 && e.name().as_ref() == "rdf:li" {
                    start = before;
                }
            }
            Event::End(e) => {
                if depth == 3 && e.name().as_ref() == "rdf:li" {
                    items.push(&xml[start..reader.buffer_position() as usize]);
                }
                depth -= 1;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut out: Vec<(String, &str)> = Vec::new();
    for (i, li) in items.into_iter().enumerate() {
        let name = mask_name(li);
        let name = name.map_or(format!("Mask {}", i + 1), |n| format!("Mask “{}”", quick_xml::escape::unescape(n).map_or(n.into(), |n| n.into_owned())));
        let repeats = out.iter().filter(|(n, _)| *n == name || n.starts_with(&format!("{name} ("))).count();
        out.push((if repeats > 0 { format!("{name} ({})", repeats + 1) } else { name }, li));
    }
    Ok(out)
}

/// A mask's own name (its CorrectionName, an attribute or an element, escaped as written) in its `rdf:li`; My Style
/// tells masks apart by it too.
pub(crate) fn mask_name(li: &str) -> Option<&str> {
    value(li, "crs:CorrectionName").filter(|n| !n.is_empty())
}

/// What marks an AI mask (Subject, Sky, Landscape, Objects...), which Camera Raw computes for each photo.
pub(crate) const AI_MASK: &str = "crs:What=\"Mask/Image\"";

/// Data a setting points to by its digest (AI Denoise's, a creative profile's): never a setting of its own, it goes
/// along with the settings that point to it.
fn is_table(name: &str) -> bool {
    name.starts_with("crs:Table_")
}

/// The settings these properties make up, in panel order: (group, setting, pasted by default); masks one by one.
pub fn parts(settings: &[Prop]) -> Vec<(&'static str, String, bool)> {
    let mut out = Vec::new();
    for p in PARTS.iter().chain([&OTHER]).filter(|p| settings.iter().any(|s| !is_table(s.name()) && part(s.name()).1 == p.1)) {
        match settings.iter().find(|s| s.name() == MASKS) {
            Some(Prop::Elem(_, xml)) if p.1 == "Masks" => out.extend(masks(xml).unwrap_or_default().into_iter().map(|(n, _)| (p.0, n, p.2))),
            _ => out.push((p.0, p.1.to_string(), p.2)),
        }
    }
    out
}

/// Camera Raw's defaults again, like Bridge's Clear Settings: every develop setting goes, crop, masks and AI data
/// included; the rating, label, keywords and the rest stay.
pub fn clear_develop(xmp: &str) -> Result<String, String> {
    let add = [Prop::Attr("crs:HasSettings".into(), "False".into()), Prop::Attr("xmp:MetadataDate".into(), dates::now_iso())];
    let develop = |n: &str| n.starts_with("crs:") && n != "crs:RawFileName" && n != "crs:AlreadyApplied";
    edit(xmp, |n| develop(n) || n == "xmp:MetadataDate", &add, &[NS_CRS, NS_XMP])
}

/// The sliders `set_develop` moves, with Camera Raw's range. Temperature (kelvin) and Tint are a raw file's or DNG's;
/// a JPEG's or TIFF's white balance moves by the Incremental ones.
pub const SLIDERS: &[(&str, f64, f64)] = &[
    ("Exposure2012", -5.0, 5.0),
    ("Contrast2012", -100.0, 100.0),
    ("Highlights2012", -100.0, 100.0),
    ("Shadows2012", -100.0, 100.0),
    ("Whites2012", -100.0, 100.0),
    ("Blacks2012", -100.0, 100.0),
    ("Texture", -100.0, 100.0),
    ("Clarity2012", -100.0, 100.0),
    ("Dehaze", -100.0, 100.0),
    ("Vibrance", -100.0, 100.0),
    ("Saturation", -100.0, 100.0),
    ("Temperature", 2000.0, 50000.0),
    ("Tint", -150.0, 150.0),
    ("IncrementalTemperature", -100.0, 100.0),
    ("IncrementalTint", -100.0, 100.0),
];
/// The process version Camera Raw 19 writes; given to a photo that has none, so the sliders mean what they say today.
const PROCESS_VERSION: &str = "15.4";

/// Sliders (`SLIDERS` names, without `crs:`) at these values, written as Camera Raw writes them; Temperature or Tint
/// makes the white balance Custom. Refuses an unknown slider or a value out of range.
pub fn sliders(values: &[(String, f64)]) -> Result<Vec<Prop>, String> {
    let mut add = Vec::new();
    for (name, v) in values {
        let (_, lo, hi) = SLIDERS.iter().find(|(n, ..)| n == name).ok_or_else(|| format!("{name} isn't a slider Index sets"))?;
        if !(*lo..=*hi).contains(v) {
            return Err(format!("{name} {v} is outside {lo} to {hi}"));
        }
        let text = match name.as_str() {
            "Exposure2012" => format!("{v:+.2}"),
            "Temperature" => format!("{}", v.round()),
            _ if v.round() == 0.0 => "0".into(),
            _ => format!("{:+}", v.round() as i64),
        };
        add.push(Prop::Attr(format!("crs:{name}"), text));
    }
    if values.iter().any(|(n, _)| n == "Temperature" || n == "Tint") {
        add.push(Prop::Attr("crs:WhiteBalance".into(), "Custom".into()));
    }
    Ok(add)
}

/// Sets these `sliders` as moving them in Camera Raw would: every other setting stays.
pub fn set_develop(xmp: &str, sliders: &[Prop]) -> Result<String, String> {
    let mut add = sliders.to_vec();
    if value(xmp, "crs:ProcessVersion").is_none() {
        add.push(Prop::Attr("crs:ProcessVersion".into(), PROCESS_VERSION.into()));
    }
    add.push(Prop::Attr("crs:HasSettings".into(), "True".into()));
    add.push(Prop::Attr("xmp:MetadataDate".into(), dates::now_iso()));
    let names: Vec<String> = add.iter().map(|p| p.name().to_string()).collect();
    edit(xmp, |n| names.iter().any(|x| x == n), &add, &[NS_CRS, NS_XMP])
}

/// Whether pasting `chosen` from `settings` brings an AI mask (Subject, Sky...), which Camera Raw must compute again
/// for each photo it lands on.
pub fn pastes_ai_mask(settings: &[Prop], chosen: &[String]) -> Result<bool, String> {
    let Some(Prop::Elem(_, xml)) = settings.iter().find(|p| p.name() == MASKS) else { return Ok(false) };
    Ok(masks(xml)?.iter().any(|(n, li)| chosen.contains(n) && li.contains(AI_MASK)))
}

/// Replaces the target's settings in `chosen` (setting names, as `parts` gives them) with `settings`' (one the source
/// lacks resets to default), keeps everything else, and marks the photo as edited. Chosen masks join the target's
/// own, each in place of one of the same name.
pub fn paste(xmp: &str, settings: &[Prop], chosen: &[String]) -> Result<String, String> {
    let picked = |n: &str| n.starts_with("crs:") && !OWN.contains(&n) && !is_table(n) && chosen.iter().any(|c| c == part(n).1);
    let mut add: Vec<Prop> = settings.iter().filter(|p| picked(p.name())).cloned().collect();
    let source = settings.iter().find_map(|p| match p {
        Prop::Elem(n, xml) if n == MASKS => Some(xml.as_str()),
        _ => None,
    });
    let pasted: Vec<_> = source.map(masks).transpose()?.unwrap_or_default().into_iter().filter(|(n, _)| chosen.contains(n)).collect();
    if !pasted.is_empty() {
        let own = props(xmp, |n| n == MASKS)?;
        let own = match own.first() {
            Some(Prop::Elem(_, xml)) => masks(xml)?,
            _ => Vec::new(),
        };
        let kept = own.iter().filter(|(n, _)| !pasted.iter().any(|(p, _)| p == n));
        let items: Vec<&str> = kept.chain(&pasted).map(|(_, li)| *li).collect();
        add.push(Prop::Elem(MASKS.into(), format!("<{MASKS}>\n    <rdf:Seq>\n     {}\n    </rdf:Seq>\n   </{MASKS}>", items.join("\n     "))));
    }
    let text = |p: &Prop| match p {
        Prop::Attr(_, v) | Prop::Elem(_, v) => v.clone(),
    };
    let pointed: Vec<String> = add.iter().map(text).collect();
    let tables: Vec<Prop> = settings
        .iter()
        .filter(|t| t.name().strip_prefix("crs:Table_").is_some_and(|digest| pointed.iter().any(|x| x.contains(digest))))
        .cloned()
        .collect();
    let table_names: Vec<String> = tables.iter().map(|t| t.name().to_string()).collect();
    add.extend(tables);
    add.push(Prop::Attr("crs:HasSettings".into(), "True".into()));
    add.push(Prop::Attr("xmp:MetadataDate".into(), dates::now_iso()));
    let dropped = |n: &str| {
        picked(n) || (n == MASKS && !pasted.is_empty()) || table_names.iter().any(|t| t == n) || n == "crs:HasSettings" || n == "xmp:MetadataDate"
    };
    edit(xmp, dropped, &add, &[NS_CRS, NS_XMP])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SIDECAR: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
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
    fn quick_values_and_rating_label() {
        let xmp = r#"<rdf:Description xmp:Rating="3" xmp:Label="Select"><xmp:CreatorTool>x</xmp:CreatorTool>"#;
        assert_eq!(value(xmp, "xmp:Rating"), Some("3"));
        assert_eq!(value(xmp, "xmp:Label"), Some("Select"));
        assert_eq!(value(xmp, "xmp:CreatorTool"), Some("x"));
        assert_eq!(value(xmp, "xmp:Nope"), None);
        assert_eq!(rating_label(xmp), (3, Some("Select".into())));
        assert_eq!(rating_label(""), (0, None));
    }

    #[test]
    fn clearing_develop_keeps_rating_label_and_keywords() {
        let x = clear_develop(SIDECAR).unwrap();
        assert_eq!(rating_label(&x), (2, Some("Review".into())));
        assert!(x.contains("<rdf:li>kept</rdf:li>") && x.contains("crs:RawFileName=\"a.NEF\"") && x.contains("crs:HasSettings=\"False\""), "{x}");
        assert!(!x.contains("Exposure2012") && !x.contains("Crop") && !x.contains("ToneCurve"), "{x}");
        assert!(props(&x, |_| true).is_ok(), "still well-formed");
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
    fn develop_settings_paste_by_setting() {
        let source = develop(SIDECAR).unwrap();
        let names: Vec<_> = source.iter().map(Prop::name).collect();
        assert_eq!(names, ["crs:Exposure2012", "crs:CropTop", "crs:HasCrop", "crs:ToneCurvePV2012"]);
        let named = |p: Vec<(&str, String, bool)>| p.into_iter().map(|(g, n, d)| (g.to_string(), n, d)).collect::<Vec<_>>();
        let expect = |v: &[(&str, &str, bool)]| v.iter().map(|(g, n, d)| (g.to_string(), n.to_string(), *d)).collect::<Vec<_>>();
        assert_eq!(named(parts(&source)), expect(&[("Light", "Exposure", true), ("Tone curve", "Tone curve", true), ("Crop", "Crop", false)]), "panel order");
        let of = |n: &str| part(n).1;
        assert_eq!([of("crs:Exposure2012"), of("crs:CropTop"), of("crs:HasCrop"), of("crs:PostCropVignetteAmount"), of("crs:VignetteAmount")], ["Exposure", "Crop", "Crop", "Post-crop vignetting", "Lens vignetting"]);
        assert_eq!([of("crs:SaturationAdjustmentRed"), of("crs:Saturation"), of("crs:PerspectiveUpright"), of("crs:PerspectiveVertical")], ["Color mixer", "Saturation", "Upright", "Transform"]);
        assert_eq!([of("crs:LensBlurActive"), of("crs:LensProfileEnable"), of("crs:ShadowTint"), of("crs:Shadows2012")], ["Lens blur", "Lens corrections", "Calibration", "Shadows"]);
        assert_eq!(part("crs:Whatever"), &OTHER);
        assert!(!part("crs:Whatever").2 && !part("crs:RetouchAreas").2 && !part("crs:MaskGroupBasedCorrections").2, "off by default");

        let target = SIDECAR.replace("+0.50", "-1.00").replace("0.1", "0.3").replace("<rdf:li>0, 0</rdf:li>", "<rdf:li>9, 9</rdf:li>");
        let chosen = vec!["Exposure".to_string(), "Tone curve".to_string()];
        let out = paste(&target, &source, &chosen).unwrap();
        assert!(out.contains("crs:Exposure2012=\"+0.50\"") && out.contains("<rdf:li>0, 0</rdf:li>"), "pasted: {out}");
        assert!(out.contains("crs:CropTop=\"0.3\""), "crop wasn't ticked, so the target keeps its own");
        assert!(out.contains("crs:RawFileName=\"a.NEF\"") && out.contains("xmp:Rating=\"2\"") && out.contains("crs:HasSettings=\"True\""));
        assert_eq!(develop(&out).unwrap().len(), source.len(), "no duplicates: {out}");
    }

    /// Masks as (attribute or element) CorrectionName: listed one by one, and pasted into the target's own.
    #[test]
    fn masks_paste_one_by_one() {
        let mask = |name: &str, amount: &str| format!(r#"<rdf:li><rdf:Description crs:What="Correction" crs:CorrectionName="{name}" crs:CorrectionAmount="{amount}"><crs:CorrectionMasks><rdf:Seq><rdf:li crs:What="Mask/Paint" crs:MaskName="Brush 1"/></rdf:Seq></crs:CorrectionMasks></rdf:Description></rdf:li>"#);
        let group = |items: &[String]| format!("<crs:MaskGroupBasedCorrections><rdf:Seq>{}</rdf:Seq></crs:MaskGroupBasedCorrections>", items.concat());
        let unnamed = r#"<rdf:li><rdf:Description crs:What="Correction"><crs:CorrectionName>Sky &amp; sea</crs:CorrectionName></rdf:Description></rdf:li><rdf:li><rdf:Description crs:What="Correction"/></rdf:li>"#;
        let source_xmp = SIDECAR.replace("<dc:subject>", &format!("{}\n   <dc:subject>", group(&[mask("Vignette", "0.5"), mask("Clarity", "1"), mask("Vignette", "0.9"), unnamed.into()])));
        let source = develop(&source_xmp).unwrap();
        let names: Vec<_> = parts(&source).into_iter().filter(|p| p.0 == "Masks").map(|p| (p.1, p.2)).collect();
        let off = |n: &str| (n.to_string(), false);
        assert_eq!(names, [off("Mask “Vignette”"), off("Mask “Clarity”"), off("Mask “Vignette” (2)"), off("Mask “Sky & sea”"), off("Mask 5")]);

        // The target has its own Clarity and a Sky mask: Clarity is replaced, Sky kept, Vignette added.
        let target = SIDECAR.replace("<dc:subject>", &format!("{}\n   <dc:subject>", group(&[mask("Clarity", "0.1"), mask("Sky", "0.2")])));
        let out = paste(&target, &source, &["Mask “Clarity”".into(), "Mask “Vignette”".into()]).unwrap();
        let got: Vec<_> = props(&out, |n| n == MASKS).unwrap().iter().flat_map(|p| masks(match p { Prop::Elem(_, x) => x, _ => "" }).unwrap().into_iter().map(|(n, li)| (n, value(li, "crs:CorrectionAmount").unwrap_or("").to_string())).collect::<Vec<_>>()).collect();
        let m = |n: &str, a: &str| (format!("Mask “{n}”"), a.to_string());
        assert_eq!(got, [m("Sky", "0.2"), m("Vignette", "0.5"), m("Clarity", "1")]);
        assert!(out.contains("crs:Exposure2012=\"+0.50\""), "Exposure wasn't chosen: the target's own stays");
        // No mask chosen: the target's masks stay as they are.
        assert!(paste(&target, &source, &["Exposure".into()]).unwrap().contains("crs:CorrectionAmount=\"0.1\""));

        // Only a chosen AI mask needs Camera Raw to compute it again.
        assert!(!pastes_ai_mask(&source, &["Mask “Vignette”".into()]).unwrap(), "a brush mask");
        let sky = mask("Sky", "1").replace("Mask/Paint", "Mask/Image");
        let ai = develop(&SIDECAR.replace("<dc:subject>", &format!("{}\n   <dc:subject>", group(&[mask("Brush", "1"), sky])))).unwrap();
        assert!(pastes_ai_mask(&ai, &["Mask “Sky”".into()]).unwrap());
        assert!(!pastes_ai_mask(&ai, &["Mask “Brush”".into(), "Exposure".into()]).unwrap());
    }

    /// AI Denoise's data table goes along with it, an unrelated table doesn't, and neither is a setting of its own.
    #[test]
    fn tables_go_with_what_points_to_them() {
        let filters = r#"<crs:FilterList rdf:parseType="Resource"><crs:Filters><rdf:Seq><rdf:li><rdf:Description crs:Name="Enhance" crs:CompressedSettings="ABC123"/></rdf:li></rdf:Seq></crs:Filters></crs:FilterList>"#;
        let source_xmp = SIDECAR
            .replace("crs:HasCrop=\"True\">", "crs:HasCrop=\"True\" crs:AllowFilters=\"1\" crs:Table_ABC123=\"T500a\" crs:Table_DEF456=\"T500b\" crs:Glow=\"12\">")
            .replace("<dc:subject>", &format!("{filters}\n   <dc:subject>"));
        let source = develop(&source_xmp).unwrap();
        let listed: Vec<_> = parts(&source).into_iter().map(|p| p.1).collect();
        assert_eq!(listed, ["Exposure", "Tone curve", "AI Denoise and Enhance", "Glow", "Crop"], "no Other for the tables");

        let target = SIDECAR.replace("crs:HasCrop=\"True\">", "crs:HasCrop=\"True\" crs:Table_ABC123=\"old\">");
        let out = paste(&target, &source, &["AI Denoise and Enhance".into()]).unwrap();
        assert!(out.contains("crs:Table_ABC123=\"T500a\"") && !out.contains("\"old\"") && !out.contains("Table_DEF456"), "{out}");
        assert!(out.contains("crs:Name=\"Enhance\"") && out.contains("crs:AllowFilters=\"1\""));
        let out = paste(&target, &source, &["Glow".into()]).unwrap();
        assert!(out.contains("crs:Glow=\"12\"") && out.contains("crs:Table_ABC123=\"old\""), "the target's own table stays: {out}");
    }

    #[test]
    fn sliders_are_set_as_camera_raw_writes_them() {
        let set = |xmp: &str, values: &[(&str, f64)]| set_develop(xmp, &sliders(&values.iter().map(|(n, v)| (n.to_string(), *v)).collect::<Vec<_>>())?);
        let out = set(SIDECAR, &[("Exposure2012", 0.5), ("Shadows2012", 12.4), ("Temperature", 5212.0)]).unwrap();
        for v in [r#"crs:Exposure2012="+0.50""#, r#"crs:Shadows2012="+12""#, r#"crs:Temperature="5212""#, r#"crs:WhiteBalance="Custom""#, r#"crs:HasSettings="True""#] {
            assert!(out.contains(v), "{v} in {out}");
        }
        assert!(out.contains(r#"crs:ProcessVersion="15.4""#) && out.contains("xmp:Label=\"Review\""), "the rest stays: {out}");
        let again = set(&out, &[("Exposure2012", -1.0)]).unwrap();
        assert_eq!(again.matches("crs:ProcessVersion").count(), 1);
        assert!(again.contains(r#"crs:Exposure2012="-1.00""#) && again.contains(r#"crs:Temperature="5212""#));
        assert!(set(SIDECAR, &[("Exposure2012", 6.0)]).is_err(), "out of range");
        assert!(set(SIDECAR, &[("Sharpness", 40.0)]).is_err(), "not a slider it sets");
    }

    #[test]
    fn jpeg_xmp_is_replaced_or_inserted() {
        // SOI, APP0 (JFIF), a fake scan.
        let jpeg = [&[0xFF, 0xD8, 0xFF, 0xE0, 0, 4, b'J', b'F'][..], &[0xFF, 0xDA, 0, 2, 1, 2, 3]].concat();
        let one = with_jpeg_xmp(&jpeg, b"<x/>").unwrap();
        assert_eq!(&one[one.len() - 7..], &[0xFF, 0xDA, 0, 2, 1, 2, 3], "image data untouched");
        assert_eq!(&one[jpeg::app1(&one, JPEG_XMP).unwrap()], b"<x/>");
        let two = with_jpeg_xmp(&one, b"<longer/>").unwrap();
        assert_eq!(&two[jpeg::app1(&two, JPEG_XMP).unwrap()], b"<longer/>");
        assert_eq!(two.len(), one.len() + 5, "replaced, not added");
    }

    #[test]
    fn what_cant_be_read_isnt_written_over() {
        let dir = std::env::temp_dir().join(format!("index-unread-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let rate = |p: &Path| update(p, |x| set_values(x, &[("xmp:Rating", Some("3".into()))]));
        // A sidecar that isn't UTF-8 is an error, not "no settings": rating the photo would replace them.
        let (nef, side) = (dir.join("a.NEF"), dir.join("a.xmp"));
        fs::write(&nef, b"raw").unwrap();
        let odd = b"<x:xmpmeta crs:Exposure2012=\"+1.00\" dc:title=\"Caf\xe9\"/>";
        fs::write(&side, odd).unwrap();
        assert!(rate(&nef).is_err() && fs::read(&side).unwrap() == odd);
        // XMP after 300 KB of other segments: kept, and the rating joins it.
        let big = [&[0xFF, 0xE2, 0xFF, 0xFF][..], &[0; 0xFFFD]].concat();
        let jpeg = [&[0xFF, 0xD8][..], &big.repeat(5), &[0xFF, 0xDA, 0, 2, 1, 2, 3]].concat();
        let jpg = dir.join("b.jpg");
        fs::write(&jpg, with_jpeg_xmp(&jpeg, &packet(SIDECAR)).unwrap()).unwrap();
        assert!(read(&jpg).unwrap().is_some_and(|x| x.contains("xmp:Label=\"Review\"")), "found past the first 256 KB");
        rate(&jpg).unwrap();
        assert_eq!(rating_label(&read(&jpg).unwrap().unwrap()), (3, Some("Review".into())), "the label stays");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Rating, label and a pasted setting round-trip through copies of real files; skipped where they're absent.
    #[test]
    #[ignore = "needs the test photos (INDEX_TEST_RAW, INDEX_TEST_HDR_DNG, INDEX_TEST_JPEG)"]
    fn writes_into_copies_of_real_files() {
        let dir = std::env::temp_dir().join(format!("index-xmp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let raw = crate::test_photos("INDEX_TEST_RAW").join("20260420_0139.NEF");
        let dng = crate::test_photos("INDEX_TEST_HDR_DNG");
        let jpg = fs::read_dir(crate::test_photos("INDEX_TEST_JPEG")).ok().and_then(|d| {
            d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")))
        });
        let mut tried = 0;
        for src in [Some(raw.clone()), Some(raw.with_extension("xmp")), Some(dng), jpg].into_iter().flatten() {
            if src.is_file() && crate::fs::is_local(&src) {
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
            update(&copy, |x| paste(x, &settings, &["Exposure".into()])).unwrap();
            let xmp = read(&copy).unwrap().unwrap();
            assert_eq!(rating_label(&xmp), (4, Some("Second".into())), "{}", copy.display());
            assert!(xmp.contains("crs:Exposure2012=\"+1.25\""), "{}", copy.display());
            if copy.extension().is_some_and(|x| x.eq_ignore_ascii_case("dng")) {
                let i = tiff::info(&copy, true).unwrap();
                assert!(!i.previews.is_empty() && tiff::jpeg(&copy, 256).is_ok(), "previews still decode");
                assert_eq!(rating_label(&i.xmp), (4, Some("Second".into())));
            } else if !is_raw(&copy) {
                assert!(fs::metadata(&copy).unwrap().len() > before / 2, "image data kept");
            }
            tried += 1;
        }
        fs::remove_dir_all(&dir).unwrap();
        eprintln!("wrote XMP into {tried} copies");
    }
}
