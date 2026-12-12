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
    /// Drive holding the real folder ("C:").
    pub drive: String,
    /// Free bytes on that drive.
    pub free: u64,
    /// Size of that drive.
    pub total: u64,
    /// The drive is nearly full, so the cache should move.
    pub low: bool,
    /// Every fixed volume, so the UI can suggest a roomier one.
    pub volumes: Vec<Volume>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    pub root: String,
    pub free: u64,
    pub total: u64,
    /// Holds the cache right now.
    pub current: bool,
}

/// Under this much free space (or under 15% of the drive) the cache is treated
/// as a problem instead of a detail.
const LOW_FREE_BYTES: u64 = 20 * 1024 * 1024 * 1024;
const LOW_FREE_PERCENT: u64 = 15;

fn source() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("NVIDIA").join("DXCache"))
}

fn clean(path: &Path) -> PathBuf {
    util::clean_windows_path(path)
}

fn root_of(path: &Path) -> String {
    let text = clean(path).to_string_lossy().to_string();
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => {
            format!("{}:", letter.to_ascii_uppercase())
        }
        _ => String::new(),
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            free_available: *mut u64,
            total: *mut u64,
            total_free: *mut u64,
        ) -> i32;
    }

    pub fn drives() -> Vec<String> {
        let mask = unsafe { GetLogicalDrives() };
        (0..26)
            .filter(|bit| mask & (1 << bit) != 0)
            .map(|bit| format!("{}:", (b'A' + bit as u8) as char))
            .collect()
    }

    pub fn free_space(root: &str) -> Option<(u64, u64)> {
        let wide: Vec<u16> = std::ffi::OsStr::new(&format!("{root}\\"))
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) };
        (ok != 0).then_some((free, total))
    }
}

fn volumes(current: &str) -> Vec<Volume> {
    #[cfg(windows)]
    {
        let mut volumes: Vec<Volume> = win::drives()
            .into_iter()
            .filter_map(|root| {
                win::free_space(&root).map(|(free, total)| Volume {
                    current: root.eq_ignore_ascii_case(current),
                    root,
                    free,
                    total,
                })
            })
            .filter(|volume| volume.total > 0)
            .collect();
        volumes.sort_by_key(|volume| std::cmp::Reverse(volume.free));
        volumes
    }
    #[cfg(not(windows))]
    {
        let _ = current;
        Vec::new()
    }
}

fn info(path: &Path, force: bool) -> DriverCache {
    // canonicalize() also expands 8.3 short names (`RUNNER~1`), which would make
    // an ordinary folder look relocated; only a reparse point is a move.
    let is_link = std::fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false);
    let real = if is_link {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let drive = root_of(&real);
    let volumes = volumes(&drive);
    let (free, total) = volumes
        .iter()
        .find(|volume| volume.current)
        .map(|volume| (volume.free, volume.total))
        .unwrap_or((0, 0));
    let low = total > 0
        && (free < LOW_FREE_BYTES || free.saturating_mul(100) / total.max(1) < LOW_FREE_PERCENT);
    DriverCache {
        path: path.to_string_lossy().to_string(),
        // Measure where the files really are: after a move `path` is a junction,
        // and the walker deliberately never descends into links.
        bytes: crate::size_cache::scan(&real, force).bytes,
        moved: is_link && clean(&real) != clean(path),
        target: clean(&real).to_string_lossy().to_string(),
        drive,
        free,
        total,
        low,
        volumes,
    }
}

#[tauri::command]
pub async fn driver_cache_info(force: Option<bool>) -> Option<DriverCache> {
    // Summing tens of GB of driver blobs used to run on the main thread, which
    // froze the window every time the Storage pane opened.
    tokio::task::spawn_blocking(move || {
        let path = source()?;
        path.exists().then(|| info(&path, force.unwrap_or(false)))
    })
    .await
    .ok()
    .flatten()
}

fn free_on(dest: &Path) -> u64 {
    volumes(&root_of(dest))
        .into_iter()
        .find(|volume| volume.current)
        .map(|volume| volume.free)
        .unwrap_or(0)
}

/// Moves the driver cache to `target` and leaves a junction behind, so the
/// driver keeps writing there without knowing about it. Works again after a
/// previous move: the junction is followed, the real folder relocated and the
/// link repointed. The cache is regenerable, so a failure only costs time.
#[tauri::command]
pub async fn move_driver_cache(
    state: State<'_, AppState>,
    target: String,
) -> Result<DriverCache, String> {
    let src = source().ok_or("LOCALAPPDATA is not set.")?;
    if !src.exists() {
        return Err(
            "NVIDIA's shader cache folder does not exist yet. Run the game once first.".to_string(),
        );
    }
    if shared::running_image().is_some() {
        return Err("Close the game and both runners before moving the shader cache.".to_string());
    }

    let linked = std::fs::symlink_metadata(&src)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false);
    let real = std::fs::canonicalize(&src).unwrap_or_else(|_| src.clone());

    let picked = clean(&PathBuf::from(target.trim()));
    if picked.as_os_str().is_empty() {
        return Err("Pick a folder first.".to_string());
    }
    std::fs::create_dir_all(&picked).map_err(|e| format!("create {}: {e}", picked.display()))?;
    let named = picked
        .file_name()
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case("DXCache"))
        .unwrap_or(false);
    let dest = if named {
        picked.clone()
    } else {
        picked.join("DXCache")
    };
    if clean(&dest) == clean(&real) {
        return Ok(info(&src, true));
    }

    let bytes = crate::size_cache::scan(&real, true).bytes;
    let free = free_on(&dest);
    if free > 0 && free < bytes + 1024 * 1024 * 1024 {
        return Err(format!(
            "{} only has {} free; the cache needs {}. Pick another drive.",
            root_of(&dest),
            util::fmt_bytes(free),
            util::fmt_bytes(bytes + 1024 * 1024 * 1024)
        ));
    }

    if dest.exists()
        && std::fs::read_dir(&dest)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(true)
    {
        return Err(format!("{} already exists and is not empty.", dest.display()));
    }

    state.launcher_log(&format!(
        "moving NVIDIA shader cache {} -> {} ({bytes} bytes)",
        real.display(),
        dest.display()
    ));
    util::move_dir(&real, &dest)?;

    // The old junction now points at nothing; remove it before relinking.
    if linked {
        let _ = shared::remove_link(&src);
    }
    if let Err(error) = shared::junction(&src, &dest) {
        let _ = util::move_dir(&dest, &real);
        if linked {
            let _ = shared::junction(&src, &real);
        }
        return Err(format!(
            "Could not link the cache folder ({error}). It was moved back."
        ));
    }

    state.launcher_log(&format!(
        "nvidia shader cache moved {} -> {} ({bytes} bytes)",
        src.display(),
        dest.display()
    ));
    crate::size_cache::invalidate_all();
    Ok(info(&src, true))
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
        let report = info(&dir, true);
        assert!(!report.moved);
        assert_eq!(report.bytes, 32);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drive_letters_are_parsed_without_the_rest_of_the_path() {
        assert_eq!(root_of(Path::new(r"B:\NvidiaDXCache")), "B:");
        assert_eq!(root_of(Path::new(r"c:\Users\x")), "C:");
        assert_eq!(root_of(Path::new("relative\\dir")), "");
    }
}
