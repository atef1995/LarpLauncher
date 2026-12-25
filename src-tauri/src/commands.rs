use crate::catalog::{self, Kind, RunnerProfile};
use crate::config::{Config, RunnerRecord, SettingsPatch};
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
    /// "release", "overlay", "source", "custom" or "adopted" (used in place).
    pub source: String,
    /// The profile ships a runtime downloader script.
    pub runtimes: bool,
    /// Every file the profile says a launch needs is present.
    pub runtimes_ready: bool,
    /// Play opens the runner's own GUI launcher instead of starting it directly.
    pub own_launcher: bool,
    /// PortWatch VI build this runner is, when the site tracks it.
    pub benchmark: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub config: Config,
    pub runners: Vec<RunnerView>,
    pub paths: PathsView,
    /// The running version (Cargo.toml), so the UI never hardcodes it.
    pub app_version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub id: String,
    pub latest_tag: Option<String>,
    pub has_update: bool,
    pub error: Option<String>,
    /// The release's own "shader cache impact" note ("" when it has none).
    pub cache_note: String,
}

fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::ReleaseZip => "release_zip",
        Kind::ReleaseAsset => "release_asset",
        Kind::Source => "source",
    }
}

/// The version the install folder reports about itself, when it is newer than
/// the tag we recorded. A runner's own launcher (VODKA's) updates the files in
/// place and cannot touch our state.json, so the recorded tag goes stale and an
/// already-updated runner would look out of date forever.
fn on_disk_tag(state: &AppState, id: &str, record: &RunnerRecord) -> String {
    if record.installed_at.is_empty() {
        return record.tag.clone();
    }
    pick_tag(&record.tag, install::disk_version(&state.install_dir(id)))
}

/// Prefer the marker inside the folder when it is newer; never downgrade the
/// recorded tag, so a leftover file cannot make an install claim an older build.
fn pick_tag(recorded: &str, disk: Option<String>) -> String {
    match disk {
        Some(tag) if recorded.is_empty() || install::is_newer(&tag, recorded) => tag,
        _ => recorded.to_string(),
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
        tag: on_disk_tag(st, &p.id, &record),
        installed_at: record.installed_at,
        state: st.state_of(&p.id),
        error: st.error_of(&p.id),
        running: st.pid_of(&p.id).is_some(),
        busy: st.is_busy(&p.id),
        entry,
        exe_path: exe_path.to_string_lossy().to_string(),
        runtimes: !p.runtimes.script.is_empty(),
        runtimes_ready: p
            .runtimes
            .requires
            .iter()
            .all(|file| install_dir.join(file).is_file()),
        own_launcher: crate::process::own_launcher(p, &install_dir),
        benchmark: p.benchmark.clone(),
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
        app_version: crate::update::current().to_string(),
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

/// Turns the folder the user picked into this runner's install folder. Picking
/// the runner's own folder (`…\vodka`) installs in place there; otherwise a
/// subfolder named after the runner is created inside it.
fn resolve_install_dir(
    state: &AppState,
    id: &str,
    parent: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    let raw = parent.map(str::trim).filter(|value| !value.is_empty());
    let Some(raw) = raw else {
        return Ok(state.install_dir(id));
    };
    let picked = crate::util::clean_windows_path(&PathBuf::from(raw));
    std::fs::create_dir_all(&picked).map_err(|e| format!("create {}: {e}", picked.display()))?;

    let named_after_runner = picked
        .file_name()
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case(id))
        .unwrap_or(false);
    let dir = if named_after_runner {
        picked.clone()
    } else {
        picked.join(id)
    };

    // Never pour a release into a folder that already holds something else.
    let current = crate::util::clean_windows_path(Path::new(state.record(id).install_dir.trim()));
    let is_current = !state.record(id).install_dir.trim().is_empty() && current == dir;
    let occupied = std::fs::read_dir(&dir)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false);
    if occupied && !is_current {
        return Err(format!(
            "{} already exists and is not empty. Pick another folder, or reinstall that runner from its card.",
            dir.display()
        ));
    }

    let probe = picked.join(".larp-write-test");
    std::fs::write(&probe, b"ok")
        .map_err(|e| format!("{} is not writable: {e}", picked.display()))?;
    let _ = std::fs::remove_file(&probe);

    if let Ok(mut config) = state.config.lock() {
        config.install_parent = picked.to_string_lossy().to_string();
    }
    let _ = state.save_config();
    Ok(dir)
}

#[tauri::command]
pub async fn install_runner(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    force_full: Option<bool>,
    parent: Option<String>,
) -> Result<(), String> {
    let profile = find_profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before installing or updating.".to_string());
    }
    let install = resolve_install_dir(&state, &profile.id, parent.as_deref())?;
    let label = if profile.kind == Kind::Source { "building" } else { "installing" };
    let cancel = state.begin(&id, label)?;
    state.announce(&app, &id, label);
    state.launcher_log(&format!(
        "install start id={id} force_full={} target={}",
        force_full.unwrap_or(false),
        install.display()
    ));

    let result = install::run_install(
        &app,
        &state,
        &profile,
        &install,
        force_full.unwrap_or(false),
        cancel,
    )
    .await;
    match &result {
        Ok(()) => {
            state.finish(&app, &id, "idle", None);
            state.launcher_log(&format!("install ok id={id}"));
            crate::size_cache::invalidate_all();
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

/// Runs a shipped downloader and fills in Get-FileHash when the image lacks it.
const RUNTIMES_WRAPPER: &str = r#"param(
    [Parameter(Mandatory)][string]$Script,
    [Parameter(Mandatory)][string]$Destination,
    [Parameter(Mandatory)][string]$Components
)
# Some Windows images ship a trimmed PowerShell whose Utility/Security modules
# fail to autoload. The downloader only needs hashing and an Authenticode check,
# so provide both from .NET and never depend on the module cache.
function global:Get-FileHash {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][string]$LiteralPath,
        [ValidateSet('SHA256', 'SHA1', 'MD5')][string]$Algorithm = 'SHA256',
        [string]$Path
    )
    if (-not $LiteralPath) { $LiteralPath = $Path }
    $algo = [System.Security.Cryptography.HashAlgorithm]::Create($Algorithm)
    $stream = [System.IO.File]::OpenRead($LiteralPath)
    try { $bytes = $algo.ComputeHash($stream) } finally { $stream.Dispose(); $algo.Dispose() }
    [pscustomobject]@{
        Algorithm = $Algorithm
        Hash      = ([System.BitConverter]::ToString($bytes) -replace '-', '')
        Path      = $LiteralPath
    }
}
function global:Get-AuthenticodeSignature {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][string]$LiteralPath,
        [string]$Path
    )
    if (-not $LiteralPath) { $LiteralPath = $Path }
    try {
        $cert = [System.Security.Cryptography.X509Certificates.X509Certificate]::CreateFromSignedFile($LiteralPath)
        [pscustomobject]@{ Status = 'Valid'; SignerCertificate = $cert; Path = $LiteralPath }
    } catch {
        [pscustomobject]@{ Status = 'NotSigned'; SignerCertificate = $null; Path = $LiteralPath }
    }
}
& $Script -Destination $Destination -Components ($Components -split ',')
exit $LASTEXITCODE
"#;

#[tauri::command]
pub async fn install_runtimes(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    components: Option<String>,
) -> Result<(), String> {
    let profile = find_profile(&id)?;
    if profile.runtimes.script.is_empty() {
        return Err(format!("{} does not ship a runtime downloader.", profile.name));
    }
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before installing its runtimes.".to_string());
    }
    let install = state.install_dir(&id);
    let script = install.join(&profile.runtimes.script);
    if !script.is_file() {
        return Err(format!(
            "{} is missing from the install. Reinstall the runner first.",
            script.display()
        ));
    }
    let list = components
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| profile.runtimes.components.clone());

    let cancel = state.begin(&id, "runtimes")?;
    state.announce(&app, &id, "runtimes");
    state.launcher_log(&format!("runtimes start id={id} components={list}"));

    // A launcher started from a stripped environment (CI, a shell, a crash
    // recovery console) can have an empty PSModulePath, which hides built-in
    // cmdlets such as Get-FileHash from the downloader script.
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let module_path = std::env::var("PSModulePath")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| {
            format!(
                "{system_root}\\system32\\WindowsPowerShell\\v1.0\\Modules;{}\\WindowsPowerShell\\Modules",
                std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".to_string())
            )
        });
    let envs = vec![("PSModulePath".to_string(), module_path)];

    // Some Windows images ship a trimmed PowerShell without Get-FileHash, which
    // the downloader uses to verify every file. Run through a small wrapper that
    // defines the cmdlet when it is missing.
    let wrapper = state
        .logs_dir()
        .join(format!(".larp-runtimes-{id}.ps1"));
    std::fs::write(&wrapper, RUNTIMES_WRAPPER)
        .map_err(|e| format!("write {}: {e}", wrapper.display()))?;
    let argv = vec![
        "powershell".to_string(),
        "-NoProfile".to_string(),
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-File".to_string(),
        wrapper.to_string_lossy().to_string(),
        "-Script".to_string(),
        script.to_string_lossy().to_string(),
        "-Destination".to_string(),
        install.to_string_lossy().to_string(),
        "-Components".to_string(),
        list,
    ];
    let result = install::run_streaming(&app, &state, &id, &argv, &install, &cancel, &envs).await;
    let _ = std::fs::remove_file(&wrapper);
    match &result {
        Ok(()) => {
            state.finish(&app, &id, "idle", None);
            state.launcher_log(&format!("runtimes ok id={id}"));
        }
        Err(error) if error == "cancelled" => {
            state.finish(&app, &id, "idle", None);
            state.launcher_log(&format!("runtimes cancelled id={id}"));
        }
        Err(error) => {
            state.finish(&app, &id, "error", Some(error.clone()));
            state.launcher_log(&format!("runtimes failed id={id}: {error}"));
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
    if record.source != "adopted" {
        let dir = state.install_dir(&id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .map_err(|e| format!("could not remove {}: {e}", dir.display()))?;
        }
    }
    state.clear_record(&id)?;
    crate::size_cache::invalidate_all();
    state.finish(&app, &id, "idle", None);
    state.launcher_log(&format!(
        "uninstalled id={id}{}",
        if record.source == "adopted" {
            " (left adopted folder in place)".to_string()
        } else {
            String::new()
        }
    ));
    Ok(())
}

/// An adopted folder is updated too: it is the runner the launcher starts, and
/// an in-place overlay keeps the user's warm shader cache — the alternative
/// (a fresh managed install) makes them recompile everything.
fn update_available(latest: &str, installed: &str) -> bool {
    !installed.is_empty() && install::is_newer(latest, installed)
}

#[tauri::command]
pub async fn check_updates(state: State<'_, AppState>) -> Result<Vec<UpdateInfo>, String> {
    let mut out = Vec::new();
    for p in catalog::profiles() {
        let record = state.record(&p.id);
        let installed = on_disk_tag(&state, &p.id, &record);
        match install::latest_tag(&state, &p).await {
            Ok(Some((tag, cache_note))) => out.push(UpdateInfo {
                has_update: update_available(&tag, &installed),
                id: p.id,
                latest_tag: Some(tag),
                error: None,
                cache_note,
            }),
            Ok(None) => out.push(UpdateInfo {
                id: p.id,
                latest_tag: None,
                has_update: false,
                error: None,
                cache_note: String::new(),
            }),
            Err(e) => out.push(UpdateInfo {
                id: p.id,
                latest_tag: None,
                has_update: false,
                error: Some(e),
                cache_note: String::new(),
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

/// What Apply did: values it wrote, and values it left alone because the
/// runner has no file for them (options.ini is LarpCity-only; VODKA keeps its
/// stream budget in its own launcher).
#[derive(serde::Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppliedRecommendation {
    pub changes: Vec<String>,
    pub skipped: Vec<String>,
}

/// Which ini a recommendation key belongs in for this install: `options.ini`
/// when it already carries the key, else the title's `settings.ini` when it
/// does. Keys a runner does not expose return None and are reported as skipped.
/// `create` lets a key be added to options.ini — only for a value the fork
/// itself reads from there (`console`).
fn setting_target(
    key: &str,
    options: Option<&Path>,
    settings: Option<&Path>,
    create: bool,
) -> Option<PathBuf> {
    let carries = |path: &Path| {
        std::fs::read_to_string(path)
            .map(|text| {
                text.lines().any(|line| {
                    let line = line.trim();
                    !line.starts_with(';')
                        && !line.starts_with('#')
                        && line
                            .split_once('=')
                            .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(key))
                })
            })
            .unwrap_or(false)
    };
    if let Some(path) = options {
        if carries(path) || (create && key.eq_ignore_ascii_case("console")) {
            return Some(path.to_path_buf());
        }
    }
    settings
        .filter(|path| carries(path))
        .map(|path| path.to_path_buf())
}

fn write_recommendation(
    options: Option<&Path>,
    settings: Option<&Path>,
    rec: &crate::hardware::Recommendation,
) -> Result<AppliedRecommendation, String> {
    let mut applied = AppliedRecommendation::default();
    for setting in &rec.settings {
        let Some(path) = setting_target(&setting.key, options, settings, setting.key == "console")
        else {
            applied.skipped.push(format!(
                "{} = {} (this runner has no {} setting)",
                setting.key, setting.value, setting.key
            ));
            continue;
        };
        if write_ini_value(&path, &setting.key, &setting.value)? {
            applied
                .changes
                .push(format!("{} = {}", setting.key, setting.value));
        }
    }
    Ok(applied)
}

/// Applies every value the hardware recommendation names: keys land in
/// options.ini when the runner keeps them there, else in the title's
/// settings.ini, and anything the package does not expose is reported.
#[tauri::command]
pub async fn apply_recommendation(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<AppliedRecommendation, String> {
    find_profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before changing its settings.".to_string());
    }
    if state.is_busy(&id) {
        return Err("An install is still running.".to_string());
    }

    let install = state.install_dir(&id);
    let options = install.join("options.ini");
    let settings_ini = find_settings_ini(&install);
    if !options.is_file() && settings_ini.is_none() {
        return Err(
            "Neither options.ini nor settings.ini exists yet: install the runner, launch it once, then apply again."
                .to_string(),
        );
    }

    let hardware = crate::hardware::detect_cached(false);
    let rec = crate::hardware::recommend(&hardware);
    let applied = write_recommendation(
        options.as_path().is_file().then_some(options.as_path()),
        settings_ini.as_deref(),
        &rec,
    )?;

    let mut message = if applied.changes.is_empty() {
        "Settings already match the recommendation.".to_string()
    } else {
        format!("Applied: {}", applied.changes.join(", "))
    };
    if !applied.skipped.is_empty() {
        message.push_str(&format!(" · Left alone: {}", applied.skipped.join(", ")));
    }
    state.emit_log(&app, &id, &message, "launcher");
    state.launcher_log(&format!(
        "recommendation applied id={id} changes={:?} skipped={:?} settings_ini={}",
        applied.changes,
        applied.skipped,
        settings_ini
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "missing".to_string())
    ));
    Ok(applied)
}

#[tauri::command]
pub async fn portwatch_benchmarks(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> Result<crate::benchmark::BenchReport, String> {
    let hw = tokio::task::spawn_blocking(|| crate::hardware::detect_cached(false))
        .await
        .map_err(|e| e.to_string())?;
    let slug = crate::benchmark::gpu_slug(&hw.gpu, hw.vram_mb);
    Ok(crate::benchmark::report(&state, &hw.gpu, slug, force.unwrap_or(false)).await)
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
    crate::size_cache::invalidate_all();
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

/// Writes (or clears, when back at the default) the AppData pointer that tells
/// the next start where the data folder lives.
fn write_location(state: &AppState, target: &Path, is_default: bool) -> Result<(), String> {
    let path = state.location_path();
    if is_default {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| format!("clear {}: {e}", path.display()))?;
        }
        return Ok(());
    }
    let location = crate::state::Location {
        root: target.to_string_lossy().to_string(),
    };
    let json = serde_json::to_vec_pretty(&location).map_err(|e| e.to_string())?;
    crate::util::atomic_write(&path, &json).map_err(|e| format!("save {}: {e}", path.display()))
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
    let previous_data_root = from.clone();
    let previous_field = state
        .config
        .lock()
        .map(|config| config.data_root.clone())
        .unwrap_or_default();

    // Point the state at the new folder first: save_config, the records and the
    // logs all resolve through data_root().
    state.set_data_root(if is_default {
        state.root.clone()
    } else {
        to_canon.clone()
    });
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

    let persisted = state.save_config().and_then(|_| write_location(&state, &to_canon, is_default));
    if let Err(error) = persisted {
        // Keep config and disk in agreement: restore the pointer, the config
        // field and every file the move took.
        if let Ok(mut config) = state.config.lock() {
            config.data_root = previous_field;
        }
        state.set_data_root(previous_data_root.clone());
        let back_from = to_canon.clone();
        let back_to = from.clone();
        let _ = tokio::task::spawn_blocking(move || {
            crate::storage::move_data(&back_from, &back_to, &mut |_, _| {})
        })
        .await;
        let _ = write_location(&state, &previous_data_root, previous_data_root == state.root);
        let _ = state.save_config();
        return Err(format!(
            "Could not save the new location ({error}). Everything was moved back."
        ));
    }

    state.launcher_log(&format!(
        "data folder moved {} -> {} ({moved} bytes)",
        from.display(),
        to_canon.display()
    ));
    crate::size_cache::invalidate_all();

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_written_where_the_runner_keeps_it() {
        let root = std::env::temp_dir().join(format!("ll-placement-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data").join("7952987A")).unwrap();
        let options = root.join("options.ini");
        let settings = root.join("data").join("7952987A").join("settings.ini");
        // LarpCity/lmb layout: frame_rate in options.ini, upscaler in settings.ini.
        std::fs::write(&options, "frame_rate = menu\r\nstream_budget = default\r\n").unwrap();
        // VODKA's settings.ini carries frame_rate as well.
        std::fs::write(
            &settings,
            "frame_rate = 30\r\nupscaler = default\r\nframe_generator = default\r\n",
        )
        .unwrap();

        assert_eq!(
            setting_target("frame_rate", Some(&options), Some(&settings), false),
            Some(options.clone())
        );
        assert_eq!(
            setting_target("upscaler", Some(&options), Some(&settings), false),
            Some(settings.clone())
        );
        // VODKA layout: no options.ini, frame_rate lives in settings.ini.
        assert_eq!(
            setting_target("frame_rate", None, Some(&settings), false),
            Some(settings.clone())
        );
        // A key no file carries is skipped, not written into a guessed file.
        assert_eq!(
            setting_target("stream_budget", None, Some(&settings), false),
            None
        );
        // `console` is created on request (only profiles that read it pass create=true).
        assert_eq!(
            setting_target("console", Some(&options), Some(&settings), true),
            Some(options.clone())
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn adopted_installs_report_updates_in_place() {
        // An adopted folder is the runner the launcher starts, so it hears about
        // updates; the overlay keeps its warm shader cache.
        assert!(update_available("v1.4.0", "v1.3.0"));
        assert!(!update_available("v1.4.0", ""));
        assert!(!update_available("v1.3.0", "v1.3.0"));
    }

    #[test]
    fn a_runner_that_updated_itself_is_not_out_of_date() {
        // VODKA's own launcher refreshed the folder to 0.7.2 while state.json
        // still says v0.6.3; the newest release is that same 0.7.2.
        let tag = pick_tag("v0.6.3", Some("v0.7.2".to_string()));
        assert_eq!(tag, "v0.7.2");
        assert!(!update_available("v0.7.2", &tag));
        // The same folder still hears about a genuinely newer release.
        assert!(update_available("v0.7.3", &tag));
        // A stale marker left in the folder must not downgrade the record.
        assert_eq!(pick_tag("v0.7.2", Some("v0.6.3".to_string())), "v0.7.2");
        assert_eq!(pick_tag("v0.7.2", None), "v0.7.2");
        // No marker at all keeps the recorded tag.
        assert_eq!(pick_tag("", None), "");
    }

    #[test]
    fn a_runner_without_options_ini_still_gets_its_settings_ini_values() {
        // VODKA installs have no options.ini at the runner root; its stream
        // budget lives in VODKA's own launcher, so Apply must still write the
        // settings.ini keys and report what it left alone.
        let root = std::env::temp_dir().join(format!("ll-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let settings = root.join("settings.ini");
        std::fs::write(&settings, "upscaler = dlss\ntexture_detail = default\n").unwrap();

        let hardware = crate::hardware::HardwareInfo {
            gpu: "NVIDIA GeForce RTX 3070".into(),
            gpu_vendor: "nvidia".into(),
            vram_mb: 8_000,
            ram_gb: 32,
            cores: 8,
            os_build: 22631,
            ..Default::default()
        };
        let rec = crate::hardware::recommend(&hardware);
        let applied = write_recommendation(None, Some(&settings), &rec).unwrap();

        assert!(applied
            .changes
            .iter()
            .any(|change| change == "texture_detail = 1 level down"));
        // Already dlss: unchanged values stay out of the change list.
        assert!(!applied.changes.iter().any(|change| change.starts_with("upscaler")));
        assert!(applied
            .skipped
            .iter()
            .any(|entry| entry.contains("stream_budget") && entry.contains("no stream_budget")));
        assert!(applied
            .skipped
            .iter()
            .any(|entry| entry.contains("frame_rate")));

        let text = std::fs::read_to_string(&settings).unwrap();
        assert!(text.contains("texture_detail = 1 level down"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
