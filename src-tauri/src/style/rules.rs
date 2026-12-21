//! My Style's rules for Camera Raw settings: what counts as an edit, what of one travels to another photo as a style,
//! and writing a style and My Style's keywords into a photo's XMP.
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::dates;
use crate::xmp::{self, NS_CRS, NS_XMP, OWN, Prop, attrs, develop, edit, props, value};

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
    settings.iter().any(|p| matches!(p, Prop::Elem(_, xml) if xml.contains(xmp::AI_MASK)))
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
            let name = xmp::mask_name(&li.to_xml()).unwrap_or_default().to_string();
            let node = li.node_mut();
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
            let name = xmp::mask_name(&li.to_xml()).unwrap_or_default().to_string();
            let node = li.node_mut();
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

/// The keyword My Style marks photos with that need Denoise.
pub const DENOISE: &str = "needs-denoise";
/// Marks photos whose copied AI masks Camera Raw must recompute (Update AI Settings).
pub const AI_UPDATE: &str = "update-ai-mask";

/// The XMP with the keyword that lists the photo under "AI edits to update" (and in Bridge's Keywords).
pub fn mark_ai_update(xmp: &str) -> Result<String, String> {
    keywords_changed(xmp, &[AI_UPDATE], &[])
}

/// The XMP without that keyword: Camera Raw updated the photo's AI edits.
pub fn unmark_ai_update(xmp: &str) -> Result<String, String> {
    keywords_changed(xmp, &[], &[AI_UPDATE])
}

pub fn needs_ai_update(xmp: &str) -> bool {
    xmp.contains(&format!(">{AI_UPDATE}<"))
}

/// The XMP without the keywords My Style marks its work with.
pub fn unmark(xmp: &str) -> Result<String, String> {
    keywords_changed(xmp, &[], &[DENOISE, AI_UPDATE])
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
    use crate::xmp::rating_label;
    use crate::xmp::tests::SIDECAR;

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
}
