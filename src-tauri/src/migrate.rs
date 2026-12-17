use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::catalog;
use crate::config::RunnerRecord;
use crate::state::AppState;
use crate::util;

/// A runner install found outside this launcher (another launcher's folder).
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ForeignInstall {
    pub path: String,
    pub runner_id: String,
    pub runner_name: String,
    pub entry: String,
    pub version: String,
    pub size_bytes: u64,
    pub cache_bytes: u64,
    pub file_count: u64,
    pub has_data: bool,
    pub has_mods: bool,
    /// This exact folder is the one the launcher runs.
    pub already_installed: bool,
    /// Where the runner currently runs from, when it is installed somewhere else.
    pub active_dir: String,
    /// Installed, but from a different folder than this one.
    pub in_use_elsewhere: bool,
    /// The current install is a copy this launcher owns (deletable), not another launcher's folder.
    pub active_is_managed: bool,
}

/// Machine-specific noise that is not worth copying.
const SKIP_DIRS: [&str; 2] = ["logs", "downloads"];

fn name_hint(dir: &Path) -> &'static str {
    let name = dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if name.contains("vodka") {
        "vodka"
    } else if name.contains("more-better") || name.contains("morebetter") {
        "larp-more-better"
    } else if name.contains("amd") {
        "larp-amd"
    } else {
        "larp-nvidia"
    }
}

/// Recognises the layouts every larpcity launcher produces: a community folder
/// with `series-x.cmd`/`series-s.cmd`, or a ReVIctory folder with `victory.exe`.
fn detect(dir: &Path) -> Option<(String, String)> {
    let names: Vec<String> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_lowercase())
        .collect();
    let has = |wanted: &str| names.iter().any(|name| name == wanted);

    if has("vodka.exe") {
        return Some(("vodka".to_string(), "vodka.exe".to_string()));
    }
    // A Vodka folder that only kept the GUI still runs its own launcher.
    if has("vodka-launcher.exe") {
        return Some(("vodka".to_string(), "vodka-launcher.exe".to_string()));
    }
    // larp-more-better ships larp-launcher.exe beside series-*.cmd; check it
    // first so its folder is not adopted as a LarpCity build.
    if has("larp-launcher.exe") {
        return Some(("larp-more-better".to_string(), "larp-launcher.exe".to_string()));
    }
    if has("series-x.cmd") || has("series-s.cmd") {
        let entry = if has("series-x.cmd") {
            "series-x.cmd"
        } else {
            "series-s.cmd"
        };
        return Some((name_hint(dir).to_string(), entry.to_string()));
    }
    if has("victory.exe") {
        return Some(("revictory".to_string(), "victory.exe".to_string()));
    }
    None
}

fn version_of(dir: &Path) -> String {
    crate::install::disk_version(dir).unwrap_or_default()
}

/// Sums file sizes and counts. Skips machine-specific folders.
fn measure(dir: &Path) -> (u64, u64, u64) {
    fn walk(dir: &Path, top: bool, in_cache: bool, total: &mut u64, cache: &mut u64, files: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if top && SKIP_DIRS.iter().any(|skip| name.eq_ignore_ascii_case(skip)) {
                continue;
            }
            let inside_cache = in_cache || (top && name.eq_ignore_ascii_case("cache"));
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                walk(&entry.path(), false, inside_cache, total, cache, files);
            } else if kind.is_file() {
                let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                *total += size;
                *files += 1;
                if inside_cache {
                    *cache += size;
                }
            }
        }
    }

    let mut total = 0;
    let mut cache = 0;
    let mut files = 0;
    walk(dir, true, false, &mut total, &mut cache, &mut files);
    (total, cache, files)
}

fn build(dir: &Path, state: &AppState, deep: bool) -> Option<ForeignInstall> {
    let (runner_id, entry) = detect(dir)?;
    let profile = catalog::profiles()
        .into_iter()
        .find(|profile| profile.id == runner_id)?;

    let (size, cache, files) = if deep { measure(dir) } else { (0, 0, 0) };
    let active = state.install_dir(&runner_id);
    let active_installed = active.join(&entry).exists();
    let this_is_active = same_path(&active, dir);
    let record = state.record(&runner_id);

    Some(ForeignInstall {
        path: util::clean_windows_path(dir).to_string_lossy().to_string(),
        runner_id,
        runner_name: profile.name,
        entry,
        version: version_of(dir),
        size_bytes: size,
        cache_bytes: cache,
        file_count: files,
        has_data: dir.join("data").is_dir(),
        has_mods: dir.join("mods").is_dir(),
        already_installed: active_installed && this_is_active,
        active_dir: if active_installed {
            active.to_string_lossy().to_string()
        } else {
            String::new()
        },
        in_use_elsewhere: active_installed && !this_is_active,
        active_is_managed: record.source != "adopted",
    })
}

/// Folders other launchers are known to use, plus any `cnf` subfolder of the game.
fn candidates(state: &AppState) -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(base);
        for name in [
            "CNF-Larp",
            "CNF-Larp-AMD",
            "CNF-Larp-Community",
            "LarpCity",
            "larpcity",
            "larp",
            "Vodka",
            "vodka",
            "Programs\\Vodka",
        ] {
            list.push(base.join(name));
        }
    }
    // VODKA is a portable zip, so people usually extract it into a plain folder.
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(home);
        for name in ["Vodka", "vodka", "Downloads\\Vodka", "Documents\\Vodka"] {
            list.push(home.join(name));
        }
    }

    let config = state.config_snapshot();
    let game_dir = config.game_dir.trim();
    if !game_dir.is_empty() {
        let cnf = Path::new(game_dir).join("cnf");
        if let Ok(entries) = fs::read_dir(&cnf) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    list.push(entry.path());
                }
            }
        }
    }
    list
}

#[tauri::command]
pub fn scan_installs(state: State<'_, AppState>) -> Vec<ForeignInstall> {
    let mut seen = std::collections::HashSet::new();
    let mut found = Vec::new();
    for dir in candidates(&state) {
        let clean = util::clean_windows_path(&dir);
        let key = clean.to_string_lossy().to_lowercase();
        if !seen.insert(key) || !clean.is_dir() {
            continue;
        }
        if let Some(install) = build(&clean, &state, false) {
            found.push(install);
        }
    }
    found
}

#[tauri::command]
pub fn inspect_install(state: State<'_, AppState>, path: String) -> Result<ForeignInstall, String> {
    let dir = util::clean_windows_path(&PathBuf::from(path.trim()));
    if !dir.is_dir() {
        return Err(format!("{} is not a folder.", dir.display()));
    }
    build(&dir, &state, true).ok_or_else(|| {
        format!(
            "No runner found in {}. Pick the folder that contains series-x.cmd / series-s.cmd (community builds), vodka.exe (VODKA) or victory.exe.",
            dir.display()
        )
    })
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(".larp-write-test");
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Uses an existing install where it sits: no copy, no move. Only the folder and
/// its entry point are recorded, so another launcher keeps working.
#[tauri::command]
pub fn import_install(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<ForeignInstall, String> {
    let source = util::clean_windows_path(&PathBuf::from(path.trim()));
    let found = build(&source, &state, false).ok_or_else(|| {
        format!(
            "No runner found in {}. Pick the folder that contains series-x.cmd / series-s.cmd, vodka.exe (VODKA) or victory.exe.",
            source.display()
        )
    })?;
    if state.is_busy(&found.runner_id) {
        return Err("An install is already running for this runner.".to_string());
    }

    let current = state.record(&found.runner_id);
    if found.already_installed {
        return Ok(found);
    }
    if !writable(&source) {
        return Err(format!(
            "{} is not writable. The runner writes its cache and options.ini there, so it needs write access.",
            source.display()
        ));
    }

    let previous = state.install_dir(&found.runner_id);
    let previous_managed = current.source != "adopted";
    state.set_record(
        &found.runner_id,
        RunnerRecord {
            tag: if found.version.is_empty() {
                "imported".to_string()
            } else {
                found.version.clone()
            },
            installed_at: util::now_iso(),
            source: "adopted".to_string(),
            exe_rel: found.entry.clone(),
            install_dir: source.to_string_lossy().to_string(),
        },
    )?;
    state.emit_log(
        &app,
        &found.runner_id,
        &format!(
            "Using the existing install at {} · nothing was copied or moved.",
            source.display()
        ),
        "launcher",
    );
    if previous_managed && previous.exists() && !same_path(&previous, &source) {
        state.emit_log(
            &app,
            &found.runner_id,
            &format!(
                "The launcher's own copy at {} was left untouched; delete it if you no longer need it.",
                previous.display()
            ),
            "launcher",
        );
    }
    state.launcher_log(&format!(
        "adopted id={} from {}",
        found.runner_id,
        source.display()
    ));

    build(&source, &state, false).ok_or_else(|| "Could not read the folder after using it.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-import-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_community_and_amd_and_revictory_layouts() {
        let community = temp("community");
        fs::write(community.join("series-x.cmd"), b"@echo off").unwrap();
        fs::write(community.join("series-s.cmd"), b"@echo off").unwrap();
        assert_eq!(
            detect(&community),
            Some(("larp-nvidia".to_string(), "series-x.cmd".to_string()))
        );

        let amd = temp("CNF-Larp-AMD");
        fs::write(amd.join("series-s.cmd"), b"@echo off").unwrap();
        assert_eq!(
            detect(&amd),
            Some(("larp-amd".to_string(), "series-s.cmd".to_string()))
        );

        let victory = temp("victory");
        fs::write(victory.join("victory.exe"), b"x").unwrap();
        assert_eq!(
            detect(&victory),
            Some(("revictory".to_string(), "victory.exe".to_string()))
        );

        let empty = temp("empty");
        assert_eq!(detect(&empty), None);

        for dir in [community, amd, victory, empty] {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn detects_vodka_layouts() {
        let vodka = temp("Vodka");
        fs::write(vodka.join("vodka.exe"), b"x").unwrap();
        fs::write(vodka.join("vodka-launcher.exe"), b"x").unwrap();
        assert_eq!(
            detect(&vodka),
            Some(("vodka".to_string(), "vodka.exe".to_string()))
        );

        let gui_only = temp("vodka-gui");
        fs::write(gui_only.join("vodka-launcher.exe"), b"x").unwrap();
        assert_eq!(
            detect(&gui_only),
            Some(("vodka".to_string(), "vodka-launcher.exe".to_string()))
        );

        for dir in [vodka, gui_only] {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn detects_larp_more_better_beside_its_own_launcher() {
        let more = temp("larp-more-better-v0.6.3");
        fs::write(more.join("larp-launcher.exe"), b"x").unwrap();
        fs::write(more.join("series-x.cmd"), b"@echo off").unwrap();
        assert_eq!(
            detect(&more),
            Some((
                "larp-more-better".to_string(),
                "larp-launcher.exe".to_string()
            ))
        );
        assert_eq!(name_hint(&more), "larp-more-better");

        let _ = fs::remove_dir_all(more);
    }

    #[test]
    fn measure_skips_logs_and_counts_cache() {
        let dir = temp("measure");
        fs::create_dir_all(dir.join("cache")).unwrap();
        fs::create_dir_all(dir.join("logs")).unwrap();
        fs::write(dir.join("cache").join("a.bin"), vec![0u8; 100]).unwrap();
        fs::write(dir.join("logs").join("big.log"), vec![0u8; 500]).unwrap();
        fs::write(dir.join("series-x.cmd"), b"@echo off").unwrap();

        let (total, cache, files) = measure(&dir);
        assert_eq!(total, 109);
        assert_eq!(cache, 100);
        assert_eq!(files, 2);

        let _ = fs::remove_dir_all(dir);
    }
}
