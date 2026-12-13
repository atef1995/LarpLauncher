//! Does this build have a newer release? The launcher asks its own repository
//! and points the user at the installer, rather than updating itself: the app
//! ships as an NSIS setup, and `tauri-plugin-updater` would need signing keys
//! wired through CI for the same result.

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::install::is_newer;
use crate::state::AppState;

const APP_REPO: &str = "atef1995/LarpLauncher";

/// The running version, from Cargo.toml (kept in step with package.json and
/// tauri.conf.json).
pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdate {
    pub current: String,
    pub latest: String,
    pub has_update: bool,
    /// Release page — always usable, even when the release carries no installer.
    pub url: String,
    /// Direct installer download; empty when the release has none.
    pub installer: String,
    pub published: String,
    pub notes: String,
    /// Why the check failed, when it did. Not a hard error: the UI stays quiet.
    pub error: Option<String>,
}

impl AppUpdate {
    pub fn none(current: &str, error: Option<String>) -> Self {
        Self {
            current: current.to_string(),
            latest: String::new(),
            has_update: false,
            url: String::new(),
            installer: String::new(),
            published: String::new(),
            notes: String::new(),
            error,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct GhRelease {
    pub tag_name: String,
    pub html_url: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
pub struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
}

/// The installer in a release: the setup executable when there is one, else the
/// first executable asset. Signatures and checksum files are ignored.
fn installer_of(release: &GhRelease) -> String {
    let exe = |name: &str| name.to_ascii_lowercase().ends_with(".exe");
    release
        .assets
        .iter()
        .find(|a| exe(&a.name) && a.name.to_ascii_lowercase().contains("setup"))
        .or_else(|| release.assets.iter().find(|a| exe(&a.name)))
        .map(|a| a.browser_download_url.clone())
        .unwrap_or_default()
}

/// Release notes are long; the badge tooltip only needs the first paragraph.
fn summary(body: Option<&str>) -> String {
    let text = body.unwrap_or("").trim();
    let mut out = String::new();
    for line in text.lines().take(12) {
        out.push_str(line.trim_end());
        out.push('\n');
        if out.len() > 600 {
            break;
        }
    }
    out.trim().to_string()
}

pub fn preview(release: &GhRelease, current: &str) -> AppUpdate {
    AppUpdate {
        current: current.to_string(),
        latest: release.tag_name.clone(),
        has_update: is_newer(&release.tag_name, current),
        url: release.html_url.clone(),
        installer: installer_of(release),
        published: release.published_at.clone().unwrap_or_default(),
        notes: summary(release.body.as_deref()),
        error: None,
    }
}

#[tauri::command]
pub async fn app_update(state: State<'_, AppState>) -> Result<AppUpdate, String> {
    let now = current();
    // E2E runs must not depend on the network or the API rate limit. The fixture
    // variable is how the badge itself gets exercised, with no release published.
    if std::env::var_os("LARP_E2E").is_some() {
        return Ok(match std::env::var("LARP_APP_UPDATE_FIXTURE") {
            Ok(tag) => AppUpdate {
                current: now.to_string(),
                latest: tag.clone(),
                has_update: is_newer(&tag, now),
                url: "https://example.test/release".to_string(),
                installer: "https://example.test/setup.exe".to_string(),
                published: "2026-12-13T10:00:00Z".to_string(),
                notes: "Fixture release".to_string(),
                error: None,
            },
            Err(_) => AppUpdate::none(now, None),
        });
    }
    let url = format!("https://api.github.com/repos/{APP_REPO}/releases/latest");
    let response = state
        .client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("check for updates: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        // Offline or rate-limited: the app keeps working, the badge just stays away.
        let reason = if status.as_u16() == 404 {
            "no release published yet".to_string()
        } else {
            format!("GitHub returned HTTP {}", status.as_u16())
        };
        return Ok(AppUpdate::none(now, Some(reason)));
    }
    let release: GhRelease = response
        .json()
        .await
        .map_err(|e| format!("read release: {e}"))?;
    Ok(preview(&release, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: &[(&str, &str)]) -> GhRelease {
        GhRelease {
            tag_name: tag.to_string(),
            html_url: format!("https://github.com/{APP_REPO}/releases/tag/{tag}"),
            published_at: Some("2026-12-12T15:21:08Z".to_string()),
            body: Some("## What's new\n\nVODKA runner, mod browser.\n".to_string()),
            assets: assets
                .iter()
                .map(|(name, url)| GhAsset {
                    name: name.to_string(),
                    browser_download_url: url.to_string(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_newer_release_is_offered_with_its_setup_installer() {
        let update = preview(
            &release(
                "v0.3.0",
                &[
                    ("SHA256SUMS.txt", "https://example.test/sums"),
                    (
                        "Larp.Launcher_0.3.0_x64-setup.exe",
                        "https://example.test/setup.exe",
                    ),
                ],
            ),
            "0.2.0",
        );
        assert!(update.has_update);
        assert_eq!(update.latest, "v0.3.0");
        assert_eq!(update.installer, "https://example.test/setup.exe");
        assert_eq!(
            update.url,
            "https://github.com/atef1995/LarpLauncher/releases/tag/v0.3.0"
        );
        assert!(update.notes.contains("mod browser"));
    }

    #[test]
    fn the_running_version_is_not_offered_again() {
        let same = preview(&release("v0.2.0", &[]), "0.2.0");
        assert!(!same.has_update);
        let older = preview(&release("v0.1.9", &[]), "0.2.0");
        assert!(!older.has_update);
        // Two-digit versions must not look newer than the one after them.
        assert!(preview(&release("v0.10.0", &[]), "0.9.9").has_update);
    }

    #[test]
    fn a_release_without_an_installer_still_links_its_page() {
        let update = preview(&release("v0.3.0", &[("notes.md", "https://example.test/n")]), "0.2.0");
        assert!(update.has_update);
        assert!(update.installer.is_empty());
        assert!(update.url.ends_with("/tag/v0.3.0"));
    }

    /// The shape GitHub actually returns (captured from `releases/latest`):
    /// unknown fields are ignored, and the installer is found by name.
    #[test]
    fn the_live_release_payload_parses() {
        let json = r#"
    {
          "url": "https://api.github.com/repos/atef1995/LarpLauncher/releases/1",
          "tag_name": "v0.2.0",
          "name": "Larp Launcher 0.2.0",
          "draft": false,
          "prerelease": false,
          "published_at": "2026-12-12T15:21:08Z",
          "html_url": "https://github.com/atef1995/LarpLauncher/releases/tag/v0.2.0",
          "body": "Download the `Larp Launcher_<version>_x64-setup.exe` asset below and run it to\ninstall the launcher for the current user.",
          "assets": [
            {
              "url": "https://api.github.com/repos/atef1995/LarpLauncher/releases/assets/2",
              "id": 2,
              "name": "Larp.Launcher_0.2.0_x64-setup.exe",
              "state": "uploaded",
              "download_count": 41,
              "browser_download_url": "https://github.com/atef1995/LarpLauncher/releases/download/v0.2.0/Larp.Launcher_0.2.0_x64-setup.exe"
            }
          ]
        }
        "#;
        let release: GhRelease = serde_json::from_str(json).unwrap();
        let update = preview(&release, "0.2.0");
        assert!(!update.has_update, "v0.2.0 is the running version");
        assert_eq!(update.latest, "v0.2.0");
        assert!(update.installer.ends_with("Larp.Launcher_0.2.0_x64-setup.exe"));
        assert!(update.notes.contains("setup.exe"));
        assert_eq!(update.published, "2026-12-12T15:21:08Z");
    }

    #[test]
    fn a_failed_check_is_quiet_rather_than_fatal() {
        let none = AppUpdate::none("0.2.0", Some("GitHub returned HTTP 403".to_string()));
        assert!(!none.has_update);
        assert_eq!(none.current, "0.2.0");
        assert_eq!(none.error.as_deref(), Some("GitHub returned HTTP 403"));
    }
}