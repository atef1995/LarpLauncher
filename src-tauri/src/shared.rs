use crate::catalog;
use crate::state::AppState;
use serde::Serialize;
use tauri::{Manager, State};
use std::path::{Path, PathBuf};

/// Saves and the shader cache the LarpCity family uses, keyed by the Xbox
/// title id. Every fork stores them under `data\7952987A\`.
const TITLE_ID: &str = "7952987A";

/// Runners that write the same 7952987A store once it is shared.
pub const FAMILY: [&str; 3] = ["larp-nvidia", "larp-amd", "vodka"];

/// Auto snapshots kept before each launch while sharing is on.
const AUTO_BACKUPS: usize = 5;

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SharedStatus {
    /// A LarpCity install and a VODKA install are both present.
    pub available: bool,
    /// VODKA's data/cache folders already resolve to LarpCity's.
    pub linked: bool,
    /// LarpCity folder both runners would use.
    pub canonical: String,
    /// What blocks linking, or what the link does.
    pub detail: String,
    /// Backup taken by the last link, for the UI to mention.
    pub backup: String,
}

fn clean(path: &Path) -> PathBuf {
    crate::util::clean_windows_path(path)
}

fn same(a: &Path, b: &Path) -> bool {
    std::fs::canonicalize(a)
        .ok()
        .zip(std::fs::canonicalize(b).ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false)
}

fn installed_dir(state: &AppState, ids: &[&str]) -> Option<PathBuf> {
    for id in ids {
        let record = state.record(id);
        if record.source == "adopted" || !record.install_dir.trim().is_empty() {
            let dir = clean(Path::new(record.install_dir.trim()));
            if dir.is_dir() {
                return Some(dir);
            }
        }
        let dir = state.install_dir(id);
        if dir.join("series-x.cmd").is_file() || dir.join("series-s.cmd").is_file() {
            return Some(dir);
        }
    }
    None
}

fn larp_dir(state: &AppState) -> Option<PathBuf> {
    installed_dir(state, &["larp-nvidia", "larp-amd"])
}

fn windows_larp() -> Option<PathBuf> {
    // An isolated run (LARP_HOME, used by the E2E suite) must not touch the
    // machine-wide %LOCALAPPDATA%\larp that real forks read.
    if let Some(home) = std::env::var_os("LARP_HOME") {
        return Some(PathBuf::from(home).join("larp"));
    }
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("larp"))
}

fn vodka_dir(state: &AppState) -> Option<PathBuf> {
    let profiles = catalog::profiles();
    if !profiles.iter().any(|p| p.id == "vodka") {
        return None;
    }
    let record = state.record("vodka");
    let dir = if record.install_dir.trim().is_empty() {
        state.install_dir("vodka")
    } else {
        clean(Path::new(record.install_dir.trim()))
    };
    dir.join("vodka.exe").is_file().then_some(dir)
}

fn is_junction_to(link: &Path, target: &Path) -> bool {
    link.exists() && same(link, target)
}

pub fn status(state: &AppState) -> SharedStatus {
    let Some(canonical) = larp_dir(state) else {
        return SharedStatus {
            available: false,
            detail: "Install LarpCity first — its folder holds the saves.".to_string(),
            ..Default::default()
        };
    };
    let Some(vodka) = vodka_dir(state) else {
        return SharedStatus {
            available: false,
            canonical: canonical.to_string_lossy().to_string(),
            detail: "Install VODKA first.".to_string(),
            ..Default::default()
        };
    };
    let global_linked = windows_larp()
        .map(|root| {
            is_junction_to(&root.join("cache"), &canonical.join("cache"))
                && is_junction_to(
                    &root.join("data").join(TITLE_ID),
                    &canonical.join("data").join(TITLE_ID),
                )
        })
        .unwrap_or(true);
    let linked = is_junction_to(&vodka.join("data").join(TITLE_ID), &canonical.join("data").join(TITLE_ID))
        && is_junction_to(&vodka.join("cache"), &canonical.join("cache"))
        && global_linked;
    SharedStatus {
        available: true,
        linked,
        canonical: canonical.to_string_lossy().to_string(),
        detail: if linked {
            format!(
                "VODKA — including its own launcher — reads and writes LarpCity's saves ({TITLE_ID}) and shader cache; per-fork settings stay local."
            )
        } else {
            "Link VODKA's data and cache folders to LarpCity's so both runners share saves and shader cache.".to_string()
        },
        backup: String::new(),
    }
}

pub fn linked(state: &AppState) -> bool {
    status(state).linked
}

fn canonical_saves(state: &AppState) -> Option<PathBuf> {
    larp_dir(state).map(|dir| dir.join("data").join(TITLE_ID))
}

/// True when the title or one of the runners is already running outside this
/// launcher, which must not overlap a save-writing launch.
pub fn running_image() -> Option<String> {
    // Tests run on developer machines that may have a real game open; the
    // isolated LARP_HOME means those processes share nothing with the test.
    if std::env::var_os("LARP_E2E").is_some() {
        return None;
    }
    let mut command = std::process::Command::new("tasklist");
    command.args(["/NH", "/FO", "CSV"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
    ["vodka.exe", "larp.exe", "game_scarlett_master.exe"]
        .into_iter()
        .find(|name| text.contains(&format!("\"{name}\"")))
        .map(str::to_string)
}

/// Copies the live save store aside before a launch. LarpCity's and VODKA's
/// writes go to the same files now, so a corrupted session can always be rolled
/// back to the state it had before it started.
pub fn backup_saves(state: &AppState) -> Result<PathBuf, String> {
    let saves = canonical_saves(state).ok_or("LarpCity is not installed.")?;
    if !saves.is_dir() {
        return Err("there are no saves yet".to_string());
    }
    let root = state.data_root().join("backups");
    std::fs::create_dir_all(&root).map_err(|e| format!("create {}: {e}", root.display()))?;
    let dest = root.join(format!("auto-saves-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    copy_all(&saves, &dest)?;
    prune_auto(&root, AUTO_BACKUPS);
    Ok(dest)
}

fn prune_auto(root: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut snapshots: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().starts_with("auto-saves-"))
                .unwrap_or(false)
        })
        .collect();
    snapshots.sort();
    if snapshots.len() <= keep {
        return;
    }
    for old in &snapshots[..snapshots.len() - keep] {
        let _ = std::fs::remove_dir_all(old);
    }
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn copy_missing(from: &Path, to: &Path) -> Result<u64, String> {
    fn walk(from: &Path, to: &Path, copied: &mut u64) -> Result<(), String> {
        std::fs::create_dir_all(to).map_err(|e| format!("create {}: {e}", to.display()))?;
        for entry in std::fs::read_dir(from).map_err(|e| format!("read {}: {e}", from.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let target = to.join(entry.file_name());
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                walk(&entry.path(), &target, copied)?;
            } else if kind.is_file() && !target.exists() {
                std::fs::copy(entry.path(), &target)
                    .map_err(|e| format!("copy {}: {e}", entry.path().display()))?;
                *copied += 1;
            }
        }
        Ok(())
    }
    let mut copied = 0;
    walk(from, to, &mut copied)?;
    Ok(copied)
}

fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("create {}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("read {}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            copy_all(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("copy {}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

pub(crate) fn remove_link(path: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_dir(path)
    }
    .map_err(|e| format!("remove {}: {e}", path.display()))
}

pub(crate) fn junction(link: &Path, target: &Path) -> Result<(), String> {
    if link.exists() {
        if same(link, target) {
            return Ok(());
        }
        return Err(format!(
            "{} already exists and is not a link to {}. Move it away first.",
            link.display(),
            target.display()
        ));
    }
    std::fs::create_dir_all(target).map_err(|e| format!("create {}: {e}", target.display()))?;
    let mut command = std::process::Command::new("cmd");
    command
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().map_err(|e| format!("mklink: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "could not link {} to {}: {}",
            link.display(),
            target.display(),
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(())
}

/// Points VODKA's `data` and `cache` at LarpCity's, after copying everything it
/// currently has into a timestamped backup under the launcher's data folder.
/// Nothing is deleted: existing LarpCity saves win, VODKA-only saves are merged
/// in, and the backup keeps the pre-merge state.
pub fn enable(state: &AppState) -> Result<SharedStatus, String> {
    let Some(canonical) = larp_dir(state) else {
        return Err("Install LarpCity first — its folder holds the saves.".to_string());
    };
    let Some(vodka) = vodka_dir(state) else {
        return Err("Install VODKA first.".to_string());
    };
    if let Some(image) = running_image() {
        return Err(format!(
            "Close {image} first — linking moves the save file it is using."
        ));
    }
    for id in FAMILY {
        if state.pid_of(id).is_some() {
            return Err("Stop both runners before linking their folders.".to_string());
        }
    }

    let canonical_data = canonical.join("data");
    let canonical_saves = canonical_data.join(TITLE_ID);
    let canonical_cache = canonical.join("cache");
    std::fs::create_dir_all(&canonical_saves).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&canonical_cache).map_err(|e| e.to_string())?;

    // Saves VODKA has right now, including the ones it wrote to the shared
    // Windows location while it ran unlinked.
    let mut sources: Vec<(PathBuf, PathBuf)> = Vec::new();
    let vodka_saves = vodka.join("data").join(TITLE_ID);
    if vodka_saves.is_dir() && !is_junction_to(&vodka_saves, &canonical_saves) {
        sources.push((vodka_saves.clone(), PathBuf::from("vodka-data")));
    }
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        let shared = PathBuf::from(local_app)
            .join("larp")
            .join("data")
            .join(TITLE_ID);
        if shared.is_dir() {
            sources.push((shared, PathBuf::from("windows-larp-data")));
        }
    }

    let backup_root = state
        .data_root()
        .join("backups")
        .join(format!("shared-saves-{}", stamp()));
    for (path, name) in &sources {
        let target = backup_root.join(name);
        copy_all(path, &target)?;
    }

    // Merge saves (never overwrite LarpCity's).
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        let shared = PathBuf::from(local_app).join("larp").join("data");
        if shared.is_dir() {
            merge_saves(&shared, &canonical_data)?;
        }
    }
    merge_saves(&vodka.join("data"), &canonical_data)?;

    // Junction only the saves folder, so each fork keeps its own settings.ini,
    // crash logs and menu_style.ini. The cache is shared as a whole; entries are
    // build-scoped and rebuild on demand, so nothing is copied.
    if vodka_saves.exists() && !is_junction_to(&vodka_saves, &canonical_saves) {
        remove_link(&vodka_saves)?;
    }
    std::fs::create_dir_all(vodka.join("data")).map_err(|e| e.to_string())?;
    junction(&vodka_saves, &canonical_saves)?;
    let vodka_cache = vodka.join("cache");
    if vodka_cache.exists() && !is_junction_to(&vodka_cache, &canonical_cache) {
        remove_link(&vodka_cache)?;
    }
    junction(&vodka_cache, &canonical_cache)?;

    // VODKA's own launcher (and every other fork started outside this app)
    // defaults to %LOCALAPPDATA%\larp, so redirect that root too.
    if let Some(root) = windows_larp() {
        let global_cache = root.join("cache");
        if global_cache.is_dir() && !is_junction_to(&global_cache, &canonical_cache) {
            copy_missing(&global_cache, &canonical_cache)?;
            remove_link(&global_cache)?;
        }
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        junction(&global_cache, &canonical_cache)?;

        let global_data = root.join("data");
        let global_saves = global_data.join(TITLE_ID);
        if global_saves.is_dir() && !is_junction_to(&global_saves, &canonical_saves) {
            merge_saves(&global_data, &canonical_data)?;
            remove_link(&global_saves)?;
        }
        std::fs::create_dir_all(&global_data).map_err(|e| e.to_string())?;
        junction(&global_saves, &canonical_saves)?;
    }

    let mut report = status(state);
    report.backup = backup_root.to_string_lossy().to_string();
    Ok(report)
}

fn merge_saves(from: &Path, canonical_data: &Path) -> Result<u64, String> {
    let source = from.join(TITLE_ID);
    if !source.is_dir() {
        return Ok(0);
    }
    copy_missing(&source, &canonical_data.join(TITLE_ID))
}

#[tauri::command]
pub fn shared_saves(state: State<'_, AppState>) -> SharedStatus {
    status(&state)
}

#[tauri::command]
pub fn enable_shared_saves(state: State<'_, AppState>) -> Result<SharedStatus, String> {
    let report = enable(&state)?;
    state.launcher_log(&format!(
        "shared saves enabled canonical={} backup={}",
        report.canonical, report.backup
    ));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-shared-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn prune_keeps_only_the_newest_snapshots() {
        let root = temp("prune");
        for stamp in ["20260101-000000", "20260102-000000", "20260103-000000", "20260104-000000"] {
            std::fs::create_dir_all(root.join(format!("auto-saves-{stamp}"))).unwrap();
        }
        std::fs::create_dir_all(root.join("shared-saves-keep")).unwrap();

        prune_auto(&root, 2);

        assert!(!root.join("auto-saves-20260101-000000").exists());
        assert!(!root.join("auto-saves-20260102-000000").exists());
        assert!(root.join("auto-saves-20260103-000000").exists());
        assert!(root.join("auto-saves-20260104-000000").exists());
        // Unrelated backups (the link-time ones) are never pruned.
        assert!(root.join("shared-saves-keep").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn merge_keeps_existing_saves_and_adds_missing_ones() {
        let root = temp("merge");
        let canonical = root.join("canonical");
        std::fs::create_dir_all(canonical.join(TITLE_ID).join("saves")).unwrap();
        std::fs::write(canonical.join(TITLE_ID).join("saves").join("slot0"), b"larpcity").unwrap();

        let vodka = root.join("vodka");
        std::fs::create_dir_all(vodka.join(TITLE_ID).join("saves")).unwrap();
        std::fs::write(vodka.join(TITLE_ID).join("saves").join("slot1"), b"vodka").unwrap();
        std::fs::write(vodka.join(TITLE_ID).join("saves").join("slot0"), b"old").unwrap();

        merge_saves(&vodka, &canonical).unwrap();

        assert_eq!(
            std::fs::read_to_string(canonical.join(TITLE_ID).join("saves").join("slot0")).unwrap(),
            "larpcity"
        );
        assert_eq!(
            std::fs::read_to_string(canonical.join(TITLE_ID).join("saves").join("slot1")).unwrap(),
            "vodka"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}

// ---- Cache report (`Settings -> Storage -> Shader & pipeline cache`) ----

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CacheSection {
    pub name: String,
    pub bytes: u64,
    /// Directory mtime, seconds since the epoch; 0 when unknown.
    pub modified_unix: u64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RunnerCache {
    pub id: String,
    pub name: String,
    pub install_dir: String,
    pub cache_dir: String,
    /// The runner's cache resolves inside the shared folder.
    pub cache_shared: bool,
    pub data_dir: String,
    pub data_shared: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CacheReport {
    /// Shared cache folder (LarpCity's), empty when no LarpCity install exists.
    pub path: String,
    pub bytes: u64,
    pub linked: bool,
    pub sections: Vec<CacheSection>,
    pub runners: Vec<RunnerCache>,
    pub note: String,
}

fn modified_unix(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|delta| delta.as_secs())
        .unwrap_or(0)
}

fn resolved(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn inside(child: &Path, parent: &Path) -> bool {
    let child = resolved(child).to_string_lossy().to_lowercase();
    let parent = resolved(parent).to_string_lossy().to_lowercase();
    !parent.is_empty() && child.starts_with(&parent)
}

pub fn cache_report(state: &AppState, force: bool) -> CacheReport {
    let canonical = larp_dir(state).map(|dir| dir.join("cache"));
    let Some(cache) = canonical.as_ref() else {
        return CacheReport {
            path: String::new(),
            bytes: 0,
            linked: false,
            sections: Vec::new(),
            runners: Vec::new(),
            note: "Install LarpCity first: its folder holds the cache every fork shares.".to_string(),
        };
    };

    let mut sections = Vec::new();
    if let Ok(entries) = std::fs::read_dir(cache) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            sections.push(CacheSection {
                name: entry.file_name().to_string_lossy().to_string(),
                bytes: crate::size_cache::scan(&path, force).bytes,
                modified_unix: modified_unix(&path),
            });
        }
    }
    sections.sort_by_key(|section| std::cmp::Reverse(section.bytes));

    let mut runners = Vec::new();
    for id in FAMILY {
        let record = state.record(id);
        let install = state.install_dir(id);
        if !install.is_dir() || (record.source.is_empty() && record.install_dir.trim().is_empty() && record.tag.is_empty()) {
            continue;
        }
        let cache_dir = install.join("cache");
        let data_dir = install.join("data");
        runners.push(RunnerCache {
            id: id.to_string(),
            name: match id {
                "vodka" => "VODKA".to_string(),
                "larp-amd" => "LarpCity (AMD)".to_string(),
                _ => "LarpCity (NVIDIA)".to_string(),
            },
            install_dir: install.to_string_lossy().to_string(),
            cache_dir: cache_dir.to_string_lossy().to_string(),
            cache_shared: inside(&cache_dir, cache),
            data_dir: data_dir.to_string_lossy().to_string(),
            data_shared: inside(&data_dir.join(TITLE_ID), &cache.parent().unwrap_or(cache).join("data").join(TITLE_ID)),
        });
    }

    CacheReport {
        path: cache.to_string_lossy().to_string(),
        bytes: crate::size_cache::scan(cache, force).bytes,
        linked: status(state).linked,
        sections,
        runners,
        note: "Compiled pipelines are keyed by build, so each fork compiles its own set once; everything afterwards loads from this folder. Shader translations, images and the dstorage store are shared directly.".to_string(),
    }
}

#[tauri::command]
pub async fn cache_report_cmd(
    app: tauri::AppHandle,
    force: Option<bool>,
) -> Result<CacheReport, String> {
    // Walking the shared cache is hundreds of thousands of files: keep it off
    // the main thread, or the window stops pumping messages until it finishes.
    tokio::task::spawn_blocking(move || {
        let state = app
            .try_state::<AppState>()
            .ok_or_else(|| "launcher state is not ready".to_string())?;
        Ok(cache_report(&state, force.unwrap_or(false)))
    })
    .await
    .map_err(|e| e.to_string())?
}
