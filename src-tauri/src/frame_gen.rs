use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::catalog;
use crate::hardware;
use crate::state::AppState;
use crate::util;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FrameGenStatus {
    /// RTX 20/30: the only cards where the unlocker route applies.
    pub eligible: bool,
    /// All three pieces are in place (runtime, unlocker, launcher hooks).
    pub enabled: bool,
    pub reason: String,
    pub streamline: bool,
    pub unlocker: bool,
    pub launcher_hooks: bool,
    pub upscaler: String,
    pub frame_generator: String,
    pub frame_generation: String,
    pub script: Option<String>,
    pub revert_script: Option<String>,
    pub can_enable: bool,
    pub can_revert: bool,
}

fn profile(id: &str) -> Result<(), String> {
    catalog::profiles()
        .into_iter()
        .find(|p| p.id == id)
        .map(|_| ())
        .ok_or_else(|| format!("unknown runner {id}"))
}

fn ini_value(path: &Path, key: &str) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        if let Some((name, value)) = line.split_once('=') {
            if name.trim().eq_ignore_ascii_case(key) {
                return value.trim().to_string();
            }
        }
    }
    String::new()
}

fn settings_ini(install: &Path) -> Option<PathBuf> {
    let data = install.join("data");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(&data).ok()?.flatten() {
        let ini = entry.path().join("settings.ini");
        let Ok(meta) = fs::metadata(&ini) else { continue };
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|(stamp, _)| modified > *stamp).unwrap_or(true) {
            best = Some((modified, ini));
        }
    }
    best.map(|(_, path)| path)
}

fn hooks_in(text: &str) -> bool {
    let active = |needle: &str| {
        text.lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .any(|line| line.contains(needle))
    };
    active("LARP_MFG_UNLOCKER") && active("LARP_FG_BACKEND")
}

fn collect(state: &AppState, id: &str) -> FrameGenStatus {
    let install = state.install_dir(id);
    let bin = install.join("bin");
    let streamline = bin.join("streamline").join("sl.interposer.dll").is_file();
    let unlocker = bin.join("mfg").join("winmm.dll").is_file();
    let launch = fs::read_to_string(bin.join("launch.ps1")).unwrap_or_default();
    let launcher_hooks = hooks_in(&launch);

    let settings = settings_ini(&install);
    let upscaler = settings
        .as_ref()
        .map(|path| ini_value(path, "upscaler"))
        .unwrap_or_default();
    let frame_generator = settings
        .as_ref()
        .map(|path| ini_value(path, "frame_generator"))
        .unwrap_or_default();
    let frame_generation = settings
        .as_ref()
        .map(|path| ini_value(path, "frame_generation"))
        .unwrap_or_default();

    let hw = hardware::detect_cached(false);
    let unlocked_tier = hw.gpu_vendor == "nvidia" && hardware::is_rtx(&hw.gpu);
    let gen20_30 = hardware::is_rtx20_or_30(&hw.gpu);
    let reason = if unlocked_tier && gen20_30 {
        format!(
            "{} detected: DLSS frame generation needs Streamline plus the MFG unlocker on this card.",
            hw.gpu
        )
    } else if unlocked_tier {
        format!(
            "{} detected: DLSS-G works natively; the MFG unlocker lifts frame generation above 2x (3x–6x in the F10 menu).",
            hw.gpu
        )
    } else if hw.gpu_vendor == "nvidia" {
        format!("{} is not an RTX card the unlocker supports.", hw.gpu)
    } else {
        "The unlocker is an NVIDIA DLSS path; this GPU does not need it.".to_string()
    };

    let script = ["enable-dlss-fg.ps1"]
        .iter()
        .map(|name| install.join(name))
        .find(|path| path.is_file());
    let revert_script = ["revert-dlss-fg.ps1"]
        .iter()
        .map(|name| install.join(name))
        .find(|path| path.is_file());

    let enabled = streamline && unlocker && launcher_hooks;
    FrameGenStatus {
        eligible: unlocked_tier,
        enabled,
        reason,
        streamline,
        unlocker,
        launcher_hooks,
        upscaler,
        frame_generator,
        frame_generation,
        script: script.as_ref().map(|path| path.to_string_lossy().to_string()),
        revert_script: revert_script
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        can_enable: !enabled && script.is_some(),
        can_revert: enabled || revert_script.is_some(),
    }
}

#[tauri::command]
pub fn frame_gen_status(state: State<'_, AppState>, id: String) -> Result<FrameGenStatus, String> {
    profile(&id)?;
    Ok(collect(&state, &id))
}

fn run_powershell(
    app: &AppHandle,
    state: &AppState,
    id: &str,
    args: &[String],
) -> Result<i32, String> {
    let mut command = Command::new("powershell");
    command.arg("-NoProfile").arg("-ExecutionPolicy").arg("Bypass");
    for arg in args {
        command.arg(arg);
    }
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let output = command
        .output()
        .map_err(|e| format!("could not start PowerShell: {e}"))?;

    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let line = line.trim();
        if !line.is_empty() {
            state.emit_log(app, id, line, "launcher");
        }
    }
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        let line = line.trim();
        if !line.is_empty() {
            state.emit_log(app, id, &format!("error: {line}"), "launcher");
        }
    }
    Ok(output.status.code().unwrap_or(-1))
}

fn write_setting(path: &Path, key: &str, value: &str) -> Result<(), String> {
    let content = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let (next, _) = util::set_ini_value(&content, key, value);
    if next != content {
        util::atomic_write(path, next.as_bytes()).map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    Ok(())
}

#[tauri::command]
pub fn enable_frame_generation(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<FrameGenStatus, String> {
    profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before changing its files.".to_string());
    }
    if state.is_busy(&id) {
        return Err("An install is still running.".to_string());
    }

    let current = collect(&state, &id);
    if !current.eligible {
        return Err(current.reason);
    }
    let script = current
        .script
        .clone()
        .ok_or("This install has no enable-dlss-fg.ps1. Update the runner, then try again.")?;

    let install = state.install_dir(&id);
    state.emit_log(&app, &id, "Setting up DLSS frame generation (Streamline + MFG unlocker)…", "launcher");
    let mut args = vec![
        "-File".to_string(),
        script.clone(),
        "-LarpRoot".to_string(),
        install.to_string_lossy().to_string(),
    ];
    // A local streamline\ folder beside the script means no download is needed.
    if install.join("streamline").join("sl.interposer.dll").is_file() {
        args.push("-SkipDownload".to_string());
    }
    let code = run_powershell(&app, &state, &id, &args)?;
    if code != 0 {
        let message = format!("The setup script exited with code {code}. See the console above for the reason.");
        state.launcher_log(&format!("frame gen enable failed id={id} code={code}"));
        return Err(message);
    }

    if let Some(settings) = settings_ini(&install) {
        write_setting(&settings, "upscaler", "dlss")?;
        write_setting(&settings, "frame_generator", "dlss")?;
        write_setting(&settings, "frame_generation", "2x")?;
        state.emit_log(&app, &id, "settings.ini: upscaler = dlss, frame_generator = dlss, frame_generation = 2x", "launcher");
    }

    let after = collect(&state, &id);
    state.launcher_log(&format!("frame gen enabled id={id} ok={}", after.enabled));
    if !after.enabled {
        return Err("The script finished but the pieces are not all in place. Check mfg\\winmm.dll beside the script, then run it again.".to_string());
    }
    state.emit_log(
        &app,
        &id,
        "Frame generation is set up. Launch and check logs\\play.log for \"DLSS Frame Generation switched on=true\".",
        "launcher",
    );
    Ok(after)
}

#[tauri::command]
pub fn disable_frame_generation(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<FrameGenStatus, String> {
    profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before changing its files.".to_string());
    }

    let current = collect(&state, &id);
    if let Some(revert) = current.revert_script.clone() {
        let install = state.install_dir(&id);
        let code = run_powershell(
            &app,
            &state,
            &id,
            &[
                "-File".to_string(),
                revert,
                "-LarpRoot".to_string(),
                install.to_string_lossy().to_string(),
            ],
        )?;
        if code != 0 {
            return Err(format!("The revert script exited with code {code}."));
        }
    } else {
        // No revert script in this package: comment out the two launcher lines
        // in place and switch the layer's own generator, per the guide.
        let install = state.install_dir(&id);
        let launch = install.join("bin").join("launch.ps1");
        if launch.is_file() {
            let text = fs::read_to_string(&launch).map_err(|e| e.to_string())?;
            let mut out = String::new();
            let mut changed = false;
            for line in text.lines() {
                let trimmed = line.trim_start();
                if !trimmed.starts_with('#')
                    && (trimmed.contains("LARP_MFG_UNLOCKER") || trimmed.contains("LARP_FG_BACKEND"))
                {
                    out.push_str("# ");
                    out.push_str(line);
                    out.push('\n');
                    changed = true;
                } else {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            if changed {
                util::atomic_write(&launch, out.as_bytes()).map_err(|e| e.to_string())?;
                state.emit_log(&app, &id, "launch.ps1: commented out the MFG unlocker lines.", "launcher");
            }
        }
        if let Some(settings) = settings_ini(&install) {
            write_setting(&settings, "frame_generator", "mvfg")?;
            state.emit_log(
                &app,
                &id,
                "settings.ini: frame_generator = mvfg (the layer's own generator).",
                "launcher",
            );
        }
    }

    state.launcher_log(&format!("frame gen disabled id={id}"));
    Ok(collect(&state, &id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hooks_detection_ignores_commented_lines() {
        let on = "$env:LARP_MFG_UNLOCKER = '1'\n$env:LARP_FG_BACKEND = 'streamline'\n";
        assert!(hooks_in(on));

        let off = "# $env:LARP_MFG_UNLOCKER = '1'\n# $env:LARP_FG_BACKEND = 'streamline'\n";
        assert!(!hooks_in(off));

        assert!(!hooks_in("$env:LARP_MFG_UNLOCKER = '1'\n"));
    }

    #[test]
    fn ini_value_reads_plain_keys_and_skips_comments() {
        let dir = std::env::temp_dir().join(format!("ll-fg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.ini");
        fs::write(
            &file,
            "; upscaler = off\n[picture]\nupscaler = dlss\nframe_generator = dlss\nframe_generation = 2x\n",
        )
        .unwrap();

        assert_eq!(ini_value(&file, "upscaler"), "dlss");
        assert_eq!(ini_value(&file, "frame_generation"), "2x");
        assert_eq!(ini_value(&file, "missing"), "");

        let _ = fs::remove_dir_all(dir);
    }
}
