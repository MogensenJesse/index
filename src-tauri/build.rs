use std::path::Path;

fn main() {
    bundle_vips_dlls();
    tauri_build::build()
}

/// Copies the libvips DLLs (from the vips-pipeline crate's libvips folder) into native-dlls/, which the installer
/// bundles and its hook (windows/hooks.nsh) puts next to index.exe. Debug builds get them from the crate itself.
fn bundle_vips_dlls() {
    let bin = Path::new(&std::env::var("DEP_VIPS_ROOT").expect("vips-pipeline sets DEP_VIPS_ROOT")).join("bin");
    println!("cargo:rerun-if-changed={}", bin.display());
    let dest = Path::new("native-dlls");
    std::fs::create_dir_all(dest).expect("native-dlls folder");
    for entry in std::fs::read_dir(&bin).expect("the libvips bin folder").flatten() {
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        let same = std::fs::metadata(&to).map(|m| m.len()).ok() == entry.metadata().map(|m| m.len()).ok();
        if from.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) && !same {
            std::fs::copy(&from, &to).expect("copy a libvips DLL");
        }
    }
}
