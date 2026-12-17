use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EnvRow {
    pub name: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// The game folder the runner is pointed at.
    pub game_dir: String,
    /// The game executable the runner starts.
    pub game_exe: String,
    /// "x" (Series X / 4K), "s" (Series S / 1080p) or "off" (runner default).
    pub console_mode: String,
    /// "nvidia" or "amd": which recommended environment a runner gets.
    pub gpu: String,
    /// Check GitHub for new releases when the launcher opens.
    pub auto_check_updates: bool,
    /// Extra environment variables applied to every launch (user wins over runner defaults).
    pub env_overrides: Vec<EnvRow>,
    /// Extra command-line arguments appended to every launch.
    pub extra_args: String,
    /// Runner shown as Quick Play on Home.
    pub selected_runner: String,
    /// Where runners/downloads live. Empty = %LOCALAPPDATA%\LarpLauncher.
    pub data_root: String,
    /// Remembered parent folder for custom installs. Empty = the data folder.
    pub install_parent: String,
    /// Disable the small UI transitions (accessibility).
    pub reduced_motion: bool,
    /// The first-run tour was finished or skipped.
    pub onboarding_done: bool,
    /// Optional GitHub personal access token (no scopes needed for public
    /// repositories). Raises the API budget from 60 to 5 000 requests an hour.
    pub github_token: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            game_dir: String::new(),
            game_exe: String::new(),
            console_mode: "x".to_string(),
            gpu: "nvidia".to_string(),
            auto_check_updates: true,
            env_overrides: Vec::new(),
            extra_args: String::new(),
            selected_runner: String::new(),
            data_root: String::new(),
            install_parent: String::new(),
            reduced_motion: false,
            onboarding_done: false,
            github_token: String::new(),
        }
    }
}

/// Partial update sent from the UI. Anything left as None keeps its old value.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsPatch {
    pub game_dir: Option<String>,
    pub game_exe: Option<String>,
    pub console_mode: Option<String>,
    pub gpu: Option<String>,
    pub auto_check_updates: Option<bool>,
    pub env_overrides: Option<Vec<EnvRow>>,
    pub extra_args: Option<String>,
    pub selected_runner: Option<String>,
    pub reduced_motion: Option<bool>,
    pub onboarding_done: Option<bool>,
    pub github_token: Option<String>,
}

impl Config {
    pub fn apply(&mut self, patch: SettingsPatch) {
        if let Some(v) = patch.game_dir {
            self.game_dir = v;
        }
        if let Some(v) = patch.game_exe {
            self.game_exe = v;
        }
        if let Some(v) = patch.console_mode {
            if matches!(v.as_str(), "x" | "s" | "off") {
                self.console_mode = v;
            }
        }
        if let Some(v) = patch.gpu {
            if matches!(v.as_str(), "nvidia" | "amd") {
                self.gpu = v;
            }
        }
        if let Some(v) = patch.auto_check_updates {
            self.auto_check_updates = v;
        }
        if let Some(v) = patch.env_overrides {
            self.env_overrides = v
                .into_iter()
                .filter(|r| !r.name.trim().is_empty())
                .map(|r| EnvRow {
                    name: r.name.trim().to_string(),
                    value: r.value,
                })
                .collect();
        }
        if let Some(v) = patch.extra_args {
            self.extra_args = v;
        }
        if let Some(v) = patch.selected_runner {
            self.selected_runner = v;
        }
        if let Some(v) = patch.reduced_motion {
            self.reduced_motion = v;
        }
        if let Some(v) = patch.onboarding_done {
            self.onboarding_done = v;
        }
        if let Some(v) = patch.github_token {
            self.github_token = v.trim().to_string();
        }
    }
}

/// What the launcher remembers about one installed runner.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RunnerRecord {
    pub tag: String,
    pub installed_at: String,
    pub source: String,
    pub exe_rel: String,
    /// Set when the runner lives outside the launcher's data folder (adopted in place).
    pub install_dir: String,
}
