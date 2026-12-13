//! The mod index: catalogued GitHub-release mods, GitHub stats for sorting, and
//! installs into a runner's folder.
//!
//! The index is embedded (`src-tauri/mods.json`) so browsing works offline and a
//! broken index still starts the app, exactly like `runners.json`. "Popular" and
//! "New" come from GitHub repo stats because nothing in this stack counts
//! downloads; they are cached on disk so paging the UI does not spend the
//! unauthenticated API budget (60 requests/hour).

use crate::state::AppState;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Repo stats are re-read after this long.
pub const STATS_TTL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ModProfile {
    pub id: String,
    pub name: String,
    pub author: String,
    pub summary: String,
    /// "owner/repo" on GitHub.
    pub repo: String,
    pub asset_include: String,
    pub asset_exclude: String,
    pub homepage: String,
    /// Shown on the card as advice (e.g. "close the runner first").
    pub note: String,
    /// Archive paths (relative, `/` separators) that must not be copied into the
    /// runner folder: installers, docs, licence bundles.
    pub skip: Vec<String>,
    pub tags: Vec<String>,
}

pub fn profiles() -> Vec<ModProfile> {
    let raw = include_str!("../mods.json");
    serde_json::from_str(raw).unwrap_or_else(|e| {
        eprintln!("mods.json is invalid: {e}");
        Vec::new()
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ModStats {
    pub stars: u64,
    pub created: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct StatsCache {
    /// Unix seconds when the cache was written.
    pub at: u64,
    pub mods: BTreeMap<String, ModStats>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ModView {
    pub id: String,
    pub name: String,
    pub author: String,
    pub summary: String,
    pub repo: String,
    pub homepage: String,
    pub tags: Vec<String>,
    pub stars: u64,
    pub created: String,
    pub installed: bool,
    /// Installed once, but files it placed are gone (a full runner update wiped them).
    pub needs_reinstall: bool,
    pub installed_tag: String,
    /// The runner folder the mod installs into (empty when that runner is not installed).
    pub path: String,
}

/// Alphabetical first (so equal keys stay stable and predictable), then the
/// requested order. ISO-8601 timestamps sort correctly as plain strings.
pub fn arrange(mods: &mut [ModView], sort: &str) {
    mods.sort_by_key(|m| m.name.to_lowercase());
    match sort {
        "name" => {}
        "new" => mods.sort_by(|a, b| b.created.cmp(&a.created)),
        _ => mods.sort_by(|a, b| b.stars.cmp(&a.stars)),
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn cache_path(st: &AppState) -> PathBuf {
    st.data_root().join("mods-cache.json")
}

pub fn load_cache(st: &AppState) -> StatsCache {
    std::fs::read_to_string(cache_path(st))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_cache(st: &AppState, cache: &StatsCache) {
    if let Ok(json) = serde_json::to_vec_pretty(cache) {
        let _ = util::atomic_write(&cache_path(st), &json);
    }
}

#[derive(Deserialize)]
struct GhRepo {
    #[serde(default)]
    stargazers_count: u64,
    #[serde(default)]
    created_at: String,
}

async fn fetch_stats(client: &reqwest::Client, repo: &str) -> Result<ModStats, String> {
    let resp = client
        .get(format!("https://api.github.com/repos/{repo}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("could not reach GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {} for {repo}.", resp.status()));
    }
    let repo = resp.json::<GhRepo>().await.map_err(|e| e.to_string())?;
    Ok(ModStats {
        stars: repo.stargazers_count,
        created: repo.created_at,
    })
}

/// The cache, refreshed when stale or when `refresh` is set. A failed lookup
/// keeps whatever was cached, so the browser still lists everything.
pub async fn collect_stats(st: &AppState, refresh: bool) -> StatsCache {
    let mut cache = load_cache(st);
    // E2E runs must not depend on the network or the API rate limit.
    if std::env::var_os("LARP_E2E").is_some() {
        return cache;
    }
    if !refresh && now_secs().saturating_sub(cache.at) < STATS_TTL.as_secs() {
        return cache;
    }
    for p in profiles() {
        if p.repo.is_empty() {
            continue;
        }
        if let Ok(stats) = fetch_stats(&st.client, &p.repo).await {
            cache.mods.insert(p.id.clone(), stats);
        }
    }
    cache.at = now_secs();
    save_cache(st, &cache);
    cache
}

/// Everything one installed mod put into one runner folder.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ModRecord {
    pub tag: String,
    pub installed_at: String,
    /// Files this mod added. Removal deletes these.
    pub created: Vec<String>,
    /// Files that already existed and were overwritten (backed up first).
    pub replaced: Vec<String>,
}

/// `<data root>/mods-state.json`: `{ "runners": { "<runner id>": { "<mod id>": … } } }`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Manifest {
    pub runners: BTreeMap<String, BTreeMap<String, ModRecord>>,
}

impl Manifest {
    pub fn path(root: &Path) -> PathBuf {
        root.join("mods-state.json")
    }

    pub fn load(root: &Path) -> Self {
        std::fs::read_to_string(Self::path(root))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        util::atomic_write(&Self::path(root), &json).map_err(|e| format!("save mods-state: {e}"))
    }

    pub fn get(&self, runner: &str, id: &str) -> Option<&ModRecord> {
        self.runners.get(runner).and_then(|m| m.get(id))
    }

    pub fn set(&mut self, runner: &str, id: &str, record: ModRecord) {
        self.runners
            .entry(runner.to_string())
            .or_default()
            .insert(id.to_string(), record);
    }

    pub fn remove(&mut self, runner: &str, id: &str) -> Option<ModRecord> {
        let removed = self.runners.get_mut(runner).and_then(|m| m.remove(id));
        if self
            .runners
            .get(runner)
            .map(|m| m.is_empty())
            .unwrap_or(false)
        {
            self.runners.remove(runner);
        }
        removed
    }

    /// Every file another installed mod also claims, so removal never deletes a
    /// path a second mod depends on.
    pub fn claimed_by_others(&self, runner: &str, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(all) = self.runners.get(runner) {
            for (other, record) in all {
                if other == id {
                    continue;
                }
                out.extend(record.created.iter().cloned());
            }
        }
        out
    }
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstallOutcome {
    pub created: Vec<String>,
    pub replaced: Vec<String>,
}

/// Every regular file under `dir`, as paths relative to `base` with `/` separators.
fn walk_files(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if meta.is_dir() && !meta.file_type().is_symlink() {
            walk_files(&path, base, out)?;
        } else if meta.is_file() {
            if let Ok(rel) = path.strip_prefix(base) {
                out.push(rel.to_path_buf());
            }
        }
    }
    Ok(())
}

fn rel_string(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// Archive paths the catalog entry says are installers, docs or licence text.
fn skipped(profile: &ModProfile, rel: &str) -> bool {
    let rel = rel.to_ascii_lowercase();
    profile.skip.iter().any(|raw| {
        let skip = raw.trim().to_ascii_lowercase();
        !skip.is_empty() && (rel == skip || rel.starts_with(&format!("{skip}/")))
    })
}

/// Extracts `archive` over `runner_root`, returning what it created and what it
/// overwrote (the originals are copied to `<backup_root>/<mod id>/<relative>`).
///
/// Mods in this ecosystem ship as an archive laid out like the runner folder
/// (`bin/`, `mods/`, `sdl3/`), so the extract target is the runner root, not a
/// subfolder. Pure filesystem work: tests need no network.
pub fn install_archive(
    runner_root: &Path,
    archive: &Path,
    backup_root: &Path,
    profile: &ModProfile,
) -> Result<InstallOutcome, String> {
    if !runner_root.is_dir() {
        return Err(format!("{} is not a folder.", runner_root.display()));
    }

    // Extract beside the archive first: a broken zip must not touch the runner.
    let staging = archive.with_file_name(format!(".{}.staging", profile.id));
    let _ = std::fs::remove_dir_all(&staging);
    util::extract_zip(archive, &staging)?;

    let mut files: Vec<PathBuf> = Vec::new();
    walk_files(&staging, &staging, &mut files)?;

    let mut outcome = InstallOutcome::default();
    for rel in files {
        let rel_str = rel_string(&rel);
        if skipped(profile, &rel_str) {
            continue;
        }
        let target = runner_root.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        if target.exists() {
            // Keep the runner's original the first time only, so re-installing a
            // mod does not back up its own previous output.
            let backup = backup_root.join(&profile.id).join(&rel);
            if !backup.exists() {
                if let Some(parent) = backup.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::copy(&target, &backup)
                    .map_err(|e| format!("backup {}: {e}", target.display()))?;
            }
            outcome.replaced.push(rel_str);
        } else {
            outcome.created.push(rel_str);
        }
        std::fs::copy(staging.join(&rel), &target)
            .map_err(|e| format!("copy {}: {e}", target.display()))?;
    }

    let _ = std::fs::remove_dir_all(&staging);
    outcome.created.sort();
    outcome.replaced.sort();
    Ok(outcome)
}

/// True when every file the record claims is still in the runner folder.
pub fn is_intact(runner_root: &Path, record: &ModRecord) -> bool {
    record
        .created
        .iter()
        .chain(record.replaced.iter())
        .all(|rel| runner_root.join(rel).exists())
}

/// Deletes the files this mod created (skipping any another installed mod also
/// claims, which `claimed` lists), restores the backups of files it overwrote,
/// and prunes folders it leaves empty. Returns how many files it deleted or
/// restored.
///
/// Never uses `remove_dir_all` on a runner subfolder: `bin/`, `mods/` and
/// friends belong to the runner too.
pub fn remove_installed(
    runner_root: &Path,
    backup_root: &Path,
    mod_id: &str,
    record: &ModRecord,
    claimed: &[String],
) -> Result<usize, String> {
    let mut touched = 0usize;
    for rel in &record.created {
        if claimed.iter().any(|other| other == rel) {
            continue;
        }
        let target = runner_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        match std::fs::remove_file(&target) {
            Ok(()) => {
                touched += 1;
                prune_empty_parents(&target, runner_root);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove {}: {e}", target.display())),
        }
    }

    for rel in &record.replaced {
        let backup = backup_root
            .join(mod_id)
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if !backup.is_file() {
            continue; // nothing was backed up
        }
        let target = runner_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::copy(&backup, &target).map_err(|e| format!("restore {}: {e}", target.display()))?;
        touched += 1;
    }

    // The backup folder goes with the record.
    let _ = std::fs::remove_dir_all(backup_root.join(mod_id));
    Ok(touched)
}

/// Removes now-empty folders from `path` upwards, never touching `stop_at`.
fn prune_empty_parents(path: &Path, stop_at: &Path) {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir == stop_at || !dir.starts_with(stop_at) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break; // not empty: stop climbing
        }
        current = dir.parent();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_index_is_well_formed() {
        let mods = profiles();
        assert!(mods.len() >= 5, "mods.json ships almost nothing");
        for m in &mods {
            assert!(
                !m.id.is_empty()
                    && m.id
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "bad id: {}",
                m.id
            );
            assert!(!m.name.is_empty(), "{} has no name", m.id);
            assert!(m.repo.contains('/'), "{} has no owner/repo", m.id);
            assert!(!m.asset_include.is_empty(), "{} has no assetInclude", m.id);
        }
        let mut ids: Vec<&str> = mods.iter().map(|m| m.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), mods.len(), "duplicate ids in mods.json");
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-mods-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn records_survive_a_round_trip_and_are_per_runner() {
        let root = temp("state");
        let st = Manifest::load(&root);
        assert!(st.get("larp-nvidia", "kerosene").is_none());

        let mut st = Manifest::load(&root);
        st.set(
            "larp-nvidia",
            "kerosene",
            ModRecord {
                tag: "v1".into(),
                installed_at: "2026-12-13T00:00:00Z".into(),
                created: vec!["mods/Riptide.asi".into()],
                replaced: vec!["bin/xinput1_4.dll".into()],
            },
        );
        st.save(&root).unwrap();

        let reloaded = Manifest::load(&root);
        let rec = reloaded.get("larp-nvidia", "kerosene").expect("record");
        assert_eq!(rec.tag, "v1");
        assert_eq!(rec.created, vec!["mods/Riptide.asi".to_string()]);
        assert_eq!(rec.replaced, vec!["bin/xinput1_4.dll".to_string()]);
        // Another runner is untouched.
        assert!(reloaded.get("revictory", "kerosene").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
        use std::io::Write;
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap();
    }

    fn kerosene() -> ModProfile {
        ModProfile {
            id: "kerosene".into(),
            name: "Kerosene".into(),
            repo: "ACDevkit/Kerosene".into(),
            asset_include: "kerosene,larp".into(),
            skip: vec!["install.bat".into(), "licenses".into()],
            ..Default::default()
        }
    }

    #[test]
    fn install_copies_the_archive_over_the_runner_and_records_what_it_did() {
        let root = temp("install");
        let runner = root.join("runners").join("larp-nvidia");
        std::fs::create_dir_all(runner.join("bin")).unwrap();
        // Files the runner owns before the mod touches anything.
        std::fs::write(runner.join("series-x.cmd"), b"run").unwrap();
        std::fs::write(runner.join("bin").join("xinput1_4.dll"), b"stock").unwrap();

        let archive = root.join("mod.zip");
        write_zip(
            &archive,
            &[
                ("bin/xinput1_4.dll", b"modded"),
                ("mods/Riptide.asi", b"asi"),
                ("mods/Riptide/banner.png", b"png"),
                ("install.bat", b"@echo off"),
                ("licenses/MinHook.txt", b"mit"),
            ],
        );

        let backups = root.join("mod-backups");
        let out = install_archive(&runner, &archive, &backups, &kerosene()).unwrap();

        // Copied the archive, skipped the installer and the licence bundle.
        assert_eq!(
            std::fs::read(runner.join("mods").join("Riptide.asi")).unwrap(),
            b"asi"
        );
        assert!(runner
            .join("mods")
            .join("Riptide")
            .join("banner.png")
            .is_file());
        assert!(!runner.join("install.bat").exists());
        assert!(!runner.join("licenses").exists());
        // Overwrote the runner's DLL and kept a backup of the original.
        assert_eq!(
            std::fs::read(runner.join("bin").join("xinput1_4.dll")).unwrap(),
            b"modded"
        );
        assert_eq!(
            std::fs::read(backups.join("kerosene").join("bin").join("xinput1_4.dll")).unwrap(),
            b"stock"
        );
        // The manifest lists exactly what happened, with forward slashes.
        assert!(out.created.contains(&"mods/Riptide.asi".to_string()));
        assert!(out.created.contains(&"mods/Riptide/banner.png".to_string()));
        assert_eq!(out.replaced, vec!["bin/xinput1_4.dll".to_string()]);
        // The runner's own entry point is untouched.
        assert_eq!(std::fs::read(runner.join("series-x.cmd")).unwrap(), b"run");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reinstalling_refreshes_the_backup_instead_of_stacking_them() {
        let root = temp("reinstall");
        let runner = root.join("runner");
        std::fs::create_dir_all(runner.join("bin")).unwrap();
        std::fs::write(runner.join("bin").join("hook.dll"), b"stock").unwrap();
        let backups = root.join("mod-backups");

        let archive = root.join("mod.zip");
        write_zip(&archive, &[("bin/hook.dll", b"v1")]);
        install_archive(&runner, &archive, &backups, &kerosene()).unwrap();
        write_zip(&archive, &[("bin/hook.dll", b"v2")]);
        install_archive(&runner, &archive, &backups, &kerosene()).unwrap();

        // The backup still holds the pre-mod original, not v1.
        assert_eq!(
            std::fs::read(backups.join("kerosene").join("bin").join("hook.dll")).unwrap(),
            b"stock"
        );
        assert_eq!(
            std::fs::read(runner.join("bin").join("hook.dll")).unwrap(),
            b"v2"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removal_deletes_only_what_the_mod_added_and_restores_overwrites() {
        let root = temp("remove");
        let runner = root.join("runner");
        std::fs::create_dir_all(runner.join("bin")).unwrap();
        std::fs::write(runner.join("bin").join("hook.dll"), b"stock").unwrap();
        std::fs::write(runner.join("series-x.cmd"), b"run").unwrap();
        let backups = root.join("mod-backups");
        let archive = root.join("mod.zip");
        write_zip(
            &archive,
            &[("bin/hook.dll", b"modded"), ("mods/Riptide.asi", b"asi")],
        );

        let out = install_archive(&runner, &archive, &backups, &kerosene()).unwrap();
        let record = ModRecord {
            tag: "v1".into(),
            installed_at: util::now_iso(),
            created: out.created.clone(),
            replaced: out.replaced.clone(),
        };

        let removed = remove_installed(&runner, &backups, "kerosene", &record, &[]).unwrap();

        // One file deleted (mods/Riptide.asi) + one restored (bin/hook.dll).
        assert_eq!(removed, 2);
        assert!(!runner.join("mods").join("Riptide.asi").exists());
        // The overwritten DLL is back to the runner's own copy.
        assert_eq!(
            std::fs::read(runner.join("bin").join("hook.dll")).unwrap(),
            b"stock"
        );
        // The runner's own files are untouched and the empty mods/ folder is gone.
        assert_eq!(std::fs::read(runner.join("series-x.cmd")).unwrap(), b"run");
        assert!(!runner.join("mods").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removal_keeps_a_file_another_installed_mod_also_created() {
        let root = temp("shared");
        let runner = root.join("runner");
        std::fs::create_dir_all(runner.join("mods")).unwrap();
        std::fs::write(runner.join("mods").join("shared.asi"), b"x").unwrap();
        let backups = root.join("mod-backups");
        let record = ModRecord {
            created: vec!["mods/shared.asi".into()],
            ..Default::default()
        };

        let removed = remove_installed(
            &runner,
            &backups,
            "kerosene",
            &record,
            &["mods/shared.asi".to_string()],
        )
        .unwrap();

        assert_eq!(removed, 0);
        assert!(runner.join("mods").join("shared.asi").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_runner_update_that_removed_the_files_shows_up_as_needs_reinstall() {
        let root = temp("stale");
        let runner = root.join("runner");
        std::fs::create_dir_all(&runner).unwrap();
        std::fs::write(runner.join("present.dll"), b"x").unwrap();
        let record = ModRecord {
            created: vec!["present.dll".into(), "gone.asi".into()],
            ..Default::default()
        };

        assert!(!is_intact(&runner, &record));
        std::fs::write(runner.join("gone.asi"), b"x").unwrap();
        assert!(is_intact(&runner, &record));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn view(name: &str, stars: u64, created: &str) -> ModView {
        ModView {
            id: name.to_lowercase(),
            name: name.to_string(),
            author: String::new(),
            summary: String::new(),
            repo: String::new(),
            homepage: String::new(),
            tags: Vec::new(),
            stars,
            created: created.into(),
            installed: false,
            needs_reinstall: false,
            installed_tag: String::new(),
            path: String::new(),
        }
    }

    #[test]
    fn sorting_puts_the_right_entry_first() {
        let mut mods = vec![
            view("Bravo", 5, "2024-01-02T00:00:00Z"),
            view("Alpha", 50, "2023-06-01T00:00:00Z"),
            view("Charlie", 5, "2025-03-04T00:00:00Z"),
        ];

        let mut popular = mods.clone();
        arrange(&mut popular, "popular");
        assert_eq!(popular[0].name, "Alpha");
        // Equal star counts fall back to the alphabetical pre-sort.
        assert_eq!(popular[1].name, "Bravo");

        let mut newest = mods.clone();
        arrange(&mut newest, "new");
        assert_eq!(newest[0].name, "Charlie");

        arrange(&mut mods, "name");
        assert_eq!(
            mods.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["Alpha", "Bravo", "Charlie"]
        );
    }
}