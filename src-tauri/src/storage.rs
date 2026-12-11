use crate::util;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Below this much free space, shader/pipeline caching slows down and the game stutters.
pub const LOW_SPACE_BYTES: u64 = 20 * 1024 * 1024 * 1024;
/// Keep at least this share of the drive free; SSDs and Windows slow down when nearly full.
pub const LOW_SPACE_PERCENT: u64 = 10;
/// Keep some room so the move itself and the next update never fail.
pub const HEADROOM_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub path: String,
    pub exists: bool,
    pub writable: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// fixed | removable | network | cdrom | unknown
    pub drive_type: String,
    /// ssd | hdd | unknown
    pub media_type: String,
    /// Human-readable problems with putting runner data here.
    pub warnings: Vec<String>,
    /// True when free space is below the floor or the 10% rule.
    pub low_space: bool,
    /// Bytes currently used by the runner data that would be moved.
    pub data_size_bytes: u64,
    pub enough_space: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MoveReport {
    pub from: String,
    pub to: String,
    pub moved_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MoveProgress {
    pub done: u64,
    pub total: u64,
}

pub fn disk_info(path: &Path, data_size: u64) -> DiskInfo {
    let mut info = DiskInfo {
        path: path.to_string_lossy().to_string(),
        data_size_bytes: data_size,
        ..Default::default()
    };

    if !path.exists() {
        info.warnings.push("That folder does not exist yet.".to_string());
        return info;
    }
    info.exists = true;
    info.writable = is_writable(path);
    if !info.writable {
        info.warnings.push("This folder is not writable. Pick another one or run as administrator.".to_string());
    }

    let escaped = path.to_string_lossy().replace('\'', "''");
    let script = format!(
        r#"
$ErrorActionPreference = 'SilentlyContinue'
$di = [System.IO.DriveInfo]::new('{escaped}')
$media = ''
try {{
  $root = $di.RootDirectory.FullName.TrimEnd('\')
  $letter = $root.Substring(0,1)
  $pd = Get-Partition -DriveLetter $letter -ErrorAction Stop | Get-Disk | Get-PhysicalDisk -ErrorAction Stop
  $media = [string]$pd.MediaType
}} catch {{ }}
[pscustomobject]@{{
  total = [double]$di.TotalSize
  free = [double]$di.AvailableFreeSpace
  type = [string]$di.DriveType
  media = $media
}} | ConvertTo-Json -Compress
"#
    );

    if let Ok(output) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim()) {
            info.total_bytes = value["total"].as_f64().unwrap_or(0.0) as u64;
            info.free_bytes = value["free"].as_f64().unwrap_or(0.0) as u64;
            info.drive_type = match value["type"].as_str().unwrap_or("") {
                "Fixed" => "fixed",
                "Removable" => "removable",
                "Network" => "network",
                "CDRom" => "cdrom",
                _ => "unknown",
            }
            .to_string();
            info.media_type = match value["media"].as_str().unwrap_or("").to_ascii_lowercase().as_str() {
                "ssd" => "ssd",
                "hdd" => "hdd",
                _ => "unknown",
            }
            .to_string();
        }
    }

    info.enough_space = info.free_bytes > data_size + HEADROOM_BYTES;
    info.low_space = is_low_space(info.free_bytes, info.total_bytes);
    info.warnings = warnings_for(
        info.free_bytes,
        info.total_bytes,
        &info.drive_type,
        &info.media_type,
        data_size,
        info.enough_space,
    );

    info
}

/// Free space is "low" below 20 GB, or below 10% of the drive (whichever is bigger).
pub fn is_low_space(free_bytes: u64, total_bytes: u64) -> bool {
    if free_bytes == 0 {
        return false; // probe failed; do not cry wolf
    }
    if free_bytes < LOW_SPACE_BYTES {
        return true;
    }
    total_bytes > 0 && free_bytes.saturating_mul(100) < total_bytes.saturating_mul(LOW_SPACE_PERCENT)
}

/// Pure warning builder so the thresholds are testable without a real drive.
pub fn warnings_for(
    free_bytes: u64,
    total_bytes: u64,
    drive_type: &str,
    media_type: &str,
    data_size: u64,
    enough_space: bool,
) -> Vec<String> {
    let mut warnings = Vec::new();

    if is_low_space(free_bytes, total_bytes) {
        if free_bytes < LOW_SPACE_BYTES {
            warnings.push(format!(
                "Only {} free here. Runners need ~150 MB each and the shader cache grows to several GB; below about 20 GB free, shader caching slows down and the game stutters.",
                util::fmt_bytes(free_bytes)
            ));
        } else {
            let pct = if total_bytes > 0 {
                (free_bytes as f64 / total_bytes as f64 * 100.0).round() as u64
            } else {
                0
            };
            warnings.push(format!(
                "Only {} free of {} ({}%). Below about 10% free, Windows and shader caching slow down; the shader cache will grow by several GB as you play.",
                util::fmt_bytes(free_bytes),
                util::fmt_bytes(total_bytes),
                pct
            ));
        }
    }

    if data_size > 0 && free_bytes > data_size && free_bytes - data_size < LOW_SPACE_BYTES {
        warnings.push(format!(
            "Moving {} here leaves only {} free — below the 20 GB of headroom shader caching wants.",
            util::fmt_bytes(data_size),
            util::fmt_bytes(free_bytes - data_size)
        ));
    }

    if drive_type == "network" {
        warnings.push(
            "This is a network drive. Shader caching writes thousands of small files, which is slow over the network and will show up as stutter in game."
                .to_string(),
        );
    }
    if drive_type == "removable" {
        warnings.push(
            "This is a removable drive. Slow flash storage or a loose cable can stall shader caching and cause hitches."
                .to_string(),
        );
    }
    if media_type == "hdd" {
        warnings.push(
            "Mechanical drive detected. Pipeline cache reads and writes are slower than on an SSD, so expect longer first-launch compiles and some stutter."
                .to_string(),
        );
    }
    if data_size > 0 && !enough_space {
        warnings.push(format!(
            "Not enough room to move {} of runner data here: {} free is needed to move it safely.",
            util::fmt_bytes(data_size),
            util::fmt_bytes(data_size + HEADROOM_BYTES)
        ));
    }
    warnings
}

fn is_writable(path: &Path) -> bool {
    let probe = path.join(".ll-write-test");
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn data_size(from: &Path) -> u64 {
    let mut total = 0;
    for sub in ["runners", "downloads", "logs"] {
        total += util::dir_size(&from.join(sub));
    }
    for file in ["config.json", "state.json"] {
        total += fs::metadata(from.join(file)).map(|meta| meta.len()).unwrap_or(0);
    }
    total
}

/// Moves the whole data folder into `to` — runners/, downloads/, logs/ and the
/// config/state files — rolling back on any failure. Same-volume moves are
/// renames; cross-volume moves copy with progress.
pub fn move_data(
    from: &Path,
    to: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<u64, String> {
    let total = data_size(from);
    for sub in ["runners", "downloads", "logs"] {
        fs::create_dir_all(to.join(sub))
            .map_err(|e| format!("create {}: {e}", to.join(sub).display()))?;
    }

    let mut done: u64 = 0;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut last_emit = Instant::now();

    let outcome = (|| -> Result<(), String> {
        for sub in ["runners", "downloads", "logs"] {
            let source_dir = from.join(sub);
            if !source_dir.is_dir() {
                continue;
            }
            for entry in
                fs::read_dir(&source_dir).map_err(|e| format!("read {}: {e}", source_dir.display()))?
            {
                let entry = entry.map_err(|e| e.to_string())?;
                let src = entry.path();
                let dst = to.join(sub).join(entry.file_name());
                if dst.exists() {
                    return Err(format!("{} already exists in the target folder.", dst.display()));
                }

                match fs::rename(&src, &dst) {
                    Ok(()) => {
                        done += util::dir_size(&dst);
                        progress(done, total);
                        moved.push((src, dst));
                    }
                    Err(_) => {
                        // Different volume: copy, then delete the source.
                        copy_entry(&src, &dst, &mut done, total, &mut |d, t| {
                            if last_emit.elapsed() > Duration::from_millis(250) {
                                progress(d, t);
                                last_emit = Instant::now();
                            }
                        })?;
                        if src.is_dir() {
                            fs::remove_dir_all(&src)
                        } else {
                            fs::remove_file(&src)
                        }
                        .map_err(|e| format!("remove {}: {e}", src.display()))?;
                        progress(done, total);
                        moved.push((src, dst));
                    }
                }
            }
        }
        // The config and the install records travel with the data folder.
        for name in ["config.json", "state.json"] {
            let src = from.join(name);
            if !src.is_file() {
                continue;
            }
            let dst = to.join(name);
            if dst.exists() {
                return Err(format!("{} already exists in the target folder.", dst.display()));
            }
            match fs::rename(&src, &dst) {
                Ok(()) => {
                    done += fs::metadata(&dst).map(|meta| meta.len()).unwrap_or(0);
                    progress(done, total);
                    moved.push((src, dst));
                }
                Err(_) => {
                    copy_entry(&src, &dst, &mut done, total, &mut |_, _| {})?;
                    fs::remove_file(&src).map_err(|e| format!("remove {}: {e}", src.display()))?;
                    progress(done, total);
                    moved.push((src, dst));
                }
            }
        }
        Ok(())
    })();

    if let Err(error) = outcome {
        // Put back everything that already moved, newest first.
        for (src, dst) in moved.into_iter().rev() {
            if !dst.exists() {
                continue;
            }
            if fs::rename(&dst, &src).is_err() {
                let mut sink = 0u64;
                let _ = copy_entry(&dst, &src, &mut sink, 0, &mut |_, _| {});
                if dst.is_dir() {
                    let _ = fs::remove_dir_all(&dst);
                } else {
                    let _ = fs::remove_file(&dst);
                }
            }
        }
        return Err(format!("{error} Everything that moved was put back."));
    }

    Ok(done)
}

fn copy_entry(
    from: &Path,
    to: &Path,
    done: &mut u64,
    total: u64,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    if from.is_dir() {
        fs::create_dir_all(to).map_err(|e| format!("create {}: {e}", to.display()))?;
        for entry in fs::read_dir(from).map_err(|e| format!("read {}: {e}", from.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_entry(&entry.path(), &to.join(entry.file_name()), done, total, progress)?;
        }
        return Ok(());
    }

    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    fs::copy(from, to).map_err(|e| format!("copy {}: {e}", from.display()))?;
    *done += fs::metadata(to).map(|meta| meta.len()).unwrap_or(0);
    progress(*done, total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_data_between_folders() {
        let base = std::env::temp_dir().join(format!("ll-move-{}", std::process::id()));
        let from = base.join("from");
        let to = base.join("to");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(from.join("runners/larp-nvidia/bin")).unwrap();
        fs::write(from.join("runners/larp-nvidia/bin/larp.exe"), b"x").unwrap();
        fs::create_dir_all(from.join("downloads")).unwrap();
        fs::write(from.join("downloads/a.zip"), b"zz").unwrap();
        fs::create_dir_all(&to).unwrap();

        let moved = move_data(&from, &to, &mut |_, _| {}).unwrap();

        assert!(moved > 0);
        assert!(to.join("runners/larp-nvidia/bin/larp.exe").exists());
        assert!(to.join("downloads/a.zip").exists());
        assert!(!from.join("runners/larp-nvidia").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn refuses_a_collision_and_rolls_back() {
        let base = std::env::temp_dir().join(format!("ll-move2-{}", std::process::id()));
        let from = base.join("from");
        let to = base.join("to");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(from.join("runners/r1")).unwrap();
        fs::write(from.join("runners/r1/a.exe"), b"x").unwrap();
        fs::create_dir_all(to.join("runners/r1")).unwrap();

        let result = move_data(&from, &to, &mut |_, _| {});

        assert!(result.is_err());
        assert!(from.join("runners/r1/a.exe").exists(), "source must be restored");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn warns_on_low_space_and_slow_media() {
        let gib = 1024u64 * 1024 * 1024;

        let floor = warnings_for(5 * gib, 500 * gib, "fixed", "ssd", 0, true);
        assert_eq!(floor.len(), 1);
        assert!(floor[0].contains("Only"));

        // 36 GB free on a 446 GB drive is ~8%: low even though it is above the 20 GB floor.
        let percent = warnings_for(36 * gib, 446 * gib, "fixed", "ssd", 0, true);
        assert_eq!(percent.len(), 1);
        assert!(percent[0].contains("(8%)"));

        let fine = warnings_for(100 * gib, 500 * gib, "fixed", "ssd", 0, true);
        assert!(fine.is_empty());

        let network = warnings_for(100 * gib, 500 * gib, "network", "unknown", 0, true);
        assert!(network.iter().any(|w| w.contains("network drive")));

        let hdd = warnings_for(100 * gib, 500 * gib, "fixed", "hdd", 0, true);
        assert!(hdd.iter().any(|w| w.contains("Mechanical")));

        // Moving 10 GB would leave 12 GB, below the 20 GB headroom.
        let projected = warnings_for(22 * gib, 500 * gib, "fixed", "ssd", 10 * gib, true);
        assert!(projected.iter().any(|w| w.contains("Moving")));

        let cramped = warnings_for(2 * gib, 500 * gib, "fixed", "ssd", 10 * gib, false);
        assert!(cramped.iter().any(|w| w.contains("Not enough room")));
    }

    #[test]
    fn low_space_rule_uses_the_floor_and_the_share() {
        let gib = 1024u64 * 1024 * 1024;
        assert!(is_low_space(19 * gib, 500 * gib));
        assert!(is_low_space(36 * gib, 446 * gib));
        assert!(!is_low_space(100 * gib, 500 * gib));
        assert!(!is_low_space(0, 500 * gib));
    }
}
