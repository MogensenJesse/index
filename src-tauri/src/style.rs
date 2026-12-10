//! Apply My Style (`Documents\Tools\ApplyMyStyle`): learns your Camera Raw look from edited raw files and writes it
//! into unedited ones' sidecars. Index runs its `style.py` the way the Bridge panel does: `@list` of paths, its own venv.
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{fs, xmp};

static RUNNING: AtomicBool = AtomicBool::new(false);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The keyword `apply` puts on photos whose copied AI masks Camera Raw must recompute.
const AI_MASK: &str = ">update-ai-mask<";

/// The tool's folder, if its script and venv are there.
fn tool() -> Option<PathBuf> {
    let dir = Path::new(&std::env::var_os("USERPROFILE")?).join(r"Documents\Tools\ApplyMyStyle");
    (dir.join("style.py").is_file() && python(&dir).is_file()).then_some(dir)
}

fn python(dir: &Path) -> PathBuf {
    dir.join(r".venv\Scripts\python.exe")
}

/// How many edited photos the tool has learned from (0 before the first `learn`), or None without the tool.
pub fn learned() -> Option<u32> {
    let dir = tool()?;
    Some(std::fs::read_to_string(dir.join("style_memory.count")).ok().and_then(|n| n.trim().parse().ok()).unwrap_or(0))
}

/// Runs `style.py <cmd> @list` on the paths and returns what it printed. One run at a time; `apply` and `clean`
/// hold the XMP write lock, so a rating set meanwhile waits instead of being overwritten.
pub fn run(cmd: &str, paths: &[String]) -> Result<String, String> {
    if !matches!(cmd, "learn" | "apply" | "clean" | "reset") {
        return Err(format!("unknown style command {cmd}"));
    }
    let dir = tool().ok_or("Apply My Style wasn't found in Documents\\Tools\\ApplyMyStyle.")?;
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("Apply My Style is already running.".into());
    }
    let result = (|| {
        let list = std::env::temp_dir().join(format!("index-style-{}.txt", std::process::id()));
        std::fs::write(&list, paths.join("\n")).map_err(|e| format!("couldn't write the photo list: {e}"))?;
        let _one = matches!(cmd, "apply" | "clean").then(|| xmp::WRITE.lock().unwrap_or_else(|e| e.into_inner()));
        let out = Command::new(python(&dir))
            .arg("style.py")
            .arg(cmd)
            .arg(format!("@{}", list.display()))
            .current_dir(&dir)
            .env("PYTHONIOENCODING", "utf-8")
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::fs::remove_file(&list);
        let out = out.map_err(|e| format!("Apply My Style didn't start ({e})"))?;
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
        if out.status.success() {
            Ok(text(&out.stdout))
        } else {
            // sys.exit("message") ends up on stderr; a crash leaves a traceback whose last line says what happened.
            let err = text(&out.stderr);
            Err(err.lines().last().unwrap_or("Apply My Style failed").to_string())
        }
    })();
    RUNNING.store(false, Ordering::SeqCst);
    result
}

/// The raw files whose sidecar carries `update-ai-mask`; online-only sidecars are skipped, not downloaded.
pub fn ai_masks(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|p| {
            let xmp = Path::new(p).with_extension("xmp");
            std::fs::metadata(&xmp).is_ok_and(|m| !fs::online_only(&m))
                && std::fs::read_to_string(&xmp).is_ok_and(|x| x.contains(AI_MASK))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_photos_with_ai_masks_to_update() {
        let dir = std::env::temp_dir().join(format!("index-style-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bag = |k: &str| format!("<dc:subject><rdf:Bag><rdf:li>{k}</rdf:li></rdf:Bag></dc:subject>");
        std::fs::write(dir.join("a.xmp"), bag("update-ai-mask")).unwrap();
        std::fs::write(dir.join("b.xmp"), bag("needs-denoise")).unwrap();
        let raws: Vec<String> = ["a.NEF", "b.NEF", "c.NEF"].iter().map(|n| dir.join(n).to_string_lossy().into_owned()).collect();
        let found = ai_masks(&raws);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, [raws[0].clone()]);
        assert!(run("eval", &[]).is_err(), "only learn, apply, clean and reset");
    }
}
