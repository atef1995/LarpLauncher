use crate::catalog::{self, Kind, RunnerProfile};
use crate::config::{Config, SettingsPatch};
use crate::install;
use crate::process;
use crate::state::AppState;
use crate::util;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, State};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathsView {
    pub root: String,
    /// Where runners/ and downloads/ actually live (may be a custom folder).
    pub data_root: String,
    pub runners: String,
    pub logs: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerView {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub repo: String,
    pub kind: String,
    pub accent: String,
    pub note: String,
    pub size_hint: String,
    pub installed: bool,
    pub tag: String,
    pub installed_at: String,
    pub state: String,
    pub error: Option<String>,
    pub running: bool,
    pub busy: bool,
    pub entry: String,
    pub exe_path: String,
    pub install_dir: String,
    /// "release", "overlay", "source" or "adopted" (used in place, files not owned).
    pub source: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub config: Config,
    pub runners: Vec<RunnerView>,
    pub paths: PathsView,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub id: String,
    pub latest_tag: Option<String>,
    pub has_update: bool,
    pub error: Option<String>,
}

fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::ReleaseZip => "release_zip",
        Kind::ReleaseAsset => "release_asset",
        Kind::Source => "source",
    }
}

fn view(st: &AppState, p: &RunnerProfile) -> RunnerView {
    let record = st.record(&p.id);
    let install_dir = st.install_dir(&p.id);
    let entry = p.launch.exe.clone();
    let exe_path = if entry.is_empty() {
        install_dir.clone()
    } else {
        install_dir.join(&entry)
    };
    let installed = !entry.is_empty() && exe_path.exists();
    RunnerView {
        id: p.id.clone(),
        name: p.name.clone(),
        tagline: p.tagline.clone(),
        repo: p.repo.clone(),
        kind: kind_name(&p.kind).to_string(),
        accent: p.accent.clone(),
        note: p.note.clone(),
        size_hint: p.size_hint.clone(),
        installed,
        source: record.source.clone(),
        install_dir: install_dir.to_string_lossy().to_string(),
        tag: record.tag,
        installed_at: record.installed_at,
        state: st.state_of(&p.id),
        error: st.error_of(&p.id),
        running: st.pid_of(&p.id).is_some(),
        busy: st.is_busy(&p.id),
        entry,
        exe_path: exe_path.to_string_lossy().to_string(),
    }
}

fn find_profile(id: &str) -> Result<RunnerProfile, String> {
    catalog::profiles()
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("Unknown runner: {id}"))
}

#[tauri::command]
pub async fn bootstrap(state: State<'_, AppState>) -> Result<Bootstrap, String> {
    let config = state.config_snapshot();
    let runners = catalog::profiles().iter().map(|p| view(&state, p)).collect();
    let paths = PathsView {
        root: state.root.to_string_lossy().to_string(),
        data_root: state.data_root().to_string_lossy().to_string(),
        runners: state.runners_dir().to_string_lossy().to_string(),
        logs: state.logs_dir().to_string_lossy().to_string(),
    };
    Ok(Bootstrap {
        config,
        runners,
        paths,
    })
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppState>,
    patch: SettingsPatch,
) -> Result<Config, String> {
    {
        let mut cfg = state.config.lock().map_err(|_| "config lock poisoned".to_string())?;
        cfg.apply(patch);
    }
    state.save_config()?;
    Ok(state.config_snapshot())
}

#[tauri::command]
pub async fn pick_executable() -> Result<Option<String>, String> {
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .add_filter("Executable", &["exe"])
            .set_title("Select the game executable")
            .pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(picked.map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn pick_folder() -> Result<Option<String>, String> {
    let picked = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("Select the game folder")
            .pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(picked.map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn install_runner(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    force_full: Option<bool>,
) -> Result<(), String> {
    let profile = find_profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before installing or updating.".to_string());
    }
    let label = if profile.kind == Kind::Source { "building" } else { "installing" };
    let cancel = state.begin(&id, label)?;
    state.announce(&app, &id, label);
    state.launcher_log(&format!(
        "install start id={id} force_full={}",
        force_full.unwrap_or(false)
    ));

    let result = install::run_install(&app, &state, &profile, force_full.unwrap_or(false), cancel).await;
    match &result {
        Ok(()) => {
            state.finish(&app, &id, "idle", None);
            state.launcher_log(&format!("install ok id={id}"));
        }
        Err(e) if e == "cancelled" => {
            state.finish(&app, &id, "idle", None);
            state.launcher_log(&format!("install cancelled id={id}"));
        }
        Err(e) => {
            state.finish(&app, &id, "error", Some(e.clone()));
            state.launcher_log(&format!("install failed id={id}: {e}"));
        }
    }
    result
}

#[tauri::command]
pub async fn cancel_install(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let map = state.runtime.lock().map_err(|_| "runtime lock poisoned".to_string())?;
    if let Some(token) = map.get(&id).and_then(|r| r.cancel.clone()) {
        token.cancel();
        Ok(())
    } else {
        Err("Nothing to cancel.".to_string())
    }
}

#[tauri::command]
pub async fn launch_runner(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<u32, String> {
    let profile = find_profile(&id)?;
    let cfg = state.config_snapshot();
    process::launch(&app, &state, &profile, &cfg).await
}

#[tauri::command]
pub async fn stop_runner(state: State<'_, AppState>, id: String) -> Result<(), String> {
    process::stop(&state, &id)
}

#[tauri::command]
pub async fn uninstall_runner(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    find_profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before removing it.".to_string());
    }
    if state.is_busy(&id) {
        return Err("An install is still running.".to_string());
    }
    let record = state.record(&id);
    if record.install_dir.trim().is_empty() {
        let dir = state.install_dir(&id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .map_err(|e| format!("could not remove {}: {e}", dir.display()))?;
        }
    }
    state.clear_record(&id)?;
    state.finish(&app, &id, "idle", None);
    state.launcher_log(&format!(
        "uninstalled id={id}{}",
        if record.install_dir.trim().is_empty() {
            String::new()
        } else {
            " (left adopted folder in place)".to_string()
        }
    ));
    Ok(())
}

#[tauri::command]
pub async fn check_updates(state: State<'_, AppState>) -> Result<Vec<UpdateInfo>, String> {
    let mut out = Vec::new();
    for p in catalog::profiles() {
        let installed = state.record(&p.id).tag;
        match install::latest_tag(&state.client, &p).await {
            Ok(Some(tag)) => out.push(UpdateInfo {
                // Only an installed runner can be "out of date".
                has_update: !installed.is_empty() && install::is_newer(&tag, &installed),
                id: p.id,
                latest_tag: Some(tag),
                error: None,
            }),
            Ok(None) => out.push(UpdateInfo {
                id: p.id,
                latest_tag: None,
                has_update: false,
                error: None,
            }),
            Err(e) => out.push(UpdateInfo {
                id: p.id,
                latest_tag: None,
                has_update: false,
                error: Some(e),
            }),
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn open_folder(
    state: State<'_, AppState>,
    id: Option<String>,
    which: String,
) -> Result<(), String> {
    let cfg = state.config_snapshot();
    let path: PathBuf = match which.as_str() {
        "game" => PathBuf::from(cfg.game_dir),
        "logs" => state.logs_dir(),
        "root" => state.root.clone(),
        "downloads" => state.downloads_dir(),
        "runners" => state.runners_dir(),
        _ => {
            let id = id.ok_or("A runner id is required for that folder.")?;
            state.install_dir(&id)
        }
    };
    if !path.exists() {
        return Err(format!("That folder does not exist yet: {}", path.display()));
    }
    std::process::Command::new("explorer")
        .arg(&path)
        .spawn()
        .map_err(|e| format!("could not open {}: {e}", path.display()))?;
    Ok(())
}

#[tauri::command]
pub async fn read_logs(state: State<'_, AppState>, id: String) -> Result<Vec<String>, String> {
    let path = state.runner_log_path(&id);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(Vec::new());
    };
    let mut lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(400);
    lines = lines.split_off(start);
    Ok(lines.into_iter().map(|l| util::strip_ansi(l)).collect())
}

#[tauri::command]
pub async fn runner_disk(state: State<'_, AppState>, id: String) -> Result<u64, String> {
    let dir = state.install_dir(&id);
    tokio::task::spawn_blocking(move || util::dir_size(&dir))
        .await
        .map_err(|e| e.to_string())
}

/// The title/layer settings live at `data/<title-id>/settings.ini`. Pick the newest one.
fn find_settings_ini(install: &Path) -> Option<PathBuf> {
    let data = install.join("data");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(&data).ok()?.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let ini = path.join("settings.ini");
        let Ok(meta) = std::fs::metadata(&ini) else { continue };
        if !ini.is_file() {
            continue;
        }
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        let newer = best.as_ref().map(|(stamp, _)| modified > *stamp).unwrap_or(true);
        if newer {
            best = Some((modified, ini));
        }
    }
    best.map(|(_, path)| path)
}

fn write_ini_value(path: &Path, key: &str, value: &str) -> Result<bool, String> {
    let content = std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let (next, _) = util::set_ini_value(&content, key, value);
    if next == content {
        return Ok(false);
    }
    util::atomic_write(path, next.as_bytes()).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(true)
}

/// Applies every value the hardware recommendation names: options.ini
/// (frame_rate, stream_budget) and the title's settings.ini
/// (texture_detail, upscaler, nvapi_cvv, keep_graphics_pipelines).
#[tauri::command]
pub async fn apply_recommendation(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<String>, String> {
    find_profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before changing its settings.".to_string());
    }
    if state.is_busy(&id) {
        return Err("An install is still running.".to_string());
    }

    let install = state.install_dir(&id);
    let options = install.join("options.ini");
    if !options.is_file() {
        return Err("options.ini is missing: install the runner first, then apply again.".to_string());
    }
    let settings_ini = find_settings_ini(&install);

    let hardware = crate::hardware::detect_cached(false);
    let rec = crate::hardware::recommend(&hardware);

    let mut changes = Vec::new();
    let mut missing_settings = false;
    for setting in &rec.settings {
        let path = if setting.file == "options.ini" {
            &options
        } else {
            match settings_ini.as_ref() {
                Some(path) => path,
                None => {
                    missing_settings = true;
                    continue;
                }
            }
        };
        if write_ini_value(path, &setting.key, &setting.value)? {
            changes.push(format!("{} = {}", setting.key, setting.value));
        }
    }

    let mut message = if changes.is_empty() {
        "Settings already match the recommendation.".to_string()
    } else {
        format!("Applied: {}", changes.join(", "))
    };
    if missing_settings {
        message.push_str(" · settings.ini not found yet: launch the game once, then apply again for the layer settings.");
    }
    state.emit_log(&app, &id, &message, "launcher");
    state.launcher_log(&format!(
        "recommendation applied id={id} changes={changes:?} settings_ini={}",
        settings_ini
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "missing".to_string())
    ));
    Ok(changes)
}

#[tauri::command]
pub async fn hardware_info(force: Option<bool>) -> Result<crate::hardware::HardwareReply, String> {
    tokio::task::spawn_blocking(move || {
        let hw = crate::hardware::detect_cached(force.unwrap_or(false));
        let recommendation = crate::hardware::recommend(&hw);
        crate::hardware::HardwareReply {
            hardware: hw,
            recommendation,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn clear_cache(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<u64, String> {
    find_profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before clearing its cache.".to_string());
    }
    if state.is_busy(&id) {
        return Err("An install is still running.".to_string());
    }
    let dir = state.install_dir(&id).join("cache");
    let freed = tokio::task::spawn_blocking(move || {
        let size = util::dir_size(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        size
    })
    .await
    .map_err(|e| e.to_string())?;
    state.emit_log(
        &app,
        &id,
        &format!("Cleared the shader cache ({} freed).", util::fmt_bytes(freed)),
        "launcher",
    );
    state.launcher_log(&format!("cache cleared id={id} freed={freed}"));
    Ok(freed)
}

fn any_runner_active(state: &AppState) -> Option<String> {
    let map = state.runtime.lock().ok()?;
    map.iter()
        .find(|(_, runtime)| runtime.pid.is_some() || runtime.busy)
        .map(|(id, _)| id.clone())
}

/// Canonical Windows paths come back as `\\?\C:\...`; strip the extended
/// prefix so DriveInfo and the UI show a normal path.
fn clean_path(path: &std::path::Path) -> PathBuf {
    crate::util::clean_windows_path(path)
}

#[tauri::command]
pub async fn disk_info(
    state: State<'_, AppState>,
    path: String,
) -> Result<crate::storage::DiskInfo, String> {
    let target = PathBuf::from(path);
    let size = crate::storage::data_size(&state.data_root());
    tokio::task::spawn_blocking(move || crate::storage::disk_info(&target, size))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn move_data_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    target: String,
) -> Result<crate::storage::MoveReport, String> {
    if let Some(id) = any_runner_active(&state) {
        return Err(format!(
            "{id} is running or installing. Stop it before moving the data folder."
        ));
    }

    let from = state.data_root();
    let to = PathBuf::from(target.trim());
    if to.as_os_str().is_empty() {
        return Err("Pick a folder first.".to_string());
    }
    if !to.is_dir() {
        return Err(format!("That folder does not exist: {}", to.display()));
    }

    let from_canon = clean_path(&from.canonicalize().unwrap_or_else(|_| from.clone()));
    let to_canon = clean_path(
        &to.canonicalize()
            .map_err(|e| format!("could not read {}: {e}", to.display()))?,
    );

    if from_canon == to_canon {
        return Ok(crate::storage::MoveReport {
            from: from.to_string_lossy().to_string(),
            to: to_canon.to_string_lossy().to_string(),
            moved_bytes: 0,
            free_bytes: 0,
        });
    }
    if to_canon.starts_with(&from_canon) || from_canon.starts_with(&to_canon) {
        return Err("Pick a folder outside the current data folder.".to_string());
    }

    let size = crate::storage::data_size(&from);
    let probe_target = to_canon.clone();
    let probe = tokio::task::spawn_blocking(move || crate::storage::disk_info(&probe_target, size))
        .await
        .map_err(|e| e.to_string())?;

    if !probe.writable {
        return Err("That folder is not writable. Pick another one or run as administrator.".to_string());
    }
    if size > 0 && probe.free_bytes > 0 && !probe.enough_space {
        return Err(format!(
            "Not enough free space there: {} is needed to move {} safely.",
            crate::util::fmt_bytes(size + crate::storage::HEADROOM_BYTES),
            crate::util::fmt_bytes(size)
        ));
    }

    let app_for_move = app.clone();
    let from_for_move = from.clone();
    let to_for_move = to_canon.clone();
    let moved = tokio::task::spawn_blocking(move || {
        let mut last = std::time::Instant::now();
        crate::storage::move_data(&from_for_move, &to_for_move, &mut |done, total| {
            if last.elapsed() > std::time::Duration::from_millis(120) || done == total {
                let _ = app_for_move.emit(
                    "move-progress",
                    crate::storage::MoveProgress { done, total },
                );
                last = std::time::Instant::now();
            }
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    let is_default = to_canon
        == clean_path(
            &state
                .root
                .canonicalize()
                .unwrap_or_else(|_| state.root.clone()),
        );
    {
        let mut config = state
            .config
            .lock()
            .map_err(|_| "config lock poisoned".to_string())?;
        config.data_root = if is_default {
            String::new()
        } else {
            to_canon.to_string_lossy().to_string()
        };
    }

    if let Err(error) = state.save_config() {
        // Keep config and disk in agreement: put the data back.
        let back_from = to_canon.clone();
        let back_to = from.clone();
        let _ = tokio::task::spawn_blocking(move || {
            crate::storage::move_data(&back_from, &back_to, &mut |_, _| {})
        })
        .await;
        return Err(format!(
            "Could not save the new location ({error}). The data was moved back."
        ));
    }

    state.set_data_root(if is_default {
        state.root.clone()
    } else {
        to_canon.clone()
    });
    state.launcher_log(&format!(
        "data folder moved {} -> {} ({moved} bytes)",
        from.display(),
        to_canon.display()
    ));

    let free_target = to_canon.clone();
    let free = tokio::task::spawn_blocking(move || crate::storage::disk_info(&free_target, 0).free_bytes)
        .await
        .unwrap_or(0);

    Ok(crate::storage::MoveReport {
        from: from.to_string_lossy().to_string(),
        to: to_canon.to_string_lossy().to_string(),
        moved_bytes: moved,
        free_bytes: free,
    })
}
