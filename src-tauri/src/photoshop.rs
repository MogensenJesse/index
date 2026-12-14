//! Hands photos to Photoshop's own Image Processor (File > Scripts) the way Bridge does: Adobe's script processes the
//! files in a global `gFilesFromBridge` when there is one. The script runs over COM, which shows no "run this script?"
//! warning; `Photoshop.exe script.jsx` does.
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSIDFromProgID, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, DISPATCH_METHOD,
    DISPPARAMS, IDispatch,
};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VariantClear};
use windows::core::{BSTR, GUID, w};

/// Opens Image Processor with `files`, starting Photoshop if needed; returns once its dialog closes (and the
/// processing, when you run it, ends).
pub fn image_processor(files: &[PathBuf]) -> Result<(), String> {
    let script = std::env::temp_dir().join(format!("index-image-processor-{}.jsx", std::process::id()));
    std::fs::write(&script, jsx(files)).map_err(|e| format!("couldn't write the script for Photoshop: {e}"))?;
    // SAFETY: `run` sets up COM on this thread itself and takes a path that outlives it.
    let done = unsafe { run(&script) };
    let _ = std::fs::remove_file(&script);
    done.map_err(|e| match e.code().0 as u32 {
        0x8001_010A | 0x8001_0001 => "Photoshop is busy. Close its open dialog, then try again.".into(),
        0x8004_01F3 | 0x8004_0154 => "Photoshop wasn't found. Install it, then try again.".into(),
        _ => format!("Photoshop couldn't open Image Processor: {}", e.message()),
    })
}

/// The script: the files, then Adobe's Image Processor, which takes them as Bridge's.
fn jsx(files: &[PathBuf]) -> String {
    let list: Vec<String> = files.iter().map(|f| format!("File({})", js(&f.to_string_lossy()))).collect();
    format!(
        r#"var gFilesFromBridge = [{}];
var ip = new File(app.path + "/Presets/Scripts/Image Processor.jsx");
if (!ip.exists) alert("Index couldn't find Photoshop's Image Processor script.");
else {{
    ip.open("r"); var text = ip.read(); ip.close();
    if (text.indexOf("gFilesFromBridge") < 0) alert("This Photoshop's Image Processor doesn't take photos from Index. Pick them in its dialog.");
    $.evalFile(ip);
}}
"#,
        list.join(",\n")
    )
}

/// A JavaScript string literal in plain ASCII, so the script's encoding can't garble a name.
fn js(s: &str) -> String {
    let mut out = String::from("\"");
    for u in s.encode_utf16() {
        match u {
            0x20..=0x7e if u != b'"' as u16 && u != b'\\' as u16 => out.push(u as u8 as char),
            _ => out.push_str(&format!("\\u{u:04x}")),
        }
    }
    out + "\""
}

/// Photoshop.Application's DoJavaScriptFile(script), late-bound.
unsafe fn run(script: &Path) -> windows::core::Result<()> {
    // SAFETY: no reserved pointer is passed; undone below only when it succeeded.
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: every COM argument is live for its call, and `arg`'s BSTR is owned until VariantClear frees it.
    let result = (|| unsafe {
        let app: IDispatch = CoCreateInstance(&CLSIDFromProgID(w!("Photoshop.Application"))?, None, CLSCTX_LOCAL_SERVER)?;
        let mut id = 0;
        app.GetIDsOfNames(&GUID::zeroed(), &w!("DoJavaScriptFile"), 1, 0, &mut id)?;
        let mut arg = VARIANT::default();
        let v = &mut *arg.Anonymous.Anonymous;
        v.vt = VT_BSTR;
        v.Anonymous.bstrVal = ManuallyDrop::new(BSTR::from_wide(&script.as_os_str().encode_wide().collect::<Vec<_>>()));
        let params = DISPPARAMS { rgvarg: &mut arg, cArgs: 1, ..Default::default() };
        let done = app.Invoke(id, &GUID::zeroed(), 0, DISPATCH_METHOD, &params, None, None, None);
        let _ = VariantClear(&mut arg);
        done
    })();
    if init.is_ok() {
        // SAFETY: only after CoInitializeEx succeeded on this thread.
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any name survives as an ASCII literal: quotes, backslashes, accents, emoji.
    #[test]
    fn names_become_ascii_literals() {
        assert_eq!(js(r#"Q:\Foto's\"é"😀.NEF"#), r#""Q:\u005cFoto's\u005c\u0022\u00e9\u0022\ud83d\ude00.NEF""#);
        let script = jsx(&[PathBuf::from(r"C:\a b\1.jpg")]);
        assert!(script.starts_with(r#"var gFilesFromBridge = [File("C:\u005ca b\u005c1.jpg")];"#), "{script}");
    }
}
