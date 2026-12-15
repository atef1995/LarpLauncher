use crate::catalog::{Kind, RunnerProfile};
use crate::config::RunnerRecord;
use crate::state::AppState;
use crate::util;
use serde::Deserialize;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

#[derive(Deserialize, Clone, Debug)]
pub struct GhAsset {
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub browser_download_url: String,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

pub async fn fetch_releases(client: &reqwest::Client, repo: &str) -> Result<Vec<GhRelease>, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("could not reach GitHub: {e}"))?;
    if resp.status().as_u16() == 404 {
        return Err(format!("Repository {repo} was not found (or it has no releases)."));
    }
    if resp.status().as_u16() == 403 {
        return Err("GitHub rate limit reached. Try again in a few minutes.".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {} for {repo}.", resp.status()));
    }
    resp.json::<Vec<GhRelease>>()
        .await
        .map_err(|e| format!("could not read the release list: {e}"))
}

fn find_asset(releases: &[GhRelease], include: &str, exclude: &str) -> Option<(String, GhAsset)> {
    // Stable releases win; a pre-release is only used when no stable release
    // carries a matching asset (some projects ship AMD builds as pre-releases).
    let pick = |stable_only: bool| -> Option<(String, GhAsset)> {
        for release in releases
            .iter()
            .filter(|r| !r.draft && (!stable_only || !r.prerelease))
        {
            if let Some(asset) = release
                .assets
                .iter()
                .find(|a| crate::catalog::asset_matches(&a.name, include, exclude))
            {
                return Some((release.tag_name.clone(), asset.clone()));
            }
        }
        None
    };
    pick(true).or_else(|| pick(false))
}

/// Newest asset of `repo` whose name matches. Used by the mod catalog, which has
/// no `RunnerProfile`; the policy is identical (stable first, then pre-release).
pub async fn resolve_asset(
    client: &reqwest::Client,
    repo: &str,
    include: &str,
    exclude: &str,
) -> Result<(String, GhAsset), String> {
    let releases = fetch_releases(client, repo).await?;
    find_asset(&releases, include, exclude).ok_or_else(|| {
        format!(
            "None of the releases of {repo} contains a file matching \"{include}\". The project may have renamed its assets."
        )
    })
}

/// The newest tag that actually carries an asset this runner can install.
pub async fn latest_tag(
    client: &reqwest::Client,
    p: &RunnerProfile,
) -> Result<Option<String>, String> {
    if p.repo.is_empty() {
        return Ok(None);
    }
    let releases = fetch_releases(client, &p.repo).await?;
    if p.kind == Kind::Source {
        return Ok(releases
            .iter()
            .find(|r| !r.draft && !r.prerelease)
            .map(|r| r.tag_name.clone()));
    }
    Ok(find_asset(&releases, &p.asset_include, &p.asset_exclude).map(|(tag, _)| tag))
}

pub fn is_newer(latest: &str, installed: &str) -> bool {
    fn key(tag: &str) -> Vec<u64> {
        tag.split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<u64>().ok())
            .collect()
    }
    if installed.is_empty() {
        return true;
    }
    key(latest) > key(installed)
}

/// The version a runner reports about itself inside its own folder. Another
/// launcher — or the runner's own updater, as VODKA's launcher does — replaces
/// those files while our state.json keeps the tag we installed, so the recorded
/// version goes stale. `None` when the folder carries no marker at all.
pub fn disk_version(dir: &Path) -> Option<String> {
    for file in ["BUILD.txt", "build.txt", "VERSION.txt"] {
        if let Ok(text) = std::fs::read_to_string(dir.join(file)) {
            if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
                return Some(line.chars().take(80).collect());
            }
        }
    }
    // VODKA ships a changelog whose first heading names the running build:
    // `## 0.7.2 - Launcher redesign, …`.
    if let Ok(changelog) = std::fs::read_to_string(dir.join("CHANGELOG.md")) {
        for line in changelog.lines() {
            let Some(rest) = line.trim().strip_prefix("## ") else { continue };
            let token = rest
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_start_matches(['v', 'V']);
            let looks_like_version = token.starts_with(|c: char| c.is_ascii_digit())
                && token.contains('.')
                && token.chars().all(|c| c.is_ascii_digit() || c == '.');
            if looks_like_version {
                return Some(format!("v{token}"));
            }
        }
    }
    None
}

pub async fn run_install(
    app: &AppHandle,
    st: &AppState,
    p: &RunnerProfile,
    install: &Path,
    force_full: bool,
    cancel: CancellationToken,
) -> Result<(), String> {
    match p.kind {
        Kind::Source => install_source(app, st, p, install, &cancel).await,
        _ => install_release(app, st, p, install, force_full, &cancel).await,
    }
}

/// Where the archive and its extraction scratch space go. Default installs keep
/// using the shared downloads folder; a custom folder gets its own so the
/// multi-GB temp never lands on the system drive by surprise.
fn scratch_dir(st: &AppState, install: &Path) -> std::path::PathBuf {
    if install.starts_with(st.runners_dir()) {
        st.downloads_dir()
    } else {
        install
            .parent()
            .unwrap_or(install)
            .join(".larp-downloads")
    }
}

async fn install_release(
    app: &AppHandle,
    st: &AppState,
    p: &RunnerProfile,
    install: &Path,
    force_full: bool,
    cancel: &CancellationToken,
) -> Result<(), String> {
    st.emit_log(app, &p.id, "Looking up the newest release…", "launcher");
    let releases = fetch_releases(&st.client, &p.repo).await?;
    if releases.is_empty() {
        return Err(format!("{} has no published releases yet.", p.repo));
    }

    let record = st.record(&p.id);
    let install = install.to_path_buf();
    let can_overlay = !force_full
        && !record.tag.is_empty()
        && install.is_dir()
        && !p.update_include.is_empty();

    let (tag, asset, overlay) = if can_overlay {
        match find_asset(&releases, &p.update_include, &p.asset_exclude) {
            Some((tag, asset)) => (tag, asset, true),
            None => {
                let (tag, asset) = find_asset(&releases, &p.asset_include, &p.asset_exclude)
                    .ok_or_else(|| no_asset_error(p))?;
                (tag, asset, false)
            }
        }
    } else {
        let (tag, asset) = find_asset(&releases, &p.asset_include, &p.asset_exclude)
            .ok_or_else(|| no_asset_error(p))?;
        (tag, asset, false)
    };

    st.emit_log(
        app,
        &p.id,
        &format!(
            "Release {tag}: {} ({})",
            asset.name,
            if asset.size > 0 { util::fmt_bytes(asset.size) } else { "unknown size".to_string() }
        ),
        "launcher",
    );

    let safe_tag: String = tag
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let downloads = scratch_dir(st, &install);
    std::fs::create_dir_all(&downloads)
        .map_err(|e| format!("create {}: {e}", downloads.display()))?;
    let download = downloads.join(format!("{}-{safe_tag}.download", p.id));

    download_asset(app, st, p, &asset, &download, cancel).await?;
    check_cancel(cancel)?;

    let is_zip = asset.name.to_ascii_lowercase().ends_with(".zip");

    if overlay {
        st.announce(app, &p.id, "updating");
        st.emit_log(app, &p.id, "Applying the overlay update (saves and cache are kept)…", "launcher");
        let temp = install
            .parent()
            .unwrap_or(&install)
            .join(format!(".{}.overlay", p.id));
        let _ = std::fs::remove_dir_all(&temp);
        util::extract_zip(&download, &temp)?;
        if p.strip_root {
            util::lift_single_root(&temp)?;
        }
        let result = copy_over(&temp, &install);
        let _ = std::fs::remove_dir_all(&temp);
        result?;
    } else if is_zip {
        st.announce(app, &p.id, "installing");
        st.emit_log(app, &p.id, "Extracting the package…", "launcher");
        stage_and_swap(p, &download, &install)?;
    } else {
        st.announce(app, &p.id, "installing");
        let target = install.join(&p.launch.exe);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::copy(&download, &target)
            .map_err(|e| format!("could not place {}: {e}", target.display()))?;
    }

    if !p.launch.exe.is_empty() && !install.join(&p.launch.exe).exists() {
        return Err(format!(
            "The package was extracted but {} is missing. The release layout may have changed.",
            p.launch.exe
        ));
    }

    let custom = install != st.runners_dir().join(&p.id);
    st.set_record(
        &p.id,
        RunnerRecord {
            tag: tag.clone(),
            installed_at: util::now_iso(),
            source: if overlay {
                "overlay".into()
            } else if custom {
                "custom".into()
            } else {
                "release".into()
            },
            exe_rel: p.launch.exe.clone(),
            install_dir: if custom {
                util::clean_windows_path(&install).to_string_lossy().to_string()
            } else {
                String::new()
            },
        },
    )?;
    let _ = std::fs::remove_file(&download);

    // Runtimes are fetched separately (VODKA's own script), so a package that
    // ships without them can leave a working install unable to start. The card
    // shows the same state; say it in the console too, right after the install.
    let missing: Vec<&str> = p
        .runtimes
        .requires
        .iter()
        .map(String::as_str)
        .filter(|rel| !install.join(rel).is_file())
        .collect();
    if !missing.is_empty() {
        st.emit_log(
            app,
            &p.id,
            &format!(
                "Runtimes missing ({}). Install them from this card's menu before playing.",
                missing.join(", ")
            ),
            "launcher",
        );
    }

    st.emit_log(app, &p.id, &format!("Installed {tag}. You can play now."), "launcher");
    Ok(())
}

fn no_asset_error(p: &RunnerProfile) -> String {
    format!(
        "None of the releases of {} contains a file matching \"{}\". The project may have renamed its assets.",
        p.repo, p.asset_include
    )
}

fn check_cancel(cancel: &CancellationToken) -> Result<(), String> {
    if cancel.is_cancelled() {
        Err("cancelled".to_string())
    } else {
        Ok(())
    }
}

async fn download_asset(
    app: &AppHandle,
    st: &AppState,
    p: &RunnerProfile,
    asset: &GhAsset,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let mut last_error = String::new();
    for attempt in 1..=3u32 {
        if attempt > 1 {
            st.emit_log(app, &p.id, &format!("Download failed ({last_error}); retrying ({attempt}/3)…"), "launcher");
            tokio::time::sleep(Duration::from_millis(900)).await;
        }
        match download_once(app, st, p, asset, dest, cancel).await {
            Ok(()) => {
                last_error.clear();
                break;
            }
            Err(e) => {
                check_cancel(cancel)?;
                last_error = e;
            }
        }
    }
    if !last_error.is_empty() {
        return Err(last_error);
    }

    let size = std::fs::metadata(dest).map_err(|e| e.to_string())?.len();
    if asset.size > 0 && size != asset.size {
        let _ = std::fs::remove_file(dest);
        return Err(format!(
            "Download incomplete: got {} of {}.",
            util::fmt_bytes(size),
            util::fmt_bytes(asset.size)
        ));
    }

    if let Some(digest) = &asset.digest {
        if let Some(expected) = digest.strip_prefix("sha256:") {
            st.emit_log(app, &p.id, "Verifying the SHA-256 checksum…", "launcher");
            let path = dest.to_path_buf();
            let actual = tokio::task::spawn_blocking(move || util::sha256_file(&path))
                .await
                .map_err(|e| e.to_string())??;
            if !actual.eq_ignore_ascii_case(expected) {
                let _ = std::fs::remove_file(dest);
                return Err("Checksum mismatch: the download does not match GitHub's published hash. Deleted it.".to_string());
            }
            st.emit_log(app, &p.id, "Checksum OK.", "launcher");
        }
    }
    Ok(())
}

async fn download_once(
    app: &AppHandle,
    st: &AppState,
    p: &RunnerProfile,
    asset: &GhAsset,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|e| e.to_string())?;
    }
    let resp = st
        .client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let mut resp = resp;
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| format!("create {}: {e}", dest.display()))?;
    let mut received: u64 = 0;
    let total = asset.size;
    let mut last = Instant::now();
    st.emit_progress(app, &p.id, "download", 0, total);

    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        check_cancel(cancel)?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        if last.elapsed() > Duration::from_millis(180) {
            st.emit_progress(app, &p.id, "download", received, total);
            last = Instant::now();
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    st.emit_progress(app, &p.id, "download", received, if total > 0 { total } else { received });
    Ok(())
}

/// Full install: extract to a sibling staging folder, then swap it in.
/// The old installation is only deleted after the new one is in place.
fn stage_and_swap(p: &RunnerProfile, archive: &Path, install: &Path) -> Result<(), String> {
    let parent = install.parent().unwrap_or(install);
    let staging = parent.join(format!(".{}.staging", p.id));
    let _ = std::fs::remove_dir_all(&staging);
    util::extract_zip(archive, &staging)?;
    if p.strip_root {
        util::lift_single_root(&staging)?;
    }

    if !p.launch.exe.is_empty() && !staging.join(&p.launch.exe).exists() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!(
            "The archive does not contain {}. Refusing to replace a working install with a broken package.",
            p.launch.exe
        ));
    }

    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let backup = parent.join(format!(".{}.old-{stamp}", p.id));

    if install.exists() {
        util::move_dir(install, &backup)?;
        for name in &p.preserve {
            let old = backup.join(name);
            if old.exists() {
                let target = staging.join(name);
                if target.exists() {
                    let _ = std::fs::remove_dir_all(&target);
                    let _ = std::fs::remove_file(&target);
                }
                if let Err(e) = util::move_dir(&old, &target) {
                    // Roll back rather than lose the user's progress.
                    let _ = std::fs::remove_dir_all(&staging);
                    let _ = std::fs::rename(&backup, &install);
                    return Err(format!("Could not keep {name} across the update: {e}"));
                }
            }
        }
        if let Err(e) = std::fs::rename(&staging, &install) {
            let _ = std::fs::rename(&backup, &install);
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!("Could not swap the new install in: {e}"));
        }
        if let Err(e) = std::fs::remove_dir_all(&backup) {
            // Not fatal: the new install is already live.
            eprintln!("old install left behind at {}: {e}", backup.display());
        }
    } else {
        std::fs::rename(&staging, &install).map_err(|e| format!("could not move the install into place: {e}"))?;
    }
    Ok(())
}

fn copy_over(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = dst.join(entry.file_name());
        let path = entry.path();
        if path.is_dir() {
            copy_over(&path, &target)?;
        } else {
            if target.exists() {
                // A read-only flag (common from zip extraction) blocks replacement.
                if let Ok(meta) = std::fs::metadata(&target) {
                    let mut perms = meta.permissions();
                    if perms.readonly() {
                        #[allow(clippy::permissions_set_readonly_false)]
                        perms.set_readonly(false);
                        let _ = std::fs::set_permissions(&target, perms);
                    }
                }
            }
            std::fs::copy(&path, &target)
                .map_err(|e| format!("replace {}: {e}", target.display()))?;
        }
    }
    Ok(())
}

async fn install_source(
    app: &AppHandle,
    st: &AppState,
    p: &RunnerProfile,
    install: &Path,
    cancel: &CancellationToken,
) -> Result<(), String> {
    if p.git_url.is_empty() {
        return Err("This runner has no git URL configured.".to_string());
    }
    run_streaming(app, st, &p.id, &["git".into(), "--version".into()], &st.root, cancel, &[])
        .await
        .map_err(|_| "Git is required to build from source but was not found in PATH.".to_string())?;

    let dir = install.to_path_buf();
    if dir.join(".git").is_dir() {
        st.emit_log(app, &p.id, "Updating the source checkout…", "launcher");
        run_streaming(app, st, &p.id, &git("fetch", &["--all", "--prune", "--tags"]), &dir, cancel, &[]).await?;
        run_streaming(app, st, &p.id, &git("reset", &["--hard", "FETCH_HEAD"]), &dir, cancel, &[]).await?;
    } else {
        if dir.exists() {
            // A half-finished clone from an interrupted run.
            let _ = std::fs::remove_dir_all(&dir);
        }
        st.emit_log(app, &p.id, &format!("Cloning {}…", p.git_url), "launcher");
        let dest = dir.to_string_lossy().to_string();
        run_streaming(
            app,
            st,
            &p.id,
            &[
                "git".into(),
                "clone".into(),
                "--depth".into(),
                "1".into(),
                p.git_url.clone(),
                dest,
            ],
            &st.runners_dir(),
            cancel,
            &[],
        )
        .await?;
    }

    st.announce(app, &p.id, "building");
    for command in &p.build_commands {
        let argv = util::split_args(command);
        st.emit_log(app, &p.id, &format!("Building: {command}"), "launcher");
        run_streaming(app, st, &p.id, &argv, &dir, cancel, &[]).await?;
    }

    let built = dir.join(&p.built_exe);
    if !built.exists() {
        return Err(format!(
            "The build finished but {} was not produced.",
            p.built_exe
        ));
    }

    let tag = capture(&["git".into(), "rev-parse".into(), "--short".into(), "HEAD".into()], &dir)
        .await
        .unwrap_or_else(|| "source".to_string());
    let custom = dir != st.runners_dir().join(&p.id);
    st.set_record(
        &p.id,
        RunnerRecord {
            tag: tag.clone(),
            installed_at: util::now_iso(),
            source: "source".into(),
            exe_rel: p.built_exe.clone(),
            install_dir: if custom {
                util::clean_windows_path(&dir).to_string_lossy().to_string()
            } else {
                String::new()
            },
        },
    )?;
    st.emit_log(app, &p.id, &format!("Built {tag}."), "launcher");
    Ok(())
}

fn git(verb: &str, args: &[&str]) -> Vec<String> {
    let mut out = vec!["git".to_string(), verb.to_string()];
    out.extend(args.iter().map(|s| s.to_string()));
    out
}

pub(crate) async fn run_streaming(
    app: &AppHandle,
    st: &AppState,
    id: &str,
    argv: &[String],
    cwd: &Path,
    cancel: &CancellationToken,
    envs: &[(String, String)],
) -> Result<(), String> {
    if argv.is_empty() {
        return Ok(());
    }
    st.emit_log(app, id, &format!("$ {}", argv.join(" ")), "cmd");
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never");
    for (name, value) in envs {
        cmd.env(name, value);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", argv[0]))?;
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let app = app.clone();
        let id = id.to_string();
        readers.push(tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(st) = app.try_state::<AppState>() {
                    st.emit_log(&app, &id, &line, "cmd");
                }
            }
        }));
    }
    if let Some(stderr) = child.stderr.take() {
        let app = app.clone();
        let id = id.to_string();
        readers.push(tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(st) = app.try_state::<AppState>() {
                    st.emit_log(&app, &id, &line, "cmd");
                }
            }
        }));
    }

    let status = tokio::select! {
        status = child.wait() => status.map_err(|e| e.to_string())?,
        _ = cancel.cancelled() => {
            if let Some(pid) = child.id() {
                crate::process::kill_tree(pid);
            }
            let _ = child.kill().await;
            return Err("cancelled".to_string());
        }
    };

    for reader in readers {
        let _ = reader.await;
    }
    if !status.success() {
        return Err(format!(
            "`{}` failed with exit code {}.",
            argv.join(" "),
            status.code().unwrap_or(-1)
        ));
    }
    Ok(())
}

async fn capture(argv: &[String], cwd: &Path) -> Option<String> {
    let output = tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::{disk_version, find_asset, is_newer, stage_and_swap, GhAsset, GhRelease};
    use crate::catalog;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-version-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_zip(path: &std::path::Path, files: &[(&str, &[u8])]) {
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

    #[test]
    fn a_full_update_keeps_the_runtimes_the_package_does_not_ship() {
        let root = temp("preserve-runtimes");
        let install = root.join("vodka");
        std::fs::create_dir_all(install.join("D3D12")).unwrap();
        std::fs::write(install.join("D3D12").join("D3D12Core.dll"), b"runtime").unwrap();
        std::fs::write(install.join("SDL3.dll"), b"sdl").unwrap();
        std::fs::write(install.join("bindings.ini"), b"pads").unwrap();
        std::fs::create_dir_all(install.join("mods")).unwrap();
        std::fs::write(install.join("mods").join("ViceHook.dll"), b"hook").unwrap();
        std::fs::write(install.join("vodka.exe"), b"old").unwrap();

        let archive = root.join("vodka-win64.zip");
        write_zip(
            &archive,
            &[("vodka.exe", b"new"), ("README.md", b"docs")],
        );
        let profile = catalog::profiles()
            .into_iter()
            .find(|p| p.id == "vodka")
            .unwrap();

        stage_and_swap(&profile, &archive, &install).unwrap();

        // The package wins for files it ships.
        assert_eq!(std::fs::read(install.join("vodka.exe")).unwrap(), b"new");
        // Runtimes and mods are fetched/owned outside the package and survive.
        assert_eq!(
            std::fs::read(install.join("D3D12").join("D3D12Core.dll")).unwrap(),
            b"runtime"
        );
        assert!(install.join("SDL3.dll").is_file());
        assert_eq!(std::fs::read(install.join("bindings.ini")).unwrap(), b"pads");
        assert!(install.join("mods").join("ViceHook.dll").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn release(tag: &str, prerelease: bool, assets: &[&str]) -> GhRelease {
        GhRelease {
            tag_name: tag.to_string(),
            prerelease,
            draft: false,
            assets: assets
                .iter()
                .map(|name| GhAsset {
                    name: name.to_string(),
                    size: 1,
                    browser_download_url: String::new(),
                    digest: None,
                })
                .collect(),
        }
    }

    #[test]
    fn find_asset_prefers_stable_and_honours_include_exclude() {
        let releases = vec![
            release("v2", true, &["mod-larp.zip"]),
            release("v1", false, &["mod-linux.zip", "mod-larp.zip", "mod-larp.pdb"]),
        ];
        let (tag, asset) = find_asset(&releases, "mod,larp", ".pdb").expect("asset");
        assert_eq!(tag, "v1");
        assert_eq!(asset.name, "mod-larp.zip");
        assert!(find_asset(&releases, "macos", "").is_none());
    }

    #[test]
    fn compares_semantic_tags() {
        assert!(is_newer("v1.3.0", "v1.2.9"));
        assert!(is_newer("amd-4.6.1", "amd-4.5.9"));
        assert!(!is_newer("v1.3.0", "v1.3.0"));
        assert!(!is_newer("v1.2.0", "v1.3.0"));
        assert!(is_newer("v1.3.0", ""));
    }

    #[test]
    fn reads_the_version_a_runner_writes_into_its_folder() {
        let build = temp("build");
        std::fs::write(build.join("BUILD.txt"), b"\nLarpCity v1.3.0 - Windows NVIDIA\n").unwrap();
        assert_eq!(disk_version(&build), Some("LarpCity v1.3.0 - Windows NVIDIA".to_string()));

        // VODKA's own launcher refreshes CHANGELOG.md but writes no BUILD.txt.
        let changelog = temp("changelog");
        std::fs::write(
            changelog.join("CHANGELOG.md"),
            b"# Changelog\n\n## 0.7.2 - Launcher redesign\n\nnotes\n",
        )
        .unwrap();
        assert_eq!(disk_version(&changelog), Some("v0.7.2".to_string()));

        let empty = temp("empty");
        assert_eq!(disk_version(&empty), None);
    }
}