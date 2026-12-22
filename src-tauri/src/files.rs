//! Explorer's file tools for the grid. The clipboard is Windows' own, so files copied in Index paste in Explorer and the
//! other way round. Copy, move and delete go through the shell, as Explorer's do: name clashes get Windows' Replace or
//! Skip dialog, long jobs its progress window, and deletes the Recycle Bin. The files Index hides but that belong to a
//! photo (its sidecars) always go along with it.
use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Shell::{
    DragQueryFileW, FO_COPY, FO_DELETE, FO_MOVE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR,
    FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
};

use crate::win::wide;
use crate::{fs, history};

const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;
const DROPEFFECT_LINK: u32 = 4;

/// The paths with each photo's sidecars that exist (see fs::sidecars), which go where it goes.
pub fn with_sidecars(paths: &[PathBuf]) -> Vec<PathBuf> {
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    let mut seen: HashSet<String> = paths.iter().map(|p| key(p)).collect();
    let mut out = paths.to_vec();
    for p in paths {
        out.extend(fs::sidecars(p).into_iter().filter(|s| s.is_file() && seen.insert(key(s))));
    }
    out
}

/// Paths as the shell and the clipboard take them: each one NUL-terminated, then one more NUL.
fn path_list(paths: &[PathBuf]) -> Vec<u16> {
    let mut list: Vec<u16> = paths.iter().flat_map(wide).collect();
    list.push(0);
    list
}

/// "Preferred DropEffect": how Explorer tells a cut from a copy on the clipboard.
fn effect_format() -> u32 {
    // SAFETY: the wide string is NUL-terminated and lives until the call returns.
    unsafe { RegisterClipboardFormatW(wide("Preferred DropEffect").as_ptr()) }
}

/// Moveable global memory holding `bytes`, as the clipboard takes it.
unsafe fn global(bytes: &[u8]) -> Result<*mut core::ffi::c_void, String> {
    // SAFETY: `p` is checked non-null and points at a block of `bytes.len()` bytes.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        let p = if h.is_null() { std::ptr::null_mut() } else { GlobalLock(h) as *mut u8 };
        if p.is_null() {
            return Err("out of memory for the clipboard".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        GlobalUnlock(h);
        Ok(h)
    }
}

/// Puts the files (with their sidecars) on the clipboard the way Explorer's Copy or Cut does. `hwnd`: Index's window,
/// which owns the clipboard while it holds them.
pub fn to_clipboard(hwnd: isize, paths: &[PathBuf], cut: bool) -> Result<(), String> {
    // DROPFILES: where the list starts (20, its own size), a point, fNC, then fWide = 1 for UTF-16.
    let mut drop: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    drop.extend(path_list(&with_sidecars(paths)).iter().flat_map(|c| c.to_le_bytes()));
    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
    // SAFETY: both blocks are live; each is freed only where the clipboard didn't take it.
    unsafe {
        let files = global(&drop)?;
        let effect = global(&effect.to_le_bytes()).inspect_err(|_| drop_global(files))?;
        if OpenClipboard(hwnd as _) == 0 {
            drop_global(files);
            drop_global(effect);
            return Err("another program is using the clipboard; try again".into());
        }
        EmptyClipboard();
        // The clipboard owns what it took; what it refused is still ours to free.
        let took_files = !SetClipboardData(CF_HDROP, files).is_null();
        if !took_files {
            drop_global(files);
        }
        if SetClipboardData(effect_format(), effect).is_null() {
            drop_global(effect);
        }
        CloseClipboard();
        if took_files { Ok(()) } else { Err("the clipboard didn't take the files".into()) }
    }
}

unsafe fn drop_global(h: *mut core::ffi::c_void) {
    // SAFETY: the caller passes a block from `global` that nothing else owns.
    unsafe { GlobalFree(h) };
}

/// The files on the clipboard, and whether they were cut (to move) rather than copied; None when it holds no files.
pub fn from_clipboard() -> Option<(Vec<PathBuf>, bool)> {
    // SAFETY: handles are checked non-null and the effect block's size before reading it; every lock is undone.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let drop = GetClipboardData(CF_HDROP);
        let files: Vec<PathBuf> = if drop.is_null() {
            Vec::new()
        } else {
            (0..DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0))
                .map(|i| {
                    let len = DragQueryFileW(drop, i, std::ptr::null_mut(), 0) as usize;
                    let mut name = vec![0u16; len + 1];
                    DragQueryFileW(drop, i, name.as_mut_ptr(), len as u32 + 1);
                    PathBuf::from(OsString::from_wide(&name[..len]))
                })
                .collect()
        };
        let effect = GetClipboardData(effect_format());
        // A drop effect is 4 bytes; a smaller block (another program's mistake) is ignored, not read past.
        let p = if effect.is_null() || GlobalSize(effect) < 4 { std::ptr::null() } else { GlobalLock(effect) as *const u32 };
        let cut = !p.is_null() && p.read_unaligned() & DROPEFFECT_MOVE != 0;
        if !p.is_null() {
            GlobalUnlock(effect);
        }
        CloseClipboard();
        (!files.is_empty()).then_some((files, cut))
    }
}

/// After cut files are pasted they're gone from where they were, so the clipboard lets go of them, as in Explorer.
fn clear_clipboard(hwnd: isize) {
    // SAFETY: the clipboard is only emptied and closed once it opened.
    unsafe {
        if OpenClipboard(hwnd as _) != 0 {
            EmptyClipboard();
            CloseClipboard();
        }
    }
}

/// One shell file operation; false when the user cancelled it (partly).
fn shell(hwnd: isize, func: u32, paths: &[PathBuf], dest: Option<&Path>, flags: u32) -> Result<bool, String> {
    if paths.is_empty() {
        return Ok(true);
    }
    let from = path_list(&with_sidecars(paths));
    let to = dest.map(|d| path_list(&[d.to_path_buf()]));
    let mut op = SHFILEOPSTRUCTW {
        hwnd: hwnd as _,
        wFunc: func,
        pFrom: from.as_ptr(),
        pTo: to.as_ref().map_or(std::ptr::null(), |t| t.as_ptr()),
        fFlags: flags as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };
    // SAFETY: `from` and `to` are double-NUL-terminated lists that outlive the call.
    let code = unsafe { SHFileOperationW(&mut op) };
    if op.fAnyOperationsAborted != 0 {
        return Ok(false);
    }
    // Windows has shown its own message by now; this one goes in the status bar.
    if code != 0 { Err(format!("Windows couldn't finish that (error {code:#x})")) } else { Ok(true) }
}

/// How many items the grid shows of these: a sidecar that came along (from the clipboard) isn't one.
fn count(paths: &[PathBuf]) -> usize {
    match paths.iter().filter(|p| !fs::is_sidecar(&p.to_string_lossy())).count() {
        0 => paths.len(), // only sidecars: count them after all
        n => n,
    }
}

/// "3 items", counted so.
fn items(paths: &[PathBuf]) -> String {
    match count(paths) {
        1 => "1 item".into(),
        n => format!("{n} items"),
    }
}

/// Undoes a move or a folder's rename: each (now, was) back to where it was, which is free. Returns those that went
/// back and why the rest didn't.
pub fn put_back(hwnd: isize, pairs: &[(PathBuf, PathBuf)]) -> (Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let mut why = Vec::new();
    let (moved, renamed): (Vec<_>, Vec<_>) = pairs.iter().partition(|(now, was)| now.file_name() == was.file_name());
    for (now, was) in renamed {
        if let Err(e) = std::fs::rename(now, was) {
            why.push(format!("{}: {e}", fs::name(now)));
        }
    }
    let mut homes: Vec<&Path> = moved.iter().filter_map(|(_, was)| was.parent()).collect();
    homes.sort();
    homes.dedup();
    for home in homes {
        let mine: Vec<PathBuf> = moved.iter().filter(|(_, was)| was.parent() == Some(home)).map(|(now, _)| now.clone()).collect();
        // Made again if it's gone: the shell would take a missing folder for the file's new name.
        let result = std::fs::create_dir_all(home)
            .map_err(|e| format!("{}: {e}", home.display()))
            .and_then(|()| shell(hwnd, FO_MOVE, &mine, Some(home), FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR));
        let _ = crate::labels::carry(&mine, home, false);
        match result {
            Ok(true) => {}
            Ok(false) => why.push("cancelled".into()),
            Err(e) => why.push(e),
        }
    }
    (pairs.iter().filter(|(_, was)| was.exists()).cloned().collect(), why)
}

fn in_folder(path: &Path, folder: &Path) -> bool {
    path.parent().is_some_and(|d| d.to_string_lossy().eq_ignore_ascii_case(&folder.to_string_lossy()))
}

/// Copies (or moves) the files and folders into `dest`, and says what it did; false when cancelled partway. Copies
/// into their own folder are named "… - Copy", as in Explorer; moving into their own folder changes nothing.
pub fn transfer(hwnd: isize, paths: &[PathBuf], dest: &Path, copy: bool) -> Result<(String, bool), String> {
    let (same, other): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().cloned().partition(|p| in_folder(p, dest));
    if !copy && other.is_empty() {
        return Ok(("They're already in this folder".into(), true));
    }
    // What undo can take back: only names that were free, as a file that replaced another can't be told from it after.
    let photos_only = |p: &&PathBuf| !fs::is_sidecar(&p.to_string_lossy());
    let free: Vec<(PathBuf, PathBuf)> =
        other.iter().filter(photos_only).filter_map(|p| Some((p.clone(), dest.join(p.file_name()?)))).filter(|(_, to)| !to.exists()).collect();
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR;
    let done = if copy {
        shell(hwnd, FO_COPY, &other, Some(dest), flags)? && shell(hwnd, FO_COPY, &same, Some(dest), flags | FOF_RENAMEONCOLLISION)?
    } else {
        shell(hwnd, FO_MOVE, &other, Some(dest), flags)?
    };
    // Labels of files that keep them in the folder go along; the files are where they are, whatever this says.
    let _ = crate::labels::carry(&other, dest, copy);
    let n = items(if copy { paths } else { &other });
    if copy {
        let count = if done { count(paths) } else { free.iter().filter(|(_, to)| to.exists()).count() };
        history::note("Copy", Some(dest), count, format!("Index doesn't undo a copy: delete the copies in {} yourself", fs::name(dest)));
    } else {
        let moved: Vec<_> = free.into_iter().filter(|(from, to)| to.exists() && !from.exists()).collect();
        if moved.is_empty() && done {
            history::note("Move", Some(dest), count(&other), format!("Index can't undo this move: the files replaced others in {}", fs::name(dest)));
        }
        history::did(&format!("Move to {}", fs::name(dest)), history::Files::Moved(moved));
    }
    let verb = if copy { "Copied" } else { "Moved" };
    Ok((if done { format!("{verb} {n}") } else { format!("{verb} part of {n}: cancelled") }, done))
}

/// Pastes the clipboard's files into `dest`: moved when they were cut, copied otherwise.
pub fn paste(hwnd: isize, dest: &Path) -> Result<String, String> {
    let (files, cut) = from_clipboard().ok_or("There are no files on the clipboard to paste")?;
    let moves = cut && files.iter().any(|f| !in_folder(f, dest));
    let (report, done) = transfer(hwnd, &files, dest, !cut)?;
    // A cut ends with its paste, as in Explorer; pasted where it already was, it stays on the clipboard.
    if moves && done {
        clear_clipboard(hwnd);
    }
    Ok(report)
}

/// Deletes the files and folders: to the Recycle Bin without asking, as Explorer does, or (`permanent`) for good once
/// Windows has asked. Too big for the Recycle Bin, or on a network drive, which has none, Windows asks before deleting
/// for good.
pub fn delete(hwnd: isize, paths: &[PathBuf], permanent: bool) -> Result<String, String> {
    let flags = if permanent { 0 } else { FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING };
    let done = shell(hwnd, FO_DELETE, paths, None, flags)?;
    let _ = crate::labels::forget(paths.iter().filter(|p| crate::xmp::in_folder(p)).cloned());
    let gone: Vec<PathBuf> = paths.iter().filter(|p| !p.exists()).cloned().collect();
    if gone.is_empty() {
        return if done { Err("Windows deleted nothing".into()) } else { Ok("Nothing deleted: cancelled".into()) };
    }
    let (n, binned) = (items(&gone), !permanent && !fs::on_network(&gone[0]));
    let they = if count(&gone) == 1 { "It's" } else { "They're" };
    let advice = if binned { format!("{they} in the Recycle Bin: restore {n} there") } else { format!("Undo can't bring back {n} deleted for good") };
    history::note("Delete", gone[0].parent(), count(&gone), advice);
    let said = if binned { format!("Moved {n} to the Recycle Bin") } else { format!("Deleted {n}") };
    Ok(if done { said } else { format!("{said}, then cancelled") })
}

/// Makes "New folder" in `parent` ("New folder (2)" when taken, and so on), as Explorer does.
pub fn new_folder(parent: &Path) -> Result<PathBuf, String> {
    for n in 1..1000 {
        let path = parent.join(if n == 1 { "New folder".into() } else { format!("New folder ({n})") });
        match std::fs::create_dir(&path) {
            Ok(()) => {
                history::note("New folder", Some(parent), 1, "Index doesn't undo a new folder: delete it if you don't need it".into());
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Couldn't make a folder in {}: {e}", parent.display())),
        }
    }
    Err("There are already 999 new folders here".into())
}

/// Renames a folder, or a photo with every file of its name stem (its sidecar, a JPEG twin), as Batch rename does.
/// `name` is the folder's new name or the photo's new name without its extension. Returns the new path.
pub fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    let dir = path.parent().ok_or("Can't rename a drive")?;
    if path.is_dir() {
        if let Some(why) = crate::rename::invalid(name) {
            return Err(format!("Can't rename to {why}"));
        }
        let to = dir.join(name);
        let only_case = to.to_string_lossy().eq_ignore_ascii_case(&path.to_string_lossy());
        if to.exists() && !only_case {
            return Err(format!("{name} already exists"));
        }
        std::fs::rename(path, &to).map_err(|e| format!("Couldn't rename: {e}"))?;
        if to != path {
            history::did("Rename", history::Files::Moved(vec![(path.to_path_buf(), to.clone())]));
        }
        return Ok(to);
    }
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ext) = file.rsplit_once('.').map_or((file.as_ref(), ""), |(s, e)| (s, e));
    rename_all(dir, vec![(stem.to_string(), name.to_string())], "Rename")?;
    Ok(dir.join(if ext.is_empty() { name.to_string() } else { format!("{name}.{ext}") }))
}

/// Renames by (old, new) name stem (see rename.rs), as one operation Ctrl+Z can undo.
pub fn rename_all(folder: &Path, mut pairs: Vec<(String, String)>, label: &str) -> Result<(), String> {
    pairs.retain(|(old, new)| old != new);
    crate::rename::run(folder, &pairs)?;
    history::did(label, history::Files::Renamed { folder: folder.to_path_buf(), pairs });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("index-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in files {
            std::fs::write(dir.join(f), f.as_bytes()).unwrap();
        }
        dir
    }

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn sidecars_go_with_their_photo_only() {
        let all = ["a.NEF", "a.xmp", "a.acr", "a.xmp.bak", "b.dng", "b.acr", "b.dng.xmp.bak", "c.jpg", "c.xmp", "c.acr"];
        let dir = folder("sidecars", &all);
        let picked: Vec<PathBuf> = ["a.NEF", "b.dng", "c.jpg"].iter().map(|f| dir.join(f)).collect();
        let moved = names(&with_sidecars(&picked));
        // c.xmp and c.acr may belong to a raw file of the same name, so a JPEG never takes them.
        assert_eq!(moved, ["a.NEF", "b.dng", "c.jpg", "a.xmp", "a.acr", "a.xmp.bak", "b.acr", "b.dng.xmp.bak"]);
        assert_eq!(with_sidecars(&[dir.join("a.NEF"), dir.join("a.xmp")]).len(), 4, "picked twice, listed once");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_folders_get_the_next_free_name() {
        let dir = folder("new", &[]);
        let made: Vec<String> = (0..3).map(|_| new_folder(&dir).unwrap().file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(made, ["New folder", "New folder (2)", "New folder (3)"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rename_takes_the_sidecar_along_and_refuses_clashes() {
        let dir = folder("rename", &["a.NEF", "a.xmp", "b.jpg", "c.jpg"]);
        std::fs::create_dir(dir.join("sub")).unwrap();
        assert_eq!(rename(&dir.join("a.NEF"), "house").unwrap(), dir.join("house.NEF"));
        assert!(dir.join("house.xmp").is_file() && !dir.join("a.xmp").exists());
        assert!(rename(&dir.join("c.jpg"), "b").is_err(), "b.jpg is taken");
        assert!(rename(&dir.join("sub"), "a:b").is_err());
        assert_eq!(rename(&dir.join("sub"), " Sub ").unwrap(), dir.join("Sub"), "trimmed; a change of case is fine");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Windows' own copy, move and delete, on temp files: sidecars go along, a copy into its own folder is "- Copy".
    #[test]
    fn copies_moves_and_deletes_with_sidecars() {
        let dir = folder("shell", &["a.NEF", "a.xmp", "b.jpg"]);
        let (sub, other) = (dir.join("sub"), dir.join("other"));
        std::fs::create_dir(&sub).unwrap();
        std::fs::create_dir(&other).unwrap();
        let list = |d: &Path| {
            let mut n: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            n.sort();
            n
        };
        assert_eq!(transfer(0, &[dir.join("a.NEF")], &sub, true).unwrap(), ("Copied 1 item".into(), true));
        assert_eq!(items(&[dir.join("a.NEF"), dir.join("a.xmp")]), "1 item", "as the clipboard holds a raw file");
        assert_eq!(list(&sub), ["a.NEF", "a.xmp"]);
        transfer(0, &[sub.join("a.NEF")], &sub, true).unwrap();
        assert_eq!(list(&sub), ["a - Copy.NEF", "a - Copy.xmp", "a.NEF", "a.xmp"]);
        assert_eq!(transfer(0, &[dir.join("b.jpg")], &dir, false).unwrap().0, "They're already in this folder");
        transfer(0, &[sub.clone(), dir.join("b.jpg")], &other, false).unwrap();
        assert_eq!(list(&other), ["b.jpg", "sub"]);
        assert_eq!(list(&other.join("sub")).len(), 4);
        // Deleting for good without Windows' question: the app's own deletes ask or use the Recycle Bin.
        assert!(shell(0, FO_DELETE, &[other.join("sub").join("a.NEF")], None, FOF_NOCONFIRMATION).unwrap());
        assert_eq!(list(&other.join("sub")), ["a - Copy.NEF", "a - Copy.xmp"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The clipboard round trip touches the user's clipboard, so it only runs on request.
    #[test]
    #[ignore]
    fn clipboard_round_trip() {
        let dir = folder("clip", &["a.NEF", "a.xmp", "b.jpg"]);
        to_clipboard(0, &[dir.join("a.NEF"), dir.join("b.jpg")], true).unwrap_or_else(|e| panic!("{e}"));
        let (files, cut) = from_clipboard().unwrap();
        assert_eq!((names(&files), cut), (vec!["a.NEF".to_string(), "b.jpg".into(), "a.xmp".into()], true));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
