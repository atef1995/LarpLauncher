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