use crate::config::EnvRow;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A GitHub release asset that is a zip.
    ReleaseZip,
    /// A GitHub release asset that is a single file (a bare .exe).
    ReleaseAsset,
    /// Cloned from git and built locally.
    Source,
}

/// A downloader shipped inside the install that fetches the runner's optional
/// DLLs (D3D12 Agility, DLSS, Streamline, SDL3, ...).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RuntimesSpec {
    /// Script path relative to the install folder.
    pub script: String,
    /// Comma-separated components passed to it.
    pub components: String,
    /// Files that must exist for a launch to be sensible.
    pub requires: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LaunchSpec {
    /// Executable (or .cmd script) relative to the install folder.
    pub exe: String,
    /// Alternate entry points for Series S / Series X, when the package ships its own scripts.
    pub exe_s: String,
    pub exe_x: String,
    /// Arguments template. Supports {game_exe}, {game_dir}, {console}.
    pub args: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RunnerProfile {
    pub id: String,
    pub name: String,
    pub tagline: String,
    /// "owner/repo" on GitHub.
    pub repo: String,
    pub kind: Kind,
    /// Substrings that must appear in the release asset name.
    /// Alternatives are separated by '|', and each alternative by ','.
    #[serde(default)]
    pub asset_include: String,
    /// Substrings that must not appear in the release asset name.
    #[serde(default)]
    pub asset_exclude: String,
    /// Asset naming for the smaller overlay update (optional).
    #[serde(default)]
    pub update_include: String,
    #[serde(default)]
    pub launch: LaunchSpec,
    /// Lift a single top-level folder out of the zip (larp ships `Larp\`).
    #[serde(default)]
    pub strip_root: bool,
    /// User-owned paths kept across a full reinstall.
    #[serde(default)]
    pub preserve: Vec<String>,
    /// Recommended environment for this runner.
    #[serde(default)]
    pub env: Vec<EnvRow>,
    /// Optional runtime downloader (VODKA and friends).
    #[serde(default)]
    pub runtimes: RuntimesSpec,
    /// Shown in the UI as a short note (e.g. Windows 10 requirements).
    #[serde(default)]
    pub note: String,
    /// Design accent for the runner card: "cyan" | "violet" | "amber" | "emerald".
    #[serde(default)]
    pub accent: String,
    /// Human-readable download size hint.
    #[serde(default)]
    pub size_hint: String,
    /// Source builds only.
    #[serde(default)]
    pub git_url: String,
    #[serde(default)]
    pub build_commands: Vec<String>,
    /// Exe produced by the build (relative to the clone root).
    #[serde(default)]
    pub built_exe: String,
}

/// Returns the shipped catalog. It is embedded so a broken installation still starts.
pub fn profiles() -> Vec<RunnerProfile> {
    let raw = include_str!("../runners.json");
    serde_json::from_str(raw).unwrap_or_else(|e| {
        eprintln!("runners.json is invalid: {e}");
        Vec::new()
    })
}

/// Asset-name filter shared by the runner and mod catalogs. `|` separates
/// alternatives; every `,`-separated token inside one alternative must appear.
pub fn asset_matches(name: &str, include: &str, exclude: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if include.is_empty() {
        return false;
    }
    let any = include.split('|').any(|alt| {
        alt.split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .all(|token| name.contains(&token.to_ascii_lowercase()))
    });
    if !any {
        return false;
    }
    !exclude
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .any(|token| name.contains(&token.to_ascii_lowercase()))
}

impl RunnerProfile {
    pub fn matches_asset(&self, name: &str, include: &str) -> bool {
        asset_matches(name, include, &self.asset_exclude)
    }

    pub fn entry_point(&self, console_mode: &str) -> &str {
        match console_mode {
            "s" if !self.launch.exe_s.is_empty() => &self.launch.exe_s,
            "x" if !self.launch.exe_x.is_empty() => &self.launch.exe_x,
            _ => &self.launch.exe,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str) -> RunnerProfile {
        profiles().into_iter().find(|p| p.id == id).expect("profile")
    }

    #[test]
    fn larp_asset_matching_accepts_both_naming_schemes() {
        let p = profile("larp-nvidia");
        assert!(p.matches_asset("larp-v1.3.0-windows-FULL.zip", &p.asset_include));
        assert!(p.matches_asset("larp-v1.1.11-windows-nvidia-FULL.zip", &p.asset_include));
        assert!(!p.matches_asset("larp-v1.3.0-linux-linux-FULL.zip", &p.asset_include));
        assert!(!p.matches_asset("larp-v1.3.0-amd-windows-amd-FULL.zip", &p.asset_include));
        assert!(!p.matches_asset("larp-v1.3.0-windows-FULL.zip", &p.update_include));
        assert!(p.matches_asset("larp-v1.3.0-windows-UPDATE.zip", &p.update_include));
    }

    #[test]
    fn revictory_ignores_the_pdb() {
        let p = profile("revictory");
        assert!(p.matches_asset("victory.exe", &p.asset_include));
        assert!(!p.matches_asset("victory.pdb", &p.asset_include));
    }

    #[test]
    fn console_mode_picks_the_right_entry_point() {
        let p = profile("larp-nvidia");
        assert_eq!(p.entry_point("x"), "series-x.cmd");
        assert_eq!(p.entry_point("s"), "series-s.cmd");
        assert_eq!(p.entry_point("off"), "series-x.cmd");
    }

    #[test]
    fn asset_matching_is_shared_by_runners_and_mods() {
        assert!(asset_matches("SomeMod-v2-windows.zip", "windows", "linux"));
        assert!(!asset_matches("SomeMod-v2-linux.zip", "windows", "linux"));
        // '|' separates alternatives, ',' inside one alternative needs every token.
        assert!(asset_matches("a-b-c.zip", "a|b", ""));
        assert!(!asset_matches("a-c.zip", "a,b", ""));
        // An empty include never matches, so a half-filled entry cannot grab anything.
        assert!(!asset_matches("a-b-c.zip", "", ""));
        // Kerosene ships victory and darner builds in the same release.
        assert!(asset_matches(
            "Kerosene-0.11.1-alpha-larp.zip",
            "kerosene,larp",
            "victory,darner"
        ));
        assert!(!asset_matches(
            "Kerosene-0.11.1-alpha-victory-darner.zip",
            "kerosene,larp",
            "victory,darner"
        ));
        // The checksum list names the project but not the larp build.
        assert!(!asset_matches(
            "Kerosene-0.11.1-alpha-SHA256SUMS.txt",
            "kerosene,larp",
            "victory,darner"
        ));
    }
}
