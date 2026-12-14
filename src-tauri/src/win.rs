//! Windows shell calls: open files in their app, show one in Explorer, hide a file, read the clipboard.
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, SetFileAttributesW};
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

use crate::fs;

/// A NUL-terminated UTF-16 string, as Win32 calls take them.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// ShellExecute's "open" on a program or file; false when Windows can't.
fn shell_open(file: impl AsRef<OsStr>, params: Option<&str>) -> bool {
    let (file, params) = (wide(file), params.map(wide));
    let p = params.as_ref().map_or(std::ptr::null(), |p| p.as_ptr());
    // SAFETY: every string is NUL-terminated and lives until the call returns; the null ones are optional.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), file.as_ptr(), p, std::ptr::null(), SW_SHOWNORMAL) };
    r as isize > 32 // ShellExecute returns a value above 32 on success
}

/// Files Windows would run rather than open: programs, scripts, installers and shortcuts.
const RUNS: &[&str] = &["exe", "com", "scr", "pif", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "msi", "msp", "msc", "cpl", "jar", "reg", "lnk", "url", "appref-ms", "application"];

fn runs(path: &Path) -> bool {
    path.extension().is_some_and(|x| RUNS.iter().any(|r| x.eq_ignore_ascii_case(r)))
}

/// Opens files the way a double-click should: photos in Camera Raw via Photoshop (found through its App Paths
/// entry, so any version), anything else in its default app. Only existing files; never a command, URL or program
/// (a photo browser has no reason to start one, and a share may hold anything).
pub fn open(paths: &[String]) -> Result<(), String> {
    let (refused, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().map(PathBuf::from).filter(|p| p.is_file()).partition(|p| runs(p));
    let (photos, others): (Vec<&PathBuf>, Vec<&PathBuf>) = files.iter().partition(|p| fs::opens_in_camera_raw(p));
    if !photos.is_empty() {
        let params = photos.iter().map(|p| format!("\"{}\"", p.display())).collect::<Vec<_>>().join(" ");
        if !shell_open("Photoshop.exe", Some(&params)) {
            return Err("Photoshop wasn't found. Camera Raw opens through Photoshop; install it, then try again.".into());
        }
    }
    for p in others {
        if !shell_open(p, None) {
            return Err(format!("Windows has no app to open {}", p.display()));
        }
    }
    match refused.first() {
        Some(p) => Err(format!("Index doesn't run programs or scripts: open {} from Explorer.", fs::name(p))),
        None => Ok(()),
    }
}

/// Shows a file or folder selected in Explorer, or (inside) opens a folder in Explorer. Only existing paths.
pub fn reveal(path: &Path, inside: bool) -> Result<(), String> {
    if !path.exists() || (inside && !path.is_dir()) {
        return Err(format!("{} isn't there anymore", path.display()));
    }
    let params = if inside { format!("\"{}\"", path.display()) } else { format!("/select,\"{}\"", path.display()) };
    if shell_open("explorer.exe", Some(&params)) { Ok(()) } else { Err("Explorer didn't start".into()) }
}

/// Hides or unhides a file, as Explorer's Hidden checkbox does.
pub fn set_hidden(path: &Path, hidden: bool) {
    let attr = if hidden { FILE_ATTRIBUTE_HIDDEN } else { FILE_ATTRIBUTE_NORMAL };
    // SAFETY: the wide path is NUL-terminated and lives until the call returns.
    unsafe { SetFileAttributesW(wide(path).as_ptr(), attr) };
}

/// The clipboard's text, for Paste in the app's own text menu: the webview's clipboard API would first ask the user
/// for permission. None when the clipboard holds no text or another program has it open.
pub fn clipboard_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    // SAFETY: the handle and its lock are checked non-null, and reads stay inside the block's size.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let text = (!handle.is_null()).then(|| GlobalLock(handle) as *const u16).filter(|p| !p.is_null()).map(|p| {
            // Up to its end, or its block's end if another program left out the closing NUL.
            let len = (0..GlobalSize(handle) / 2).take_while(|&i| *p.add(i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            GlobalUnlock(handle);
            text
        });
        CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_and_scripts_are_not_opened() {
        for name in ["setup.exe", "RUN.BAT", "a.ps1", "photo.jpg.lnk", "x.appref-ms"] {
            assert!(runs(Path::new(name)), "{name}");
        }
        for name in ["a.NEF", "b.dng", "notes.pdf", "clip.mp4", "exe", "readme"] {
            assert!(!runs(Path::new(name)), "{name}");
        }
    }
}
