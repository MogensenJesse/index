//! Windows shell calls: open files in their app, show one in Explorer, hide a file, read the clipboard.
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FindClose, FindFirstFileW, GetFileVersionInfoSizeW, GetFileVersionInfoW,
    SetFileAttributesW, VS_FIXEDFILEINFO, VerQueryValueW, WIN32_FIND_DATAW,
};
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

use crate::fs;

/// A NUL-terminated UTF-16 string, as Win32 calls take them.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// An existing path with each name in its own letter case, whatever it was typed in. A network share's own name stays as
/// typed. (Not `canonicalize`, which turns a mapped drive into its share.)
pub fn real_case(path: &str) -> String {
    let mut real = PathBuf::new();
    for part in Path::new(path).components() {
        let name = match part {
            Component::Normal(name) => name,
            Component::Prefix(p) if matches!(p.kind(), std::path::Prefix::Disk(_)) => {
                real.push(part.as_os_str().to_ascii_uppercase());
                continue;
            }
            _ => {
                real.push(part);
                continue;
            }
        };
        // SAFETY: a zeroed WIN32_FIND_DATAW is valid, and the wide path is NUL-terminated and outlives the call.
        let mut found: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        let handle = unsafe { FindFirstFileW(wide(real.join(name)).as_ptr(), &mut found) };
        if handle == INVALID_HANDLE_VALUE {
            real.push(name);
            continue;
        }
        // SAFETY: the handle is valid, checked above.
        unsafe { FindClose(handle) };
        let len = found.cFileName.iter().position(|&c| c == 0).unwrap_or(found.cFileName.len());
        real.push(String::from_utf16_lossy(&found.cFileName[..len]));
    }
    real.to_string_lossy().into_owned()
}

/// A program's or DLL's version as its Properties show it ("19.0.1.21").
pub fn file_version(path: &Path) -> Option<String> {
    let name = wide(path);
    // SAFETY: the name is NUL-terminated; the buffer is as long as Windows asked for, and VerQueryValueW points into it.
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut());
        let mut data = vec![0u8; size as usize];
        if size == 0 || GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let (mut info, mut len) = (std::ptr::null_mut(), 0);
        if VerQueryValueW(data.as_ptr().cast(), wide("\\").as_ptr(), &mut info, &mut len) == 0 || info.is_null() {
            return None;
        }
        let v = &*(info as *const VS_FIXEDFILEINFO);
        Some(format!("{}.{}.{}.{}", v.dwFileVersionMS >> 16, v.dwFileVersionMS & 0xffff, v.dwFileVersionLS >> 16, v.dwFileVersionLS & 0xffff))
    }
}

/// Windows' version as `ver` says it ("10.0.26300.7309"). Index itself is told 6.2: it doesn't declare it knows newer
/// Windows. The number is the last word in the brackets, whatever the language.
pub fn windows_version() -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("cmd").args(["/c", "ver"]).creation_flags(0x0800_0000).output().ok()?; // no window
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.split('[').nth(1)?.split(']').next()?.split_whitespace().last()?.to_string())
}

/// ShellExecute's "open" on a program or file; false when Windows can't. The program gets none of the caller's handles.
pub(crate) fn shell_open(file: impl AsRef<OsStr>, params: Option<&str>) -> bool {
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
        // Windows starts a program with at most this much text, and says no more than that it couldn't.
        let (len, most) = (params.encode_utf16().count(), 32_000);
        if len > most {
            return Err(format!("{} photos are too many to open at once: select {} or fewer.", photos.len(), photos.len() * most / len / 10 * 10));
        }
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

    /// Each name as it's written on disk; a name that isn't there, and a share's, as typed.
    #[test]
    fn typed_paths_get_their_own_letter_case() {
        let dir = std::env::temp_dir().join(format!("Index-Case-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Été 2026")).unwrap();
        let real = real_case(&dir.to_string_lossy());
        let typed = real_case(&dir.join("Été 2026").to_string_lossy().to_lowercase());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(typed, format!(r"{real}\Été 2026"));
        assert!(real.ends_with(&*fs::name(&dir)));
        assert_eq!(real_case(r"c:\"), r"C:\");
        assert_eq!(real_case(r"\\nas.invalid\Home"), r"\\nas.invalid\Home\");
    }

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
