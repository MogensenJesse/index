//! Reads and writes a photo's XMP the way Camera Raw does, so ratings, labels and develop settings change without an
//! Adobe app: the `.xmp` sidecar for raw files, the XMP inside DNG, TIFF and JPEG files.
//! Writes never touch image data: sidecars and JPEGs are written to a temp file and renamed over; a DNG/TIFF gets the
//! new packet appended and its XMP tag pointed at it, so a crash midway leaves the old XMP in place.
use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::fs::{is_raw, write_atomic};
use crate::{bad, dates, jpeg, tiff};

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
    let ext = crate::fs::ext(path);
    match ext.as_str() {
        _ if is_raw(path) => Ok(Store::Sidecar(path.with_extension("xmp"))),
        "dng" | "tif" | "tiff" => Ok(Store::Tiff),
        "jpg" | "jpeg" => Ok(Store::Jpeg),
        _ => Err(format!("Index can't write into .{ext} files; use Camera Raw for this one")),
    }
}

/// The photo's XMP packet, if it has one.
pub fn read(path: &Path) -> Result<Option<String>, String> {
    Ok(match store(path)? {
        Store::Sidecar(side) => fs::read_to_string(&side).ok(),
        Store::Tiff => tiff::xmp(path).map_err(|e| e.to_string())?,
        Store::Jpeg => in_jpeg(&jpeg::head(path).map_err(|e| e.to_string())?),
    })
}

/// The XMP in a JPEG's first segments (`jpeg::head`).
pub fn in_jpeg(head: &[u8]) -> Option<String> {
    jpeg::app1(head, JPEG_XMP).map(|r| String::from_utf8_lossy(&head[r]).trim_end_matches('\0').to_string())
}

/// Reads the photo's XMP (or an empty one), lets `change` rewrite it, and writes it back.
pub fn update(path: &Path, change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let _one = WRITE.lock().unwrap();
    let old = read(path)?;
    let new = change(old.as_deref().unwrap_or(EMPTY))?;
    let io = |e: io::Error| e.to_string();
    match store(path)? {
        Store::Sidecar(side) => write_atomic(&side, new.as_bytes()).map_err(io),
        Store::Tiff => {
            if old.is_none() {
                return Err("this file has no XMP block to update".into());
            }
            append_tiff(path, &packet(&new)).map_err(io)
        }
        Store::Jpeg => {
            let bytes = fs::read(path).map_err(io)?;
            write_atomic(path, &with_jpeg_xmp(&bytes, &packet(&new))?).map_err(io)
        }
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
fn props(xmp: &str, keep: impl Fn(&str) -> bool) -> Result<Vec<Prop>, String> {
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
fn edit(xmp: &str, drop: impl Fn(&str) -> bool, add: &[Prop], namespaces: &[(&str, &str)]) -> Result<String, String> {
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
fn value<'a>(xmp: &'a str, key: &str) -> Option<&'a str> {
    if let Some(i) = xmp.find(&format!("{key}=\"")) {
        return xmp[i + key.len() + 2..].split('"').next();
    }
    let open = format!("<{key}>");
    let i = xmp.find(&open)?;
    xmp[i + open.len()..].split('<').next()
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
const OTHER: &str = "Other";

/// The paste dialog's group for a `crs:` property.
pub fn group(name: &str) -> &'static str {
    let local = name.strip_prefix("crs:").unwrap_or(name);
    GROUPS.iter().find(|(_, starts)| starts.iter().any(|s| local.starts_with(s))).map_or(OTHER, |(g, _)| g)
}

/// The photo's Camera Raw settings that can travel to another photo.
pub fn develop(xmp: &str) -> Result<Vec<Prop>, String> {
    props(xmp, |n| n.starts_with("crs:") && !OWN.contains(&n))
}

/// The groups these settings fall in, in order of first appearance, with how many settings each has.
pub fn groups(settings: &[Prop]) -> Vec<(String, usize)> {
    let mut groups: Vec<(String, usize)> = Vec::new();
    for p in settings {
        match groups.iter_mut().find(|(g, _)| g == group(p.name())) {
            Some((_, n)) => *n += 1,
            None => groups.push((group(p.name()).to_string(), 1)),
        }
    }
    groups
}

/// Replaces the target's settings in `groups` with `settings`' (a group the source lacks resets to default), keeps
/// everything else, and marks the photo as edited.
pub fn paste(xmp: &str, settings: &[Prop], groups: &[String]) -> Result<String, String> {
    let chosen = |n: &str| n.starts_with("crs:") && !OWN.contains(&n) && groups.iter().any(|g| g == group(n));
    let mut add: Vec<Prop> = settings.iter().filter(|p| chosen(p.name())).cloned().collect();
    add.push(Prop::Attr("crs:HasSettings".into(), "True".into()));
    add.push(Prop::Attr("xmp:MetadataDate".into(), dates::now_iso()));
    let edited = edit(xmp, |n| chosen(n) || n == "crs:HasSettings" || n == "xmp:MetadataDate", &add, &[NS_CRS, NS_XMP])?;
    Ok(edited)
}

// --- My Style ---------------------------------------------------------------------------------------------------

const NS_DC: (&str, &str) = ("dc", "http://purl.org/dc/elements/1.1/");
/// Settings that belong to one photo's content (crop, straightening): never part of a style.
const PER_PHOTO_ATTRS: &[&str] = &["crs:Crop", "crs:Perspective", "crs:Upright", "crs:RawFileName"];
/// Healing, red eye, brushed corrections and filters such as Denoise and Generative Remove.
const PER_PHOTO_ELEMS: &[&str] = &["crs:RetouchAreas", "crs:RetouchInfo", "crs:RedEyeInfo", "crs:PaintBasedCorrections", "crs:FilterList"];
/// What an AI mask keeps of the photo it was made on; without it Camera Raw recomputes the mask (after Update).
const AI_MASK_PIXELS: &[&str] = &[
    "crs:InputDigest", "crs:InputDigestVersion", "crs:LocalInputDigest", "crs:LocalInputDigestVersion", "crs:MaskDigest",
    "crs:WholeImageArea", "crs:Origin", "crs:FullMaskSize",
];

/// Whether Camera Raw settings were saved for the photo, by you or by My Style.
pub fn is_edited(xmp: &str) -> bool {
    value(xmp, "crs:HasSettings") == Some("True")
}

/// Whether the photo holds an edit worth keeping: saved settings that are more than an exposure change.
pub fn has_edit(xmp: &str) -> bool {
    is_edited(xmp) && !develop(xmp).is_ok_and(|s| exposure_only(&s))
}

/// Sliders at zero unless you moved them: tone, presence, curve, colour, grading, calibration, effects, geometry.
const ZERO_UNLESS_EDITED: &[&str] = &[
    "Contrast2012", "Highlights2012", "Shadows2012", "Whites2012", "Blacks2012", "Texture", "Clarity2012", "Dehaze", "Vibrance",
    "Saturation", "ParametricShadows", "ParametricDarks", "ParametricLights", "ParametricHighlights", "SplitToningShadowSaturation",
    "SplitToningHighlightSaturation", "ColorGradeShadowSat", "ColorGradeMidtoneSat", "ColorGradeHighlightSat", "ColorGradeGlobalSat",
    "ColorGradeShadowLum", "ColorGradeMidtoneLum", "ColorGradeHighlightLum", "ColorGradeGlobalLum", "ShadowTint", "RedHue",
    "RedSaturation", "GreenHue", "GreenSaturation", "BlueHue", "BlueSaturation", "PostCropVignetteAmount", "VignetteAmount",
    "GrainAmount", "PerspectiveUpright", "PerspectiveVertical", "PerspectiveHorizontal", "PerspectiveRotate", "PerspectiveAspect",
    "PerspectiveX", "PerspectiveY",
];

/// Whether these settings change nothing but exposure, as when you brighten a photo to judge it: everything above at
/// zero, white balance As Shot, straight curves, and no crop, masks, healing or filters. Camera Raw's defaults for
/// detail, lens and profile aren't looked at: they're yours to set.
pub fn exposure_only(settings: &[Prop]) -> bool {
    settings.iter().all(|p| match p {
        Prop::Attr(n, v) => {
            let Some(n) = n.strip_prefix("crs:") else { return true };
            let zero = || v.trim_start_matches('+').parse::<f32>().is_ok_and(|x| x == 0.0);
            match n {
                "WhiteBalance" => v == "As Shot",
                "HasCrop" => v == "False",
                "ToneCurveName2012" => v == "Linear",
                _ if ["HueAdjustment", "SaturationAdjustment", "LuminanceAdjustment"].iter().any(|f| n.starts_with(f)) => zero(),
                _ => !ZERO_UNLESS_EDITED.contains(&n) || zero(),
            }
        }
        // A straight curve is its two end points.
        Prop::Elem(n, xml) if n.starts_with("crs:ToneCurvePV2012") => xml.matches("<rdf:li>").count() == 2 && xml.contains(">0, 0<") && xml.contains(">255, 255<"),
        Prop::Elem(n, _) => !PER_PHOTO_ELEMS.contains(&n.as_str()) && !n.ends_with("BasedCorrections"),
    })
}

/// Whether these settings ran Denoise (a filter named so).
pub fn denoised(settings: &[Prop]) -> bool {
    settings.iter().any(|p| match p {
        Prop::Elem(n, xml) if n == "crs:FilterList" => xml.split("crs:Title=\"").skip(1).any(|t| t.split('"').next().unwrap_or("").contains("Denoise")),
        _ => false,
    })
}

/// Whether these settings hold an AI mask (Subject, Sky, Landscape, Objects...).
pub fn has_ai_mask(settings: &[Prop]) -> bool {
    settings.iter().any(|p| matches!(p, Prop::Elem(_, xml) if xml.contains("crs:What=\"Mask/Image\"")))
}

/// Whether a mask correction's attribute is one of its strengths: its amount, or a `crs:Local…` slider.
fn strength(attr: &str) -> bool {
    attr.starts_with("crs:Local") || attr == "crs:CorrectionAmount"
}

/// Each mask correction's name with its strengths, as numbers.
pub fn corrections(settings: &[Prop]) -> Vec<(String, Vec<(String, f32)>)> {
    let Some(Prop::Elem(_, xml)) = settings.iter().find(|p| p.name() == "crs:MaskGroupBasedCorrections") else { return Vec::new() };
    let Ok(mut group) = Tree::parse(xml) else { return Vec::new() };
    let Some(seq) = group.child_mut("rdf:Seq") else { return Vec::new() };
    seq.trees_mut()
        .map(|li| {
            let node = li.node_mut();
            let name = node.attr("crs:CorrectionName").unwrap_or_default().to_string();
            let values = node.attrs.iter().filter(|(k, _)| strength(k)).filter_map(|(k, v)| Some((k.clone(), v.trim_start_matches('+').parse().ok()?)));
            (name, values.collect())
        })
        .collect()
}

/// Sets strengths of named mask corrections: (correction name, attribute, value). Others stay as they are.
pub fn set_corrections(settings: &mut [Prop], values: &[(String, String, f32)]) -> Result<(), String> {
    for p in settings.iter_mut() {
        let Prop::Elem(n, xml) = p else { continue };
        if n != "crs:MaskGroupBasedCorrections" {
            continue;
        }
        let mut group = Tree::parse(xml)?;
        for li in group.child_mut("rdf:Seq").into_iter().flat_map(|s| s.trees_mut()) {
            let node = li.node_mut();
            let name = node.attr("crs:CorrectionName").unwrap_or_default().to_string();
            for (k, v) in node.attrs.iter_mut() {
                if let Some((_, _, value)) = values.iter().find(|(c, a, _)| *c == name && a == k) {
                    *v = format!("{}", (value * 10_000.0).round() / 10_000.0);
                }
            }
        }
        *xml = group.to_xml();
    }
    Ok(())
}

/// The settings without what belongs to the one photo: crop, straightening, healing, filters, and masks drawn on
/// it. Masks that fit any photo stay: gradients, a luminance range, and Subject/Sky/Landscape (to be recomputed).
pub fn style_only(settings: &[Prop]) -> Result<Vec<Prop>, String> {
    let mut out = Vec::new();
    for p in settings {
        let name = p.name();
        if PER_PHOTO_ATTRS.iter().any(|s| name.starts_with(s)) || PER_PHOTO_ELEMS.contains(&name) || name == "crs:HasCrop" {
            continue;
        }
        match p {
            Prop::Elem(n, xml) if n == "crs:MaskGroupBasedCorrections" => {
                let mut group = Tree::parse(xml)?;
                if keep_transferable_corrections(&mut group) {
                    out.push(Prop::Elem(n.clone(), group.to_xml()));
                }
            }
            _ => out.push(p.clone()),
        }
    }
    out.push(Prop::Attr("crs:HasCrop".into(), "False".into()));
    Ok(out)
}

/// Writes `settings` into an unedited photo's XMP in place of any Camera Raw values it has, keeping its rating, label
/// and keywords, and adds `keywords`. Refuses a photo with an edit (`has_edit`) unless `redo` says it's My Style's own,
/// untouched since: My Style never overwrites yours, but does replace a mere exposure change.
pub fn apply_style(xmp: &str, settings: &[Prop], keywords: &[&str], redo: bool) -> Result<String, String> {
    if has_edit(xmp) && !redo {
        return Err("already edited".into());
    }
    let mut add: Vec<Prop> = settings.iter().filter(|p| p.name().starts_with("crs:") && !OWN.contains(&p.name())).cloned().collect();
    add.push(Prop::Attr("crs:AlreadyApplied".into(), "False".into()));
    add.push(Prop::Attr("crs:HasSettings".into(), "True".into()));
    add.push(Prop::Attr("xmp:MetadataDate".into(), dates::now_iso()));
    let styled = edit(xmp, |n| n.starts_with("crs:") || n == "xmp:MetadataDate", &add, &[NS_CRS, NS_XMP])?;
    keywords_changed(&styled, keywords, &[])
}

/// The XMP with `add` among its keywords and `remove` gone from them (unchanged when nothing changes).
pub fn keywords_changed(xmp: &str, add: &[&str], remove: &[&str]) -> Result<String, String> {
    let old: Vec<String> = match props(xmp, |n| n == "dc:subject")?.first() {
        Some(Prop::Elem(_, xml)) => Tree::parse(xml)?.texts("rdf:li"),
        _ => Vec::new(),
    };
    let mut words: Vec<String> = old.iter().filter(|w| !remove.contains(&w.as_str())).cloned().collect();
    words.extend(add.iter().filter(|a| !old.iter().any(|w| w == *a)).map(|a| a.to_string()));
    if words == old {
        return Ok(xmp.to_string());
    }
    let lis: String = words.iter().map(|w| format!("\n     <rdf:li>{w}</rdf:li>")).collect();
    let subject = (!words.is_empty()).then(|| Prop::Elem("dc:subject".into(), format!("<dc:subject>\n    <rdf:Bag>{lis}\n    </rdf:Bag>\n   </dc:subject>")));
    edit(xmp, |n| n == "dc:subject", subject.as_slice(), &[NS_DC])
}

/// Drops each mask correction with a part that belongs to one photo (a brush, an object, a color range...); false if
/// none is left. Its parts add, subtract and intersect, so a correction keeps all of them or goes.
fn keep_transferable_corrections(group: &mut Tree) -> bool {
    let Some(seq) = group.child_mut("rdf:Seq") else { return false };
    seq.kids.retain_mut(|k| match k {
        Kid::Tree(li) => {
            let parts = li.node_mut().child_mut("crs:CorrectionMasks").and_then(|m| m.child_mut("rdf:Seq"));
            parts.is_some_and(|parts| parts.trees_mut().all(|p| transferable(p.node_mut())))
        }
        Kid::Text(_) => true,
    });
    seq.trees_mut().next().is_some()
}

fn transferable(mask: &mut Tree) -> bool {
    let (what, sub) = (mask.attr("crs:What").map(str::to_string), mask.attr("crs:MaskSubType").map(str::to_string));
    match what.as_deref() {
        Some("Mask/Gradient" | "Mask/CircularGradient") => true, // relative to the frame: fits any photo
        // A luminance range selects by brightness, not by place; a color range samples one photo.
        Some("Mask/RangeMask") => mask.child_mut("crs:CorrectionRangeMask").is_some_and(|r| r.node_mut().attr("crs:Type") == Some("2")),
        Some("Mask/Image") => {
            // Subject (1), Sky (2), or a Landscape category (0 with a category id); 0 without one is Select Objects.
            let landscape = sub.as_deref() == Some("0") && mask.attr("crs:MaskSubCategoryID").is_some() && mask.trees_mut().next().is_none();
            if !(matches!(sub.as_deref(), Some("1" | "2")) || landscape) {
                return false;
            }
            mask.attrs.retain(|(k, _)| !AI_MASK_PIXELS.contains(&k.as_str()));
            true
        }
        _ => false,
    }
}

/// A small XML tree for editing one property element; attribute values and text stay escaped as read.
#[derive(Debug)]
struct Tree {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Kid>,
}

#[derive(Debug)]
enum Kid {
    Tree(Tree),
    Text(String),
}

impl Tree {
    fn parse(xml: &str) -> Result<Tree, String> {
        let mut reader = Reader::from_reader(xml.as_bytes());
        let mut stack: Vec<Tree> = Vec::new();
        let new = |e: &BytesStart| -> Result<Tree, String> {
            Ok(Tree { name: e.name().as_ref().to_string(), attrs: attrs(e)?, kids: Vec::new() })
        };
        loop {
            let done = match reader.read_event().map_err(|e| format!("unreadable XMP: {e}"))? {
                Event::Start(e) => {
                    stack.push(new(&e)?);
                    None
                }
                Event::Empty(e) => Some(new(&e)?),
                Event::End(_) => stack.pop(),
                // Text stays escaped: an entity such as &amp; comes as its own event.
                Event::Text(t) => {
                    if let Some(top) = stack.last_mut() {
                        top.kids.push(Kid::Text((*t).to_owned()));
                    }
                    None
                }
                Event::GeneralRef(r) => {
                    if let Some(top) = stack.last_mut() {
                        top.kids.push(Kid::Text(format!("&{};", &*r)));
                    }
                    None
                }
                Event::Eof => return Err("unreadable XMP: unclosed element".into()),
                _ => None,
            };
            if let Some(tree) = done {
                match stack.last_mut() {
                    Some(parent) => parent.kids.push(Kid::Tree(tree)),
                    None => return Ok(tree),
                }
            }
        }
    }

    fn to_xml(&self) -> String {
        let mut out = format!("<{}", self.name);
        for (k, v) in &self.attrs {
            out += &format!(" {k}=\"{v}\"");
        }
        if self.kids.is_empty() {
            return out + "/>";
        }
        out.push('>');
        for kid in &self.kids {
            match kid {
                Kid::Tree(t) => out += &t.to_xml(),
                Kid::Text(s) => out += s,
            }
        }
        out + &format!("</{}>", self.name)
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn trees_mut(&mut self) -> impl Iterator<Item = &mut Tree> {
        self.kids.iter_mut().filter_map(|k| match k {
            Kid::Tree(t) => Some(t),
            Kid::Text(_) => None,
        })
    }

    fn child_mut(&mut self, name: &str) -> Option<&mut Tree> {
        self.trees_mut().find(|t| t.name == name)
    }

    /// An `rdf:li` holds its fields itself or in one nested `rdf:Description`.
    fn node_mut(&mut self) -> &mut Tree {
        if self.child_mut("rdf:Description").is_some() { self.child_mut("rdf:Description").unwrap() } else { self }
    }

    /// The text of every element called `name`, in order.
    fn texts(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        for kid in &self.kids {
            if let Kid::Tree(t) = kid {
                if t.name == name {
                    out.push(t.kids.iter().map(|k| if let Kid::Text(s) = k { s.as_str() } else { "" }).collect());
                }
                out.extend(t.texts(name));
            }
        }
        out
    }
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
        let counted = groups(&source);
        assert_eq!((counted[0].clone(), counted.iter().map(|g| g.1).sum::<usize>()), (("Basic tone".to_string(), 1), 4));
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
        assert_eq!(&one[jpeg::app1(&one, JPEG_XMP).unwrap()], b"<x/>");
        let two = with_jpeg_xmp(&one, b"<longer/>").unwrap();
        assert_eq!(&two[jpeg::app1(&two, JPEG_XMP).unwrap()], b"<longer/>");
        assert_eq!(two.len(), one.len() + 5, "replaced, not added");
    }

    /// One mask correction as Camera Raw writes it (trimmed), with these mask parts.
    fn correction(parts: &str) -> String {
        format!(r#"
     <rdf:li>
      <rdf:Description crs:What="Correction" crs:CorrectionName="Mask" crs:LocalExposure2012="-0.625">
      <crs:CorrectionMasks>
       <rdf:Seq>{parts}
       </rdf:Seq>
      </crs:CorrectionMasks>
      </rdf:Description>
     </rdf:li>"#)
    }

    #[test]
    fn style_only_keeps_what_fits_any_photo() {
        let sky = r#"<rdf:li crs:What="Mask/Image" crs:MaskSubType="2" crs:MaskName="Sky &amp; sun" crs:InputDigest="CD91" crs:MaskDigest="FA3F" crs:WholeImageArea="0/1,0/1,1920/1,2876/1" crs:Origin="1516,0" crs:FullMaskSize="2876,1920"/>"#;
        let radial = r#"<rdf:li crs:What="Mask/CircularGradient" crs:Top="0.1"/>"#;
        let brush = r#"<rdf:li crs:What="Mask/Paint"><crs:Dabs><rdf:Seq><rdf:li>d 0.5 0.5</rdf:li></rdf:Seq></crs:Dabs></rdf:li>"#;
        let range = |t: &str| format!(r#"<rdf:li crs:What="Mask/RangeMask"><crs:CorrectionRangeMask crs:Type="{t}"/></rdf:li>"#);
        let objects = r#"<rdf:li crs:What="Mask/Image" crs:MaskSubType="0"><crs:Polygon>1 2</crs:Polygon></rdf:li>"#;
        let corrections = [sky.to_string(), radial.to_string(), brush.to_string(), range("1"), range("2"), objects.to_string(), format!("{radial}{brush}")]
            .map(|p| correction(&p))
            .concat();
        let masks = format!("<crs:MaskGroupBasedCorrections>\n    <rdf:Seq>{corrections}\n    </rdf:Seq>\n   </crs:MaskGroupBasedCorrections>");
        let filters = r#"<crs:FilterList><rdf:Seq><rdf:li><rdf:Description crs:Title="$$$/CRaw/Filter/Title/Denoise=Denoise"/></rdf:li></rdf:Seq></crs:FilterList>"#;
        let settings = vec![
            Prop::Attr("crs:Exposure2012".into(), "+0.50".into()),
            Prop::Attr("crs:CropTop".into(), "0.1".into()),
            Prop::Attr("crs:HasCrop".into(), "True".into()),
            Prop::Attr("crs:UprightVersion".into(), "151388160".into()),
            Prop::Elem("crs:MaskGroupBasedCorrections".into(), masks),
            Prop::Elem("crs:FilterList".into(), filters.into()),
        ];
        assert!(denoised(&settings) && has_ai_mask(&settings));

        let style = style_only(&settings).unwrap();
        let names: Vec<_> = style.iter().map(Prop::name).collect();
        assert_eq!(names, ["crs:Exposure2012", "crs:MaskGroupBasedCorrections", "crs:HasCrop"]);
        assert_eq!(style[2], Prop::Attr("crs:HasCrop".into(), "False".into()));
        let Prop::Elem(_, kept) = &style[1] else { panic!() };
        assert_eq!(Tree::parse(kept).unwrap().to_xml(), *kept, "written back as it was read");
        let whats: Vec<&str> = kept.split("crs:What=\"Mask/").skip(1).map(|s| s.split('"').next().unwrap()).collect();
        assert_eq!(whats, ["Image", "CircularGradient", "RangeMask"], "sky, radial and the luminance range stay: {kept}");
        assert!(!kept.contains("InputDigest") && !kept.contains("FullMaskSize"), "the sky is recomputed for the new photo");
        assert!(kept.contains("Sky &amp; sun") && kept.contains("crs:LocalExposure2012=\"-0.625\""), "the rest is kept as written");

        let only_brushes = vec![Prop::Elem("crs:MaskGroupBasedCorrections".into(), format!("<crs:MaskGroupBasedCorrections><rdf:Seq>{}</rdf:Seq></crs:MaskGroupBasedCorrections>", correction(brush)))];
        assert_eq!(style_only(&only_brushes).unwrap().len(), 1, "no correction left: the group goes, HasCrop stays");
    }

    #[test]
    fn named_mask_strengths_are_read_and_set() {
        let radial = r#"<rdf:li crs:What="Mask/CircularGradient" crs:Top="0.1"/>"#;
        let two = format!("{}{}", correction(radial), correction(radial).replace("\"Mask\"", "\"Vignette\""));
        let mut settings = vec![Prop::Elem("crs:MaskGroupBasedCorrections".into(), format!("<crs:MaskGroupBasedCorrections><rdf:Seq>{two}</rdf:Seq></crs:MaskGroupBasedCorrections>"))];
        let read = corrections(&settings);
        assert_eq!(read, [("Mask".to_string(), vec![("crs:LocalExposure2012".to_string(), -0.625)]), ("Vignette".to_string(), vec![("crs:LocalExposure2012".to_string(), -0.625)])]);
        set_corrections(&mut settings, &[("Vignette".into(), "crs:LocalExposure2012".into(), -0.123_456)]).unwrap();
        let read = corrections(&settings);
        assert_eq!((read[0].1[0].1, read[1].1[0].1), (-0.625, -0.1235), "only the named one changes, to 4 decimals");
        assert!(matches!(&settings[0], Prop::Elem(_, x) if x.contains("crs:Top=\"0.1\"")), "its mask stays");
    }

    #[test]
    fn keywords_are_added_and_removed() {
        let added = keywords_changed(SIDECAR, &["needs-denoise", "kept"], &[]).unwrap();
        let Prop::Elem(_, subject) = &props(&added, |n| n == "dc:subject").unwrap()[0] else { panic!() };
        assert_eq!(Tree::parse(subject).unwrap().texts("rdf:li"), ["kept", "needs-denoise"]);
        assert!(added.contains("xmlns:dc="), "{added}");
        assert_eq!(keywords_changed(&added, &[], &["nope"]).unwrap(), added, "nothing to change");
        let gone = keywords_changed(&added, &[], &["kept", "needs-denoise"]).unwrap();
        assert!(props(&gone, |n| n == "dc:subject").unwrap().is_empty(), "{gone}");
        assert!(rating_label(&gone) == (2, Some("Review".into())));
    }

    #[test]
    fn apply_style_replaces_settings_of_unedited_photos_only() {
        let style = vec![Prop::Attr("crs:Exposure2012".into(), "+1.35".into()), Prop::Attr("crs:Contrast2012".into(), "+10".into()), Prop::Attr("crs:HasCrop".into(), "False".into())];
        let out = apply_style(SIDECAR, &style, &["update-ai-mask"], false).unwrap();
        let settings = develop(&out).unwrap();
        assert_eq!(settings, style, "every old Camera Raw value is replaced: {out}");
        assert!(is_edited(&out) && out.contains("crs:AlreadyApplied=\"False\"") && !out.contains("RawFileName"));
        assert_eq!(rating_label(&out), (2, Some("Review".into())));
        assert!(out.contains("<rdf:li>kept</rdf:li>") && out.contains("<rdf:li>update-ai-mask</rdf:li>"));
        assert_eq!(apply_style(&out, &style, &[], false), Err("already edited".to_string()));
        assert_eq!(develop(&apply_style(&out, &style[..1], &[], true).unwrap()).unwrap(), &style[..1], "its own, written again");
        // Only brightened to judge it: replaced.
        let brightened = apply_style(SIDECAR, &style[..1], &[], false).unwrap();
        assert!(is_edited(&brightened) && !has_edit(&brightened));
        assert_eq!(develop(&apply_style(&brightened, &style, &[], false).unwrap()).unwrap(), style);
    }

    #[test]
    fn an_exposure_change_alone_is_no_edit() {
        let with = |extra: Vec<Prop>| [vec![Prop::Attr("crs:Exposure2012".into(), "+2.00".into()), Prop::Attr("crs:WhiteBalance".into(), "As Shot".into()), Prop::Attr("crs:Sharpness".into(), "40".into()), Prop::Attr("crs:ParametricShadowSplit".into(), "25".into()), Prop::Attr("crs:HueAdjustmentRed".into(), "0".into())], extra].concat();
        let curve = |points: &str| Prop::Elem("crs:ToneCurvePV2012".into(), format!("<crs:ToneCurvePV2012><rdf:Seq>{points}</rdf:Seq></crs:ToneCurvePV2012>"));
        assert!(exposure_only(&with(vec![curve("<rdf:li>0, 0</rdf:li><rdf:li>255, 255</rdf:li>")])));
        assert!(exposure_only(&with(vec![Prop::Attr("crs:Contrast2012".into(), "0".into())])));
        for edit in [
            Prop::Attr("crs:Contrast2012".into(), "+5".into()),
            Prop::Attr("crs:WhiteBalance".into(), "Custom".into()),
            Prop::Attr("crs:HasCrop".into(), "True".into()),
            Prop::Attr("crs:HueAdjustmentRed".into(), "-3".into()),
            curve("<rdf:li>0, 0</rdf:li><rdf:li>128, 140</rdf:li><rdf:li>255, 255</rdf:li>"),
            Prop::Elem("crs:MaskGroupBasedCorrections".into(), String::new()),
            Prop::Elem("crs:RetouchAreas".into(), String::new()),
        ] {
            let name = edit.name().to_string();
            let mut s = with(Vec::new());
            s.retain(|p| p.name() != name);
            s.push(edit);
            assert!(!exposure_only(&s), "{name} is an edit");
        }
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
            update(&copy, |x| paste(x, &settings, &["Basic tone".into()])).unwrap();
            let xmp = read(&copy).unwrap().unwrap();
            assert_eq!(rating_label(&xmp), (4, Some("Second".into())), "{}", copy.display());
            assert!(xmp.contains("crs:Exposure2012=\"+1.25\""), "{}", copy.display());
            if copy.extension().is_some_and(|x| x.eq_ignore_ascii_case("dng")) {
                let i = tiff::info(&copy, true).unwrap();
                assert!(!i.previews.is_empty() && tiff::jpeg(&copy, 256).is_ok(), "previews still decode");
                assert_eq!((i.rating, i.label.as_deref()), (4, Some("Second")));
            } else if !is_raw(&copy) {
                assert!(fs::metadata(&copy).unwrap().len() > before / 2, "image data kept");
            }
            tried += 1;
        }
        fs::remove_dir_all(&dir).unwrap();
        eprintln!("wrote XMP into {tried} copies");
    }
}
