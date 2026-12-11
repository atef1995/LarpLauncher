use crate::shared;
use crate::state::AppState;
use crate::util;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::State;

/// NVIDIA's driver shader cache. It is not the runner's pipeline cache: the
/// driver keeps up to 256 MB blobs per pipeline set and grows to tens of GB.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DriverCache {
    /// Reporter path (`…\NVIDIA\DXCache`), which may be a junction.
    pub path: String,
    /// Bytes under it.
    pub bytes: u64,
    /// Where it really lives after a move.
    pub target: String,
    /// It already lives outside the default OS location.
    pub moved: bool,
}

fn source() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("NVIDIA").join("DXCache"))
}

fn clean(path: &Path) -> PathBuf {
    util::clean_windows_path(path)
}

fn info(path: &Path) -> DriverCache {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    DriverCache {
        path: path.to_string_lossy().to_string(),
        bytes: util::dir_size(path),
        moved: clean(&real) != clean(path),
        target: util::clean_windows_path(&real).to_string_lossy().to_string(),
    }
}

#[tauri::command]
pub fn driver_cache_info() -> Option<DriverCache> {
    let path = source()?;
    path.exists().then(|| info(&path))
}

/// Moves the driver cache to `target` and leaves a junction behind, so the
/// driver keeps writing there without knowing about it. The cache is
/// regenerable, so no data is at risk; failures put it back.
#[tauri::command]
pub async fn move_driver_cache(
    state: State<'_, AppState>,
    target: String,
) -> Result<DriverCache, String> {
    let src = source().ok_or("LOCALAPPDATA is not set.")?;
    if !src.exists() {
        return Err("NVIDIA's shader cache folder does not exist yet. Run the game once first.".to_string());
    }
    if shared::running_image().is_some() {
        return Err("Close the game and both runners before moving the shader cache.".to_string());
    }
    let real = std::fs::canonicalize(&src).unwrap_or_else(|_| src.clone());
    if clean(&real) != clean(&src) {
        return Err(format!(
            "It is already moved to {}. To relocate again, remove that junction first.",
            real.display()
        ));
    }

    let picked = clean(&PathBuf::from(target.trim()));
    if picked.as_os_str().is_empty() {
        return Err("Pick a folder first.".to_string());
    }
    std::fs::create_dir_all(&picked)
        .map_err(|e| format!("create {}: {e}", picked.display()))?;
    let named = picked
        .file_name()
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case("DXCache"))
        .unwrap_or(false);
    let dest = if named { picked.clone() } else { picked.join("DXCache") };
    if clean(&dest) == clean(&src) {
        return Ok(info(&src));
    }
    if dest.exists()
        && std::fs::read_dir(&dest)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(true)
    {
        return Err(format!("{} already exists and is not empty.", dest.display()));
    }

    let bytes = util::dir_size(&src);
    state.launcher_log(&format!(
        "moving NVIDIA shader cache {} -> {bytes} bytes",
        dest.display()
    ));
    util::move_dir(&src, &dest)?;
    if let Err(error) = shared::junction(&src, &dest) {
        let _ = util::move_dir(&dest, &src);
        return Err(format!(
            "Could not link the cache folder ({error}). It was moved back."
        ));
    }
    state.launcher_log(&format!(
        "nvidia shader cache moved {} -> {} ({bytes} bytes)",
        src.display(),
        dest.display()
    ));
    Ok(info(&src))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trajectory_of_an_unmoved_cache_is_reported_as_not_moved() {
        let dir = std::env::temp_dir().join(format!("ll-dxcache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin"), vec![0u8; 32]).unwrap();
        let report = info(&dir);
        assert!(!report.moved);
        assert_eq!(report.bytes, 32);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
