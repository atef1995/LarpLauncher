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
use tauri::{AppHandle, State};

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
    /// When set, ONLY these archive paths are installed. Used for prerequisites
    /// that live inside another project's release (ViceHook ships in Riptide).
    pub take: Vec<String>,
    /// Folder inside the runner that `take`d files land in (empty = keep the
    /// archive's own path). ViceHook is documented for `mods/`, not `bin/`.
    pub target: String,
    /// Archive path (as written, `/` separators) → the path it must be installed
    /// as. ViceHook only loads `.asi` beside ViceHook.dll, and the runner's own
    /// loader grabs loose `.dll` mods first, before ViceHook is initialised, so a
    /// plugin shipped as a plain `.dll` is renamed to `.asi` here.
    #[serde(default)]
    pub rename: BTreeMap<String, String>,
    /// "mod" (default) or "runtime" — a prerequisite shown above the browser
    /// rather than as a card in it.
    pub role: String,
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
    /// Install-time advice for the card ("close the runner first").
    pub note: String,
    pub stars: u64,
    pub created: String,
    pub installed: bool,
    /// Installed once, but files it placed are gone (a full runner update wiped them).
    pub needs_reinstall: bool,
    pub installed_tag: String,
    /// The runner folder the mod installs into (empty when that runner is not installed).
    pub path: String,
    /// "mod" or "runtime": a prerequisite belongs above the browser, not in it.
    pub role: String,
    /// Runner paths this entry occupies once installed (`take` entries only).
    pub files: Vec<String>,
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

async fn fetch_stats(state: &AppState, repo: &str) -> Result<ModStats, String> {
    let body = state
        .github_json(&format!("https://api.github.com/repos/{repo}"))
        .await
        .map_err(|error| match error {
            crate::github::GhError::NotFound => format!("GitHub has no repository {repo}."),
            other => other.message(),
        })?;
    let repo: GhRepo = serde_json::from_str(&body).map_err(|e| e.to_string())?;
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
        if let Ok(stats) = fetch_stats(&st, &p.repo).await {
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
                out.extend(record.replaced.iter().cloned());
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

/// Whether this archive path should end up in the runner folder. `take` wins
/// over `skip`: a prerequisite entry lists the one file it needs, nothing else.
fn wanted(profile: &ModProfile, rel: &str) -> bool {
    if !profile.take.is_empty() {
        let rel = rel.to_ascii_lowercase();
        return profile.take.iter().any(|raw| {
            let take = raw.trim().to_ascii_lowercase();
            !take.is_empty() && (rel == take || rel.starts_with(&format!("{take}/")))
        });
    }
    !skipped(profile, rel)
}

/// Where an archive file lands inside the runner. A `take` entry can redirect
/// its files into `target` (ViceHook's bin/ files belong in the mods folder).
fn dest_rel(profile: &ModProfile, rel: &Path) -> PathBuf {
    let archive_rel = rel_string(rel);
    let renamed = profile
        .rename
        .iter()
        .find(|(from, _)| from.trim().eq_ignore_ascii_case(&archive_rel))
        .map(|(_, to)| PathBuf::from(to.trim()));
    let rel = renamed.unwrap_or_else(|| rel.to_path_buf());
    if profile.target.trim().is_empty() {
        return rel;
    }
    match rel.file_name() {
        Some(name) => PathBuf::from(profile.target.trim()).join(name),
        None => rel,
    }
}

/// The runner paths this entry is supposed to occupy, without installing it.
fn entry_paths(profile: &ModProfile) -> Vec<String> {
    profile
        .take
        .iter()
        .filter(|rel| !rel.trim().is_empty())
        .map(|rel| rel_string(&dest_rel(profile, Path::new(rel.trim()))))
        .collect()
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
        if !wanted(profile, &rel_string(&rel)) {
            continue;
        }
        let dest = dest_rel(profile, &rel);
        let rel_str = rel_string(&dest);
        let target = runner_root.join(&dest);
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

/// Deletes files the previous record created that the new install no longer
/// lists, so a rename (or an entry that moved folders) does not leave the old
/// copy behind for the loader to pick up. Paths another mod also owns are kept.
fn drop_stale_files(
    runner_root: &Path,
    old: &ModRecord,
    created: &[String],
    replaced: &[String],
    claimed: &[String],
) -> usize {
    let mut dropped = 0usize;
    for rel in &old.created {
        if created.contains(rel) || replaced.contains(rel) || claimed.contains(rel) {
            continue;
        }
        let target = runner_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if std::fs::remove_file(&target).is_ok() {
            dropped += 1;
            prune_empty_parents(&target, runner_root);
        }
    }
    dropped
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

async fn download_asset(
    client: &reqwest::Client,
    asset: &crate::install::GhAsset,
    dest: &Path,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;

    let mut resp = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("could not reach GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "GitHub returned HTTP {} for {}.",
            resp.status(),
            asset.name
        ));
    }
    if !asset.name.to_ascii_lowercase().ends_with(".zip") {
        return Err(format!(
            "{} is not a zip archive, so the launcher cannot install it.",
            asset.name
        ));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| format!("create {}: {e}", dest.display()))?;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    file.flush().await.map_err(|e| e.to_string())?;

    // GitHub publishes sha256 digests for recent assets; use it when present.
    if let Some(digest) = &asset.digest {
        if let Some(expected) = digest.strip_prefix("sha256:") {
            let actual = util::sha256_file(dest)?;
            if !actual.eq_ignore_ascii_case(expected) {
                let _ = std::fs::remove_file(dest);
                return Err(
                    "Checksum mismatch: the download does not match GitHub's published hash. Deleted it."
                        .to_string(),
                );
            }
        }
    }
    Ok(())
}

fn find_mod(id: &str) -> Result<ModProfile, String> {
    profiles()
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("Unknown mod: {id}"))
}

fn runner_root(st: &AppState, runner_id: &str) -> Result<PathBuf, String> {
    let install = st.install_dir(runner_id);
    if !install.is_dir() {
        return Err(format!(
            "Install the {runner_id} runner before adding mods."
        ));
    }
    Ok(install)
}

#[tauri::command]
pub async fn mods_catalog(
    state: State<'_, AppState>,
    runner_id: String,
    sort: String,
    refresh: Option<bool>,
) -> Result<Vec<ModView>, String> {
    let install = state.install_dir(&runner_id);
    let installed_runner = install.is_dir();
    let manifest = Manifest::load(&state.data_root());
    let stats = collect_stats(&state, refresh.unwrap_or(false)).await;

    let mut out: Vec<ModView> = profiles()
        .into_iter()
        .map(|p| {
            let s = stats.mods.get(&p.id).cloned().unwrap_or_default();
            let record = manifest.get(&runner_id, &p.id);
            let intact = record.map(|r| is_intact(&install, r)).unwrap_or(false);
            ModView {
                installed: record.is_some() && intact,
                needs_reinstall: record.is_some() && !intact,
                installed_tag: record.map(|r| r.tag.clone()).unwrap_or_default(),
                path: if installed_runner {
                    install.to_string_lossy().to_string()
                } else {
                    String::new()
                },
                role: p.role.clone(),
                files: entry_paths(&p),
                id: p.id,
                name: p.name,
                author: p.author,
                summary: p.summary,
                repo: p.repo,
                homepage: p.homepage,
                tags: p.tags,
                note: p.note,
                stars: s.stars,
                created: s.created,
            }
        })
        .collect();
    arrange(&mut out, &sort);
    Ok(out)
}

/// One download + extract + manifest write. Shared by a mod and its prerequisite.
async fn install_one(
    app: &AppHandle,
    st: &AppState,
    runner_id: &str,
    profile: &ModProfile,
    root: &Path,
) -> Result<String, String> {
    let (tag, asset) = crate::install::resolve_asset(
        st,
        &profile.repo,
        &profile.asset_include,
        &profile.asset_exclude,
    )
    .await?;
    st.emit_log(
        app,
        runner_id,
        &format!(
            "Mod {}: release {tag}, downloading {}",
            profile.name, asset.name
        ),
        "launcher",
    );

    let downloads = st.downloads_dir();
    std::fs::create_dir_all(&downloads)
        .map_err(|e| format!("create {}: {e}", downloads.display()))?;
    let download = downloads.join(format!("mod-{}-{}", profile.id, asset.name));
    let previous = Manifest::load(&st.data_root()).get(runner_id, &profile.id).cloned();

    let result = async {
        download_asset(&st.client, &asset, &download).await?;
        let backups = st.data_root().join("mod-backups");
        install_archive(root, &download, &backups, profile)
    }
    .await;
    let _ = std::fs::remove_file(&download);
    let outcome = result?;

    let mut manifest = Manifest::load(&st.data_root());
    if let Some(old) = &previous {
        let claimed = manifest.claimed_by_others(runner_id, &profile.id);
        drop_stale_files(root, old, &outcome.created, &outcome.replaced, &claimed);
    }
    manifest.set(
        runner_id,
        &profile.id,
        ModRecord {
            tag: tag.clone(),
            installed_at: util::now_iso(),
            created: outcome.created.clone(),
            replaced: outcome.replaced.clone(),
        },
    );
    manifest.save(&st.data_root())?;

    st.launcher_log(&format!(
        "mod install id={} runner={runner_id} tag={tag} created={} replaced={}",
        profile.id,
        outcome.created.len(),
        outcome.replaced.len()
    ));
    st.emit_log(
        app,
        runner_id,
        &format!(
            "Mod {} installed: {} file(s) added, {} replaced.",
            profile.name,
            outcome.created.len(),
            outcome.replaced.len()
        ),
        "launcher",
    );
    Ok(tag)
}

fn hook_profile() -> Option<ModProfile> {
    profiles().into_iter().find(|p| p.role == "runtime")
}

/// Mods only load through the script hook, so install it first when it is
/// missing: one click on a mod is then enough on a fresh install.
async fn ensure_hook(
    app: &AppHandle,
    st: &AppState,
    runner_id: &str,
    root: &Path,
) -> Result<bool, String> {
    let Some(hook) = hook_profile() else {
        return Ok(false);
    };
    let paths = entry_paths(&hook);
    if paths.iter().all(|rel| root.join(rel).is_file()) {
        return Ok(false);
    }
    st.emit_log(
        app,
        runner_id,
        "Mods need the ViceHook script hook; installing it first…",
        "launcher",
    );
    install_one(app, st, runner_id, &hook, root).await?;
    Ok(true)
}

#[tauri::command]
pub async fn install_mod(
    app: AppHandle,
    state: State<'_, AppState>,
    runner_id: String,
    mod_id: String,
) -> Result<String, String> {
    let profile = find_mod(&mod_id)?;
    let root = runner_root(&state, &runner_id)?;
    // Windows keeps the loaded DLLs locked; a failure here would be half-applied.
    if state.pid_of(&runner_id).is_some() {
        return Err("Close the runner before installing a mod.".to_string());
    }
    if profile.role != "runtime" {
        ensure_hook(&app, &state, &runner_id, &root).await?;
    }
    install_one(&app, &state, &runner_id, &profile, &root).await
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdate {
    pub id: String,
    pub name: String,
    pub role: String,
    /// What the manifest recorded when it was installed.
    pub installed_tag: String,
    /// The newest release that still ships an asset this profile can use.
    pub latest_tag: String,
    /// Files it placed are gone (a runner update wiped them): reinstall, not update.
    pub needs_reinstall: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UpdatedMod {
    pub id: String,
    pub tag: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModUpdateReport {
    pub updated: Vec<UpdatedMod>,
    pub failed: Vec<UpdatedMod>,
}

/// Is a mod's install behind (or broken enough that reinstalling is the fix)?
fn update_needed(latest: &str, installed: &str, intact: bool) -> bool {
    !intact || (!latest.is_empty() && crate::install::is_newer(latest, installed))
}

/// Installed mods of one runner versus what their projects publish now. Only
/// installed entries cost a request, and those go through the GitHub cache.
async fn plan_updates(st: &AppState, runner_id: &str) -> Vec<ModUpdate> {
    let root = st.install_dir(runner_id);
    if !root.is_dir() {
        return Vec::new();
    }
    if std::env::var_os("LARP_E2E").is_some() {
        // The E2E runs must not depend on the network or the API budget. The
        // fixture variable is how the update banner itself gets exercised.
        return std::env::var("LARP_E2E_MOD_UPDATES")
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
    }
    let manifest = Manifest::load(&st.data_root());
    let mut out = Vec::new();
    for profile in profiles() {
        let Some(record) = manifest.get(runner_id, &profile.id) else {
            continue;
        };
        let intact = is_intact(&root, record);
        let latest = crate::install::resolve_asset(
            st,
            &profile.repo,
            &profile.asset_include,
            &profile.asset_exclude,
        )
        .await
        .map(|(tag, _)| tag)
        .unwrap_or_default();
        if !update_needed(&latest, &record.tag, intact) {
            continue;
        }
        out.push(ModUpdate {
            id: profile.id.clone(),
            name: profile.name.clone(),
            role: profile.role.clone(),
            installed_tag: record.tag.clone(),
            latest_tag: latest,
            needs_reinstall: !intact,
        });
    }
    out
}

async fn update_one(
    app: &AppHandle,
    st: &AppState,
    runner_id: &str,
    mod_id: &str,
) -> Result<String, String> {
    let profile = find_mod(mod_id)?;
    let root = runner_root(st, runner_id)?;
    if st.pid_of(runner_id).is_some() {
        return Err("Close the runner before updating a mod.".to_string());
    }
    let manifest = Manifest::load(&st.data_root());
    if manifest.get(runner_id, mod_id).is_none() {
        return Err("That mod is not installed for this runner — install it instead.".to_string());
    }
    if profile.role != "runtime" {
        ensure_hook(app, st, runner_id, &root).await?;
    }
    let tag = install_one(app, st, runner_id, &profile, &root).await?;
    st.launcher_log(&format!("mod update id={mod_id} runner={runner_id} tag={tag}"));
    Ok(tag)
}

/// Mods (and the script hook) that have a newer release than the one installed.
#[tauri::command]
pub async fn mod_updates(
    state: State<'_, AppState>,
    runner_id: String,
) -> Result<Vec<ModUpdate>, String> {
    Ok(plan_updates(&state, &runner_id).await)
}

/// Updates one installed mod to its newest matching release.
#[tauri::command]
pub async fn update_mod(
    app: AppHandle,
    state: State<'_, AppState>,
    runner_id: String,
    mod_id: String,
) -> Result<String, String> {
    let tag = update_one(&app, &state, &runner_id, &mod_id).await?;
    state.emit_log(
        &app,
        &runner_id,
        &format!("Mod {mod_id} updated to {tag}."),
        "launcher",
    );
    Ok(tag)
}

/// Updates every installed mod or hook of one runner that is behind.
#[tauri::command]
pub async fn update_mods(
    app: AppHandle,
    state: State<'_, AppState>,
    runner_id: String,
) -> Result<ModUpdateReport, String> {
    let pending = plan_updates(&state, &runner_id).await;
    if pending.is_empty() {
        return Ok(ModUpdateReport::default());
    }
    if state.pid_of(&runner_id).is_some() {
        return Err("Close the runner before updating mods.".to_string());
    }
    let total = pending.len();
    let mut report = ModUpdateReport::default();
    for (index, entry) in pending.iter().enumerate() {
        state.emit_log(
            &app,
            &runner_id,
            &format!("Updating {} ({} of {total})…", entry.name, index + 1),
            "launcher",
        );
        match update_one(&app, &state, &runner_id, &entry.id).await {
            Ok(tag) => {
                state.emit_log(
                    &app,
                    &runner_id,
                    &format!("{} updated to {tag}.", entry.name),
                    "launcher",
                );
                report.updated.push(UpdatedMod {
                    id: entry.id.clone(),
                    tag,
                });
            }
            Err(error) => {
                state.emit_log(
                    &app,
                    &runner_id,
                    &format!("{} could not be updated: {error}", entry.name),
                    "launcher",
                );
                report.failed.push(UpdatedMod {
                    id: entry.id.clone(),
                    tag: error,
                });
            }
        }
    }
    state.launcher_log(&format!(
        "mod updates runner={runner_id} updated={} failed={}",
        report.updated.len(),
        report.failed.len()
    ));
    Ok(report)
}

#[tauri::command]
pub async fn uninstall_mod(
    app: AppHandle,
    state: State<'_, AppState>,
    runner_id: String,
    mod_id: String,
) -> Result<usize, String> {
    let root = runner_root(&state, &runner_id)?;
    let mut manifest = Manifest::load(&state.data_root());
    let record = manifest
        .remove(&runner_id, &mod_id)
        .ok_or_else(|| "That mod is not installed for this runner.".to_string())?;
    let claimed = manifest.claimed_by_others(&runner_id, &mod_id);
    let backups = state.data_root().join("mod-backups");
    let touched = remove_installed(&root, &backups, &mod_id, &record, &claimed)?;
    manifest.save(&state.data_root())?;
    state.launcher_log(&format!("mod remove id={mod_id} runner={runner_id}"));
    state.emit_log(
        &app,
        &runner_id,
        &format!("Mod {mod_id} removed ({touched} file(s))."),
        "launcher",
    );
    Ok(touched)
}

/// Only http(s) is opened: `cmd /C start` would happily run anything else.
pub fn valid_link(url: &str) -> bool {
    let url = url.trim();
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url.contains('"')
        && !url.contains(' ')
}

#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    if !valid_link(&url) {
        return Err(format!("Refusing to open {url}."));
    }
    std::process::Command::new("cmd")
        .args(["/C", "start", "", url.trim()])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open the browser: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_are_offered_only_for_newer_or_broken_installs() {
        // A newer release with a matching asset.
        assert!(update_needed("v1.2.0", "v1.1.0", true));
        // Up to date.
        assert!(!update_needed("v1.1.0", "v1.1.0", true));
        // Files wiped by a runner update: reinstall even when the tag is the same.
        assert!(update_needed("v1.1.0", "v1.1.0", false));
        // The check failed (no releases matched): do not nag, and do not touch it.
        assert!(!update_needed("", "v1.1.0", true));
        // …but a broken install is still worth repairing.
        assert!(update_needed("", "v1.1.0", false));
    }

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
            assert!(
                matches!(m.role.as_str(), "" | "mod" | "runtime"),
                "{} has unknown role {}",
                m.id,
                m.role
            );
            if !m.target.is_empty() {
                assert!(!m.take.is_empty(), "{} sets target without take", m.id);
            }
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
    fn a_runtime_entry_installs_only_its_listed_files_into_its_target_folder() {
        let root = temp("take");
        let runner = root.join("runner");
        std::fs::create_dir_all(&runner).unwrap();
        let archive = root.join("hook.zip");
        write_zip(
            &archive,
            &[
                ("bin/ViceHook.dll", b"hook"),
                ("bin/ViceMenu.asi", b"menu"),
                ("install.bat", b"@echo off"),
                ("README.md", b"docs"),
            ],
        );
        let hook = ModProfile {
            id: "vicehook".into(),
            role: "runtime".into(),
            take: vec!["bin/ViceHook.dll".into(), "bin/ViceMenu.asi".into()],
            target: "mods".into(),
            ..Default::default()
        };

        let out = install_archive(&runner, &archive, &root.join("mod-backups"), &hook).unwrap();

        assert_eq!(
            out.created,
            vec![
                "mods/ViceHook.dll".to_string(),
                "mods/ViceMenu.asi".to_string()
            ]
        );
        assert!(runner.join("mods").join("ViceHook.dll").is_file());
        assert!(runner.join("mods").join("ViceMenu.asi").is_file());
        // Everything the prerequisite does not need stays out of the runner.
        assert!(!runner.join("bin").exists());
        assert!(!runner.join("install.bat").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_renamed_plugin_lands_with_the_extension_vicehook_loads() {
        let root = temp("rename");
        let runner = root.join("runner");
        std::fs::create_dir_all(&runner).unwrap();
        let archive = root.join("mod.zip");
        write_zip(&archive, &[("mods/BetterMoneyTransfer.dll", b"plugin")]);
        let profile = ModProfile {
            id: "better-money-transfer".into(),
            rename: std::collections::BTreeMap::from([(
                "mods/BetterMoneyTransfer.dll".to_string(),
                "mods/BetterMoneyTransfer.asi".to_string(),
            )]),
            ..Default::default()
        };

        let out = install_archive(&runner, &archive, &root.join("mod-backups"), &profile).unwrap();

        assert_eq!(out.created, vec!["mods/BetterMoneyTransfer.asi".to_string()]);
        assert!(runner.join("mods").join("BetterMoneyTransfer.asi").is_file());
        assert!(!runner.join("mods").join("BetterMoneyTransfer.dll").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reinstalling_drops_files_the_new_record_no_longer_creates() {
        let root = temp("stale-record");
        let runner = root.join("runner");
        std::fs::create_dir_all(runner.join("mods")).unwrap();
        std::fs::write(runner.join("mods").join("X.dll"), b"old").unwrap();
        std::fs::write(runner.join("mods").join("shared.dll"), b"shared").unwrap();

        let old = ModRecord {
            created: vec!["mods/X.dll".to_string(), "mods/shared.dll".to_string()],
            replaced: vec![],
            ..Default::default()
        };
        let dropped = drop_stale_files(
            &runner,
            &old,
            &["mods/X.asi".to_string()],
            &[],
            &["mods/shared.dll".to_string()],
        );

        assert_eq!(dropped, 1);
        assert!(!runner.join("mods").join("X.dll").exists());
        assert!(runner.join("mods").join("shared.dll").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn catalog_entries_put_plugins_where_the_loader_reads_them() {
        let root = temp("catalog-paths");
        let runner = root.join("runner");
        std::fs::create_dir_all(&runner).unwrap();
        let backups = root.join("mod-backups");

        // palmline ships a wrapper folder; its DLLs belong in mods/, with the
        // core DLL keeping its palmline/ subfolder (see its README).
        let palm_zip = root.join("palm.zip");
        write_zip(
            &palm_zip,
            &[
                ("palmline/Install.cmd", b"installer"),
                ("palmline/palmline.dll", b"menu"),
                ("palmline/palmline/palmline_core.dll", b"core"),
            ],
        );
        let palm = profiles()
            .into_iter()
            .find(|p| p.id == "palmline")
            .unwrap();
        install_archive(&runner, &palm_zip, &backups, &palm).unwrap();
        assert!(runner.join("mods").join("palmline.dll").is_file());
        assert!(runner
            .join("mods")
            .join("palmline")
            .join("palmline_core.dll")
            .is_file());
        assert!(!runner.join("palmline").exists());

        // MKTrainer's setup copies its one DLL into the runner's mods folder.
        let mk_zip = root.join("mk.zip");
        write_zip(
            &mk_zip,
            &[
                ("mktrainervi.dll", b"trainer"),
                ("README.txt", b"docs"),
                ("MKTrainer-Setup.cmd", b"installer"),
            ],
        );
        let mk = profiles()
            .into_iter()
            .find(|p| p.id == "mktrainer")
            .unwrap();
        install_archive(&runner, &mk_zip, &backups, &mk).unwrap();
        assert!(runner.join("mods").join("mktrainervi.dll").is_file());
        assert!(!runner.join("mktrainervi.dll").exists());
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

    #[test]
    fn only_http_links_are_handed_to_the_shell() {
        assert!(valid_link("https://github.com/ACDevkit/Kerosene"));
        assert!(valid_link("http://example.com/a"));
        assert!(!valid_link("file:///C:/Windows/System32/calc.exe"));
        assert!(!valid_link("calc.exe"));
        assert!(!valid_link("https://example.com/a\" & calc"));
        assert!(!valid_link(""));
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
            note: String::new(),
            stars,
            created: created.into(),
            installed: false,
            needs_reinstall: false,
            installed_tag: String::new(),
            path: String::new(),
            role: String::new(),
            files: Vec::new(),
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