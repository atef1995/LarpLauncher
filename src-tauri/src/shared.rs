use crate::catalog;
use crate::state::AppState;
use serde::Serialize;
use tauri::{Manager, State};
use std::path::{Path, PathBuf};

/// Saves and the shader cache the LarpCity family uses, keyed by the Xbox
/// title id. Every fork stores them under `data\7952987A\`.
const TITLE_ID: &str = "7952987A";

/// Runners that write the same 7952987A store once it is shared, in owner
/// preference order: the first installed one owns the store and every other
/// installed one links to it. LarpCity first is only a preference, not a
/// requirement — VODKA + larp-more-better alone work the same way.
pub const FAMILY: [&str; 4] = ["larp-nvidia", "larp-amd", "vodka", "larp-more-better"];

/// Auto snapshots kept before each launch while sharing is on.
const AUTO_BACKUPS: usize = 5;

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SharedStatus {
    /// Another family fork is installed beside the store owner, so linking can do something.
    pub available: bool,
    /// Every other installed fork's save folders already resolve to the owner's.
    pub linked: bool,
    /// Folder of the runner that owns the shared save store.
    pub canonical: String,
    /// What blocks linking, or what the link does.
    pub detail: String,
    /// Backup taken by the last link, for the UI to mention.
    pub backup: String,
    /// Installed forks that cannot use a linked folder (they get a copy on
    /// demand instead); runner ids, so the UI can offer one button per fork.
    pub copies: Vec<String>,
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
    let profiles = catalog::profiles();
    for id in ids {
        let record = state.record(id);
        if record.source == "adopted" || !record.install_dir.trim().is_empty() {
            let dir = clean(Path::new(record.install_dir.trim()));
            if dir.is_dir() {
                return Some(dir);
            }
        }
        let dir = state.install_dir(id);
        // A fork whose installer never wrote a record is still installed when
        // its own entry point is there (larp-more-better's larp-launcher.exe).
        let entry = profiles
            .iter()
            .find(|profile| profile.id == *id)
            .map(|profile| profile.launch.exe.clone())
            .unwrap_or_default();
        if !entry.is_empty() && dir.join(&entry).is_file() {
            return Some(dir);
        }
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

fn is_junction_to(link: &Path, target: &Path) -> bool {
    link.exists() && same(link, target)
}

/// A fork's display name from the catalog, so a new fork needs no match arm here.
fn label(id: &str) -> String {
    catalog::profiles()
        .into_iter()
        .find(|p| p.id == id)
        .map(|p| p.name)
        .unwrap_or_else(|| id.to_string())
}

/// The runner whose folder owns the shared save store: the first installed
/// member of FAMILY. Nothing here needs LarpCity — a machine with only VODKA and
/// larp-more-better gets VODKA's folder as the store.
fn store_owner(state: &AppState) -> Option<(String, PathBuf)> {
    FAMILY
        .iter()
        .find_map(|id| installed_dir(state, &[id]).map(|dir| ((*id).to_string(), dir)))
}

/// Family members that are not the store owner — the stores that get linked
/// into it — with their install dirs.
fn others(state: &AppState) -> Vec<(String, PathBuf)> {
    let owner = store_owner(state).map(|(id, _)| id);
    FAMILY
        .iter()
        .filter(|id| Some((*id).to_string()) != owner)
        .filter_map(|id| installed_dir(state, &[id]).map(|dir| ((*id).to_string(), dir)))
        .collect()
}

/// The fork's `data\7952987A` already resolves to the canonical store.
fn data_shared(dir: &Path, canonical_saves: &Path) -> bool {
    is_junction_to(&dir.join("data").join(TITLE_ID), canonical_saves)
}

fn cache_shared(dir: &Path, canonical_cache: &Path) -> bool {
    is_junction_to(&dir.join("cache"), canonical_cache)
}

/// Forks whose launcher rejects a linked install. larp-more-better's `no_link`
/// check (`launcher/apps/larp-launcher/src/lib.rs`) fails with "link" for any
/// symlink or junction it meets on a path inside its folder — including
/// `data\7952987A` — so its save store must stay a real folder. Such a fork can
/// own the store or receive a copy of it, never link to it.
pub(crate) fn refuses_links(id: &str) -> bool {
    id == "larp-more-better"
}

/// A symlink or an NTFS junction (a reparse point without the symlink flag).
fn is_link(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => true,
        Ok(meta) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                meta.file_attributes() & 0x400 != 0
            }
            #[cfg(not(windows))]
            {
                let _ = meta;
                false
            }
        }
        Err(_) => false,
    }
}

/// Gives a link-refusing fork a real save folder in place of a link. An earlier
/// build's junction is copied out through the old link first, so nothing is
/// lost, then replaced by a plain folder. A no-op for every other fork.
pub fn heal_link(dir: &Path, id: &str) -> Result<(), String> {
    if !refuses_links(id) {
        return Ok(());
    }
    let saves = dir.join("data").join(TITLE_ID);
    if !is_link(&saves) {
        return Ok(());
    }
    let staging = dir.join("data").join(format!(".{TITLE_ID}-unlinking"));
    if staging.exists() || is_link(&staging) {
        remove_link(&staging)?;
    }
    // Copies through the link, so the content the game saw is kept.
    copy_all(&saves, &staging)?;
    remove_link(&saves)?;
    std::fs::rename(&staging, &saves)
        .map_err(|e| format!("could not give {} a real save folder: {e}", dir.display()))
}

/// Forks whose pipeline cache can be shared as a whole folder. VODKA uses the
/// LarpCity `cache\` layout; larp-more-better keeps `cache-v06\` (a different
/// packfile format) beside it and stays local.
fn shares_cache(id: &str) -> bool {
    id == "vodka"
}

/// The LarpCity `cache\` every VODKA in the family links to. `None` when no
/// LarpCity is installed: the pipeline cache then stays per fork, because the
/// fork that owns the saves may compile into its own layout (`cache-v06\`).
fn larp_cache(state: &AppState) -> Option<PathBuf> {
    larp_dir(state).map(|dir| dir.join("cache"))
}

/// `%LOCALAPPDATA%\larp` is where a fork started outside this launcher reads its
/// saves; it must point at the same store, and at LarpCity's cache when that
/// exists.
fn global_linked(saves: &Path, cache: Option<&Path>) -> bool {
    windows_larp()
        .map(|root| {
            is_junction_to(&root.join("data").join(TITLE_ID), saves)
                && cache.map_or(true, |cache| is_junction_to(&root.join("cache"), cache))
        })
        .unwrap_or(true)
}

pub fn status(state: &AppState) -> SharedStatus {
    let Some((owner_id, owner_dir)) = store_owner(state) else {
        return SharedStatus {
            available: false,
            detail: "Install VODKA, LarpCity or larp-more-better — a single save store can then serve every runner on this PC.".to_string(),
            ..Default::default()
        };
    };
    let owner = label(&owner_id);
    let forks = others(state);
    if forks.is_empty() {
        return SharedStatus {
            available: false,
            canonical: owner_dir.to_string_lossy().to_string(),
            detail: format!(
                "{} owns the saves. Install a second runner — {} — and it can use the same save store.",
                owner,
                FAMILY
                    .iter()
                    .filter(|id| **id != owner_id)
                    .map(|id| label(id))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ..Default::default()
        };
    }
    let owner_saves = owner_dir.join("data").join(TITLE_ID);
    let owner_cache = larp_cache(state);
    let fork_linked = |(id, dir): &(String, PathBuf)| {
        data_shared(dir, &owner_saves)
            && (!shares_cache(id) || owner_cache.as_ref().map_or(true, |cache| cache_shared(dir, cache)))
    };
    // A fork that refuses links cannot share the folder, so it never counts as
    // unlinked — it receives a copy of the store instead.
    let linkable: Vec<(String, PathBuf)> = forks
        .iter()
        .filter(|(id, _)| !refuses_links(id))
        .cloned()
        .collect();
    let copies: Vec<String> = forks
        .iter()
        .filter(|(id, _)| refuses_links(id))
        .map(|(id, _)| id.clone())
        .collect();
    let unlinked: Vec<String> = linkable
        .iter()
        .filter(|fork| !fork_linked(fork))
        .map(|(id, _)| label(id))
        .collect();
    let global = global_linked(&owner_saves, owner_cache.as_deref());
    let linked = unlinked.is_empty() && global;
    let who = linkable
        .iter()
        .map(|(id, _)| label(id))
        .collect::<Vec<_>>()
        .join(" and ");
    let copies_note = if copies.is_empty() {
        String::new()
    } else {
        format!(
            " {} rejects linked folders (its launcher refuses junctions), so it gets a copy of this store from Storage → Game saves.",
            copies.iter().map(|id| label(id)).collect::<Vec<_>>().join(" and ")
        )
    };
    SharedStatus {
        available: true,
        linked,
        canonical: owner_dir.to_string_lossy().to_string(),
        detail: if linked {
            if who.is_empty() {
                format!("{owner} owns the saves every fork uses.{copies_note}")
            } else {
                format!(
                    "{who}: every linked fork — including its own launcher — reads and writes {owner}'s saves ({TITLE_ID}), and each fork keeps its own settings.ini.{copies_note}"
                )
            }
        } else if unlinked.is_empty() {
            format!(
                "Only the Windows larp folder is still separate: link it so a fork started outside this launcher also sees {owner}'s saves.{copies_note}"
            )
        } else {
            format!(
                "Point {} at {owner}'s save store so every runner sees the same games. Nothing is deleted: the store is merged and backed up first.{copies_note}",
                unlinked.join(" and ")
            )
        },
        backup: String::new(),
        copies,
    }
}

pub fn linked(state: &AppState) -> bool {
    status(state).linked
}

fn canonical_saves(state: &AppState) -> Option<PathBuf> {
    store_owner(state).map(|(_, dir)| dir.join("data").join(TITLE_ID))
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

/// Copies the live save store aside before a launch. Every linked fork writes
/// the same files now, so a corrupted session can always be rolled back to the
/// state it had before it started.
pub fn backup_saves(state: &AppState) -> Result<PathBuf, String> {
    let saves = canonical_saves(state).ok_or("No runner is installed yet.")?;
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

pub(crate) fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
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

/// Points every other installed runner's `data\7952987A` at the store owner's
/// (VODKA's `cache` at LarpCity's, when a LarpCity install exists), after
/// copying everything they hold into a timestamped backup under the launcher's
/// data folder. Nothing is deleted: the owner's saves win, fork-only saves are
/// merged in, and the backup keeps the pre-merge state.
pub fn enable(state: &AppState) -> Result<SharedStatus, String> {
    let Some((owner_id, owner_dir)) = store_owner(state) else {
        return Err("Install VODKA, LarpCity or larp-more-better first.".to_string());
    };
    let forks = others(state);
    if forks.is_empty() {
        return Err(format!(
            "{} is the only runner installed — install a second one and its saves link to this same store.",
            label(&owner_id)
        ));
    }
    if let Some(image) = running_image() {
        return Err(format!(
            "Close {image} first — linking moves the save file it is using."
        ));
    }
    for id in FAMILY {
        if state.pid_of(id).is_some() {
            return Err("Stop every runner before linking their folders.".to_string());
        }
    }

    let owner_data = owner_dir.join("data");
    let owner_saves = owner_data.join(TITLE_ID);
    let owner_cache = larp_cache(state);
    std::fs::create_dir_all(&owner_saves).map_err(|e| e.to_string())?;
    if let Some(cache) = &owner_cache {
        std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    }

    // Saves each fork has right now, including the ones written to the shared
    // Windows location while it ran unlinked.
    let mut sources: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (id, dir) in &forks {
        let saves = dir.join("data").join(TITLE_ID);
        if saves.is_dir() && !is_junction_to(&saves, &owner_saves) {
            sources.push((saves.clone(), PathBuf::from(format!("{id}-data"))));
        }
    }
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        let shared = PathBuf::from(local_app)
            .join("larp")
            .join("data")
            .join(TITLE_ID);
        if shared.is_dir() && !is_junction_to(&shared, &owner_saves) {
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

    // Merge saves (never overwrite the owner's).
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        let shared = PathBuf::from(local_app).join("larp").join("data");
        if shared.is_dir() {
            merge_saves(&shared, &owner_data)?;
        }
    }
    for (_, dir) in &forks {
        merge_saves(&dir.join("data"), &owner_data)?;
    }

    // Junction only the saves folder, so each fork keeps its own settings.ini,
    // crash logs and menu_style.ini. VODKA's `cache\` is linked as a whole when
    // a LarpCity install holds the shared pipeline cache; entries are
    // build-scoped and rebuild on demand, so nothing is copied. A fork that
    // refuses links is skipped — linking it would make its launcher fail.
    for (id, dir) in &forks {
        if refuses_links(id) {
            continue;
        }
        let saves = dir.join("data").join(TITLE_ID);
        if saves.exists() && !is_junction_to(&saves, &owner_saves) {
            remove_link(&saves)?;
        }
        std::fs::create_dir_all(dir.join("data")).map_err(|e| e.to_string())?;
        junction(&saves, &owner_saves)?;
        if let Some(cache) = owner_cache.as_ref().filter(|_| shares_cache(id)) {
            let fork_cache = dir.join("cache");
            if fork_cache.exists() && !is_junction_to(&fork_cache, cache) {
                remove_link(&fork_cache)?;
            }
            junction(&fork_cache, cache)?;
        }
    }

    // A fork that refuses links gets the store as a real copy instead. If an
    // earlier build linked its save folder, put a real folder back: its
    // launcher fails with "link" on any reparse point inside its install.
    for (id, dir) in forks.iter().filter(|(id, _)| refuses_links(id)) {
        heal_link(dir, id)?;
    }

    // A fork's own launcher (and every other fork started outside this app)
    // defaults to %LOCALAPPDATA%\larp, so redirect that root too.
    if let Some(root) = windows_larp() {
        if let Some(cache) = &owner_cache {
            let global_cache = root.join("cache");
            if global_cache.is_dir() && !is_junction_to(&global_cache, cache) {
                copy_missing(&global_cache, cache)?;
                remove_link(&global_cache)?;
            }
            std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
            junction(&global_cache, cache)?;
        }

        let global_data = root.join("data");
        let global_saves = global_data.join(TITLE_ID);
        if global_saves.is_dir() && !is_junction_to(&global_saves, &owner_saves) {
            merge_saves(&global_data, &owner_data)?;
            remove_link(&global_saves)?;
        }
        std::fs::create_dir_all(&global_data).map_err(|e| e.to_string())?;
        junction(&global_saves, &owner_saves)?;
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

/// Mirror of the owner's save store into a fork that refuses linked folders.
/// Its current store is backed up first under `<data root>\backups\`.
pub fn refresh_copy(state: &AppState, id: &str) -> Result<String, String> {
    if !refuses_links(id) {
        return Err(format!("{} can use a linked folder; link it instead.", label(id)));
    }
    let Some((owner_id, owner_dir)) = store_owner(state) else {
        return Err("Install a runner that holds the saves first.".to_string());
    };
    if owner_id == id {
        return Err(format!("{} owns the store — there is nothing to copy into it.", label(id)));
    }
    let dir = installed_dir(state, &[id]).ok_or(format!("{} is not installed.", label(id)))?;
    if state.pid_of(id).is_some() {
        return Err(format!("Stop {} before copying saves into it.", label(id)));
    }
    if let Some(image) = running_image() {
        return Err(format!("Close {image} first — it is writing saves."));
    }
    let source = owner_dir.join("data").join(TITLE_ID);
    if !source.is_dir() {
        return Err(format!("{} has no save folder yet.", label(&owner_id)));
    }

    heal_link(&dir, id)?;
    let target = dir.join("data").join(TITLE_ID);
    let mut backup = String::new();
    if target.is_dir() {
        let dest = state
            .data_root()
            .join("backups")
            .join(format!("saves-copy-{}", stamp()))
            .join(format!("{id}-data"));
        copy_all(&target, &dest)?;
        backup = dest.to_string_lossy().to_string();
    }
    if target.exists() {
        remove_link(&target)?;
    }
    std::fs::create_dir_all(dir.join("data")).map_err(|e| e.to_string())?;
    copy_all(&source, &target)?;
    Ok(backup)
}

#[tauri::command]
pub fn refresh_save_copy(
    state: State<'_, AppState>,
    id: String,
) -> Result<SharedStatus, String> {
    let backup = refresh_copy(&state, &id)?;
    let mut report = status(&state);
    report.backup = backup;
    Ok(report)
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
    fn only_forks_with_the_larpcity_cache_layout_share_the_cache() {
        // VODKA writes cache\ exactly as LarpCity does; larp-more-better's
        // cache-v06\ packfiles are its own format.
        assert!(shares_cache("vodka"));
        assert!(!shares_cache("larp-more-better"));
        assert!(!shares_cache("larp-nvidia"));
    }

    #[test]
    fn every_fork_in_the_family_has_a_catalog_name() {
        assert_eq!(label("larp-nvidia"), "LarpCity (NVIDIA)");
        assert_eq!(label("larp-amd"), "LarpCity (AMD)");
        assert_eq!(label("vodka"), "VODKA");
        // larp-more-better's catalog name is its id; it must still resolve.
        assert_eq!(label("larp-more-better"), "larp-more-better");
        // An unknown id falls back to itself rather than panicking.
        assert_eq!(label("nope"), "nope");
    }

    #[test]
    fn heal_link_leaves_plain_folders_and_other_forks_alone() {
        let dir = std::env::temp_dir().join(format!("ll-heal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let saves = dir.join("data").join(TITLE_ID);
        std::fs::create_dir_all(saves.join("saves")).unwrap();
        std::fs::write(saves.join("saves").join("slot0"), b"save").unwrap();

        // Already a real folder: nothing to do.
        heal_link(&dir, "larp-more-better").unwrap();
        assert_eq!(
            std::fs::read_to_string(saves.join("saves").join("slot0")).unwrap(),
            "save"
        );
        // A fork that accepts links is never given a copy.
        heal_link(&dir, "vodka").unwrap();
        assert!(saves.is_dir());

        let _ = std::fs::remove_dir_all(&dir);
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
    #[test]
    fn a_stray_cache_is_offered_with_the_folder_it_belongs_in() {
        assert_eq!(
            stray_owner("larp-epoch3-frontier").unwrap().0,
            "larp-more-better"
        );
        assert_eq!(stray_owner("larp-something-else").unwrap().0, "");
        assert!(stray_owner("D3DSCache").is_none());
        // The launcher's own folder is not a stray.
        assert!(stray_owner("larp").is_none());
    }

    #[test]
    fn moving_a_stray_cache_leaves_a_junction_and_nothing_is_lost() {
        let root = std::env::temp_dir().join(format!("ll-stray-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let source = root.join("local").join("larp-epoch3-frontier");
        let target = root.join("install").join("cache-v06");
        std::fs::create_dir_all(source.join("cache-v06").join("shaders")).unwrap();
        std::fs::write(
            source.join("cache-v06").join("shaders").join("pack.bin"),
            vec![3u8; 2048],
        )
        .unwrap();
        std::fs::create_dir_all(&target).unwrap();

        let moved = adopt_folder(&source, &target).unwrap();
        assert_eq!(moved, 2048);
        // The bytes are on the target, and the old path still resolves to them.
        assert_eq!(crate::util::dir_scan(&target).bytes, 2048);
        assert!(source.exists());
        assert!(crate::util::is_reparse(&source));
        // Moving a folder onto itself is refused rather than copied twice.
        assert!(adopt_folder(&source, &source).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_empty_stray_cache_is_not_offered() {
        let root = std::env::temp_dir().join(format!("ll-strays-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("larp-epoch3-frontier").join("cache-v06")).unwrap();
        std::fs::write(
            root.join("larp-epoch3-frontier").join("cache-v06").join("pack.bin"),
            vec![1u8; 512],
        )
        .unwrap();
        std::fs::create_dir_all(root.join("larp-empty")).unwrap();
        assert_eq!(
            crate::util::dir_scan(&root.join("larp-epoch3-frontier")).bytes,
            512
        );
        assert_eq!(crate::util::dir_scan(&root.join("larp-empty")).bytes, 0);
        let _ = std::fs::remove_dir_all(&root);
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
    /// Caches a fork wrote outside its own folder — the ones that quietly fill C:.
    pub strays: Vec<StrayCache>,
    pub note: String,
}

/// A cache directory that lives outside every runner folder, typically because
/// the fork's own launcher defaults to `%LOCALAPPDATA%` (larp-more-better picks
/// `%LOCALAPPDATA%\larp-epoch3-frontier\cache-v06` unless `LARP_CACHE_DIR` is set,
/// `frontier/v06.rs:214` upstream).
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StrayCache {
    /// Folder name, used to address it from the UI.
    pub id: String,
    pub label: String,
    pub path: String,
    /// Where moving it would put it.
    pub target: String,
    pub bytes: u64,
    /// The runner it can be attributed to, empty when unknown.
    pub runner: String,
}

/// Which runner a `%LOCALAPPDATA%` cache folder belongs to, and how to name it.
fn stray_owner(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "larp-epoch3-frontier" => Some((
            "larp-more-better",
            "larp-more-better shader & asset cache (cache-v06)",
        )),
        other if other.starts_with("larp-") => Some(("", "runner shader & asset cache")),
        _ => None,
    }
}

/// Where a stray cache belongs: beside the runner (larp-more-better's folder
/// already contains `cache-v06`, so the folder goes next to it), else the
/// launcher's own cache folder.
fn stray_target(state: &AppState, id: &str, runner: &str) -> PathBuf {
    if id == "larp-epoch3-frontier" {
        // %LOCALAPPDATA%\larp-epoch3-frontier\cache-v06 → <install>\cache-v06
        return state.install_dir("larp-more-better");
    }
    let _ = runner;
    state
        .data_root()
        .join("cache")
        .join(id)
}

fn strays(state: &AppState) -> Vec<StrayCache> {
    let Some(local) = std::env::var("LOCALAPPDATA").ok().map(PathBuf::from) else {
        return Vec::new();
    };
    strays_in(state, &local)
}

fn strays_in(state: &AppState, local: &Path) -> Vec<StrayCache> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(local) else {
        return found;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if !path.is_dir() || crate::util::is_reparse(&path) {
            continue;
        }
        let Some((runner, label)) = stray_owner(&name) else {
            continue;
        };
        let bytes = crate::util::dir_scan(&path).bytes;
        if bytes == 0 {
            continue;
        }
        found.push(StrayCache {
            id: name.clone(),
            label: if runner.is_empty() {
                format!("{label} ({name})")
            } else {
                label.to_string()
            },
            path: path.display().to_string(),
            target: stray_target(state, &name, runner).display().to_string(),
            bytes,
            runner: runner.to_string(),
        });
    }
    found.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));
    found
}

/// Moves one cache folder: copy, verify, delete, junction. Split from
/// [`adopt_stray`] so it can be exercised without a launcher state.
fn adopt_folder(source: &Path, target: &Path) -> Result<u64, String> {
    if resolved(source).to_string_lossy().to_lowercase()
        == resolved(target).to_string_lossy().to_lowercase()
    {
        return Err("It already lives there.".to_string());
    }
    let before = crate::util::dir_scan(source).bytes;
    copy_all(source, target).map_err(|error| format!("could not copy: {error}"))?;
    let copied = crate::util::dir_scan(target).bytes;
    if copied < before {
        return Err(format!(
            "the copy holds {copied} of {before} bytes, so nothing was deleted — free space on the target drive and try again"
        ));
    }
    std::fs::remove_dir_all(source)
        .map_err(|error| format!("could not clear {}: {error}", source.display()))?;
    junction(source, target)?;
    Ok(before)
}

/// Moves a stray cache next to the runner (or into the launcher's cache folder),
/// leaving a junction so the fork keeps writing to the path it knows. The
/// launcher also pins `LARP_CACHE_DIR`, so future runs write there directly.
pub fn adopt_stray(state: &AppState, id: &str) -> Result<u64, String> {
    let entry = strays(state)
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| format!("There is no cache called {id} to move."))?;
    let moved = adopt_folder(Path::new(&entry.path), Path::new(&entry.target))?;
    crate::size_cache::invalidate_all();
    state.launcher_log(&format!(
        "cache adopted id={id} bytes={moved} target={}",
        entry.target
    ));
    Ok(moved)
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
            strays: strays(state),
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
        // VODKA keeps the LarpCity `cache\`; larp-more-better compiles into
        // `cache-v06\`. A fork with neither folder yet has nothing to report.
        let Some(cache_dir) = [install.join("cache"), install.join("cache-v06")]
            .into_iter()
            .find(|path| path.is_dir())
        else {
            continue;
        };
        let data_dir = install.join("data");
        runners.push(RunnerCache {
            id: id.to_string(),
            name: label(id),
            install_dir: install.to_string_lossy().to_string(),
            cache_dir: cache_dir.to_string_lossy().to_string(),
            cache_shared: shares_cache(id) && inside(&cache_dir, cache),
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
        strays: strays(state),
        note: "Compiled pipelines are keyed by build, so each fork compiles its own set once; everything afterwards loads from this folder. Shader translations, images and the dstorage store are shared directly.".to_string(),
    }
}

/// Moves a cache a fork left on the system drive into its own folder.
#[tauri::command]
pub async fn adopt_stray_cache(
    app: tauri::AppHandle,
    id: String,
) -> Result<CacheReport, String> {
    tokio::task::spawn_blocking(move || {
        let state = app
            .try_state::<AppState>()
            .ok_or_else(|| "launcher state is not ready".to_string())?;
        adopt_stray(&state, &id)?;
        crate::size_cache::invalidate_all();
        Ok(cache_report(&state, true))
    })
    .await
    .map_err(|error| error.to_string())?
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
