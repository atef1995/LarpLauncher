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
    /// The DLSS / Streamline files frame generation reads are all present.
    pub dlss_files: bool,
    /// What is missing, as `dlss\nvngx_dlssg.dll` style paths.
    pub missing_files: Vec<String>,
    /// Another installed runner carries every missing file, so they can be copied.
    pub can_install_files: bool,
    /// Where those files would come from, as a runner id (e.g. "larp-nvidia").
    pub files_source: String,
    /// What to do instead when this package has no enable-dlss-fg.ps1: each
    /// fork sets frame generation up differently, and "update the runner" is
    /// only true for an old LarpCity package.
    pub script_hint: String,
}

/// The files DLSS frame generation reads, split into the folder they belong to.
/// LarpCity and larp-more-better keep them under `bin\`, VODKA at the root.
const FRAME_GEN_FILES: [(&str, &str); 7] = [
    ("dlss", "nvngx_dlss.dll"),
    ("dlss", "nvngx_dlssg.dll"),
    ("streamline", "sl.interposer.dll"),
    ("streamline", "sl.common.dll"),
    ("streamline", "sl.dlss_g.dll"),
    ("streamline", "sl.reflex.dll"),
    ("streamline", "nvngx_dlssg.dll"),
];

fn folders(install: &Path, category: &str) -> Vec<PathBuf> {
    match category {
        "dlss" => vec![install.join("bin").join("dlss"), install.join("dlss")],
        _ => vec![install.join("bin").join("streamline"), install.join("streamline")],
    }
}

/// A folder to put `category/name` into: the one the package already uses, or a
/// new `bin\` folder when it has neither.
fn destination(install: &Path, category: &str) -> PathBuf {
    folders(install, category)
        .into_iter()
        .find(|path| path.is_dir())
        .unwrap_or_else(|| {
            let bin = install.join("bin");
            if bin.is_dir() {
                bin.join(category)
            } else {
                install.join(category)
            }
        })
}

fn missing_frame_gen_files(install: &Path) -> Vec<String> {
    FRAME_GEN_FILES
        .iter()
        .filter(|(category, name)| {
            !folders(install, category)
                .iter()
                .any(|folder| folder.join(name).is_file())
        })
        .map(|(category, name)| format!("{category}\\{name}"))
        .collect()
}

/// The folder a runner is installed in, whether or not this launcher wrote the
/// record itself (an adopted or seeded folder still carries its own files).
fn install_folder(state: &AppState, id: &str) -> Option<PathBuf> {
    let record = state.record(id);
    if !record.install_dir.trim().is_empty() {
        let dir = crate::util::clean_windows_path(Path::new(record.install_dir.trim()));
        if dir.is_dir() {
            return Some(dir);
        }
    }
    let dir = state.install_dir(id);
    let entry = catalog::profiles()
        .into_iter()
        .find(|profile| profile.id == id)
        .map(|profile| profile.launch.exe)
        .unwrap_or_default();
    if !entry.is_empty() && dir.join(&entry).is_file() {
        return Some(dir);
    }
    if dir.join("series-x.cmd").is_file() || dir.join("series-s.cmd").is_file() {
        return Some(dir);
    }
    None
}

/// First installed runner (other than `id`) holding a file with this name.
fn file_from(state: &AppState, id: &str, name: &str) -> Option<(String, PathBuf)> {
    for other in crate::shared::FAMILY {
        if other == id {
            continue;
        }
        let Some(install) = install_folder(state, other) else {
            continue;
        };
        for category in ["dlss", "streamline"] {
            for folder in folders(&install, category) {
                let candidate = folder.join(name);
                if candidate.is_file() {
                    return Some((other.to_string(), candidate));
                }
            }
        }
    }
    None
}

fn files_source(state: &AppState, id: &str, missing: &[String]) -> Option<String> {
    let mut source: Option<String> = None;
    for relative in missing {
        let name = relative.rsplit('\\').next().unwrap_or(relative);
        let (from, _) = file_from(state, id, name)?;
        if source.as_ref().is_some_and(|found| *found != from) {
            // Two sources are fine too; report the first one only.
            continue;
        }
        source = Some(from);
    }
    source
}

/// What to tell the user when this package ships no enable-dlss-fg.ps1.
fn setup_hint(id: &str, has_script: bool) -> String {
    if has_script {
        return String::new();
    }
    match id {
        "larp-more-better" => "Nothing to install here: larp-more-better's frame generation is built in. It ships its own DLSS and Streamline files, and its launcher or F10 menu picks the generator — MVFG (3x–6x) or FSR (2x). DLSS-G itself is refused by the driver on a 30-series card, so use MVFG.".to_string(),
        "vodka" => "VODKA installs its own runtimes: use Install runtimes on its card (DLSS, Streamline, MFG), then enable frame generation inside VODKA's launcher.".to_string(),
        _ => "This install has no enable-dlss-fg.ps1 (an older LarpCity package). Update the runner, then enable.".to_string(),
    }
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
    let reason = if id == "larp-more-better" {
        format!(
            "{} detected: frame generation is built into this fork — pick MVFG (3x–6x) or FSR (2x) in its launcher or the F10 menu. DLSS-G itself is not available on 30-series cards.",
            hw.gpu
        )
    } else if unlocked_tier && gen20_30 {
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
    let script_hint = setup_hint(id, script.is_some());
    let missing = missing_frame_gen_files(&install);
    let files_source = if missing.is_empty() {
        None
    } else {
        files_source(state, id, &missing)
    };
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
        dlss_files: missing.is_empty(),
        can_install_files: !missing.is_empty() && files_source.is_some(),
        files_source: files_source.unwrap_or_default(),
        missing_files: missing,
        script_hint,
    }
}

#[tauri::command]
pub fn frame_gen_status(state: State<'_, AppState>, id: String) -> Result<FrameGenStatus, String> {
    profile(&id)?;
    Ok(collect(&state, &id))
}

/// Copies the DLSS frame-generation DLLs the install is missing from another
/// installed runner that ships them (LarpCity and larp-more-better do). Nothing
/// is downloaded: the files are NVIDIA redistributables that already sit on disk.
#[tauri::command]
pub fn install_frame_gen_files(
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
    let install = state.install_dir(&id);
    let missing = missing_frame_gen_files(&install);
    if missing.is_empty() {
        return Ok(collect(&state, &id));
    }
    state.emit_log(
        &app,
        &id,
        &format!("Frame generation files missing: {}", missing.join(", ")),
        "launcher",
    );

    let mut failed: Vec<String> = Vec::new();
    for relative in &missing {
        let name = relative.rsplit('\\').next().unwrap_or(relative).to_string();
        let Some((_, from)) = file_from(&state, &id, &name) else {
            failed.push(relative.clone());
            continue;
        };
        let category = if relative.starts_with("dlss") { "dlss" } else { "streamline" };
        let dir = destination(&install, category);
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        fs::copy(&from, dir.join(&name)).map_err(|e| format!("copy {name}: {e}"))?;
        state.emit_log(
            &app,
            &id,
            &format!("Copied {name} from {}", from.display()),
            "launcher",
        );
    }

    if !failed.is_empty() {
        let message = format!(
            "No installed runner carries {}. Install or update LarpCity or larp-more-better (both ship the files), then try again.",
            failed.join(", ")
        );
        state.launcher_log(&format!("frame gen files incomplete id={id} missing={failed:?}"));
        return Err(message);
    }

    let after = collect(&state, &id);
    state.emit_log(
        &app,
        &id,
        "Frame generation files are in place. Enable still installs the MFG unlocker and the launcher hooks.",
        "launcher",
    );
    state.launcher_log(&format!(
        "frame gen files installed id={id} ready={} source={}",
        after.dlss_files, after.files_source
    ));
    Ok(after)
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

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-fg-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lists_what_frame_generation_is_missing() {
        let install = temp("missing");
        // A package like VODKA keeps the files at the root; none are there yet.
        let missing = missing_frame_gen_files(&install);
        assert_eq!(missing.len(), 7);
        assert!(missing.contains(&"dlss\\nvngx_dlssg.dll".to_string()));

        std::fs::create_dir_all(install.join("bin").join("dlss")).unwrap();
        std::fs::write(install.join("bin").join("dlss").join("nvngx_dlss.dll"), b"x").unwrap();
        std::fs::write(install.join("bin").join("dlss").join("nvngx_dlssg.dll"), b"x").unwrap();
        std::fs::create_dir_all(install.join("streamline")).unwrap();
        for name in ["sl.interposer.dll", "sl.common.dll", "sl.dlss_g.dll", "sl.reflex.dll", "nvngx_dlssg.dll"] {
            std::fs::write(install.join("streamline").join(name), b"x").unwrap();
        }
        assert!(missing_frame_gen_files(&install).is_empty());

        let _ = std::fs::remove_dir_all(&install);
    }

    #[test]
    fn files_land_in_the_folder_the_package_already_uses() {
        let install = temp("destination");
        // No folders yet: a flat package gets them at its root.
        assert_eq!(destination(&install, "dlss"), install.join("dlss"));

        std::fs::create_dir_all(install.join("bin")).unwrap();
        assert_eq!(destination(&install, "streamline"), install.join("bin").join("streamline"));

        std::fs::create_dir_all(install.join("dlss")).unwrap();
        assert_eq!(destination(&install, "dlss"), install.join("dlss"));

        let _ = std::fs::remove_dir_all(&install);
    }

    #[test]
    fn setup_hints_name_the_fork_not_the_update() {
        // A package that ships the script needs no hint.
        assert_eq!(setup_hint("larp-nvidia", true), "");
        // larp-more-better has frame generation built in; nothing to install.
        let more = setup_hint("larp-more-better", false);
        assert!(more.contains("built in"), "{more}");
        assert!(more.contains("MVFG"), "{more}");
        // VODKA fetches its own runtimes from its launcher.
        assert!(setup_hint("vodka", false).contains("Install runtimes"));
        // Only an old LarpCity package is out of date.
        assert!(setup_hint("larp-nvidia", false).contains("Update the runner"));
    }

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
