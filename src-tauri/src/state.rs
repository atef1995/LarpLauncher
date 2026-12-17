use crate::config::{Config, RunnerRecord};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub runner_id: String,
    pub line: String,
    pub stream: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub runner_id: String,
    pub phase: String,
    pub received: u64,
    pub total: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusEvent {
    pub runner_id: String,
    pub state: String,
    pub error: Option<String>,
}

/// Pointer that tells a fresh start where the launcher's data folder went.
#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Location {
    pub root: String,
}

#[derive(Default, Clone)]
pub struct Runtime {
    /// idle | installing | updating | building | running | error
    pub state: String,
    pub error: Option<String>,
    pub pid: Option<u32>,
    pub busy: bool,
    pub cancel: Option<tokio_util::sync::CancellationToken>,
    /// True when the user pressed Stop, so the non-zero exit is not a crash.
    pub user_stopped: bool,
}

pub struct AppState {
    pub root: PathBuf,
    /// Where runners/ and downloads/ live (may be on another drive).
    pub data_root: Mutex<PathBuf>,
    pub client: reqwest::Client,
    /// Cache + token gate for every api.github.com read (see `github.rs`).
    pub github: crate::github::Github,
    pub config: Mutex<Config>,
    pub records: Mutex<HashMap<String, RunnerRecord>>,
    pub runtime: Mutex<HashMap<String, Runtime>>,
}

impl AppState {
    pub fn init() -> Result<Self, String> {
        // LARP_HOME isolates a test run (or a portable copy) from the real
        // %LOCALAPPDATA%\LarpLauncher without changing any other path.
        let base = match std::env::var_os("LARP_HOME") {
            Some(home) => PathBuf::from(home),
            None => std::env::var("LOCALAPPDATA")
                .map(PathBuf::from)
                .map_err(|_| "LOCALAPPDATA is not set".to_string())?,
        };
        let root = base.join("LarpLauncher");

        // Everything (config, state, logs, runners, downloads) lives under the
        // data folder. A small pointer in AppData tells a fresh start where that
        // is; without one we fall back to the legacy layout (AppData root) or the
        // dataRoot recorded in an older config.
        let pointer = load_json::<Location>(&root.join("location.json"))
            .map(|location| crate::util::clean_windows_path(Path::new(location.root.trim())))
            .filter(|path| path.is_dir());
        let legacy_config = load_json::<Config>(&root.join("config.json"))
            .or_else(|| load_json::<Config>(&root.join("config.json").with_extension("tmp")));

        let data_root = match &pointer {
            Some(path) => path.clone(),
            None => match legacy_config.as_ref() {
                Some(config) if !config.data_root.trim().is_empty() => crate::util::clean_windows_path(
                    Path::new(config.data_root.trim()),
                ),
                _ => root.clone(),
            },
        };

        let config_path = data_root.join("config.json");
        let config = load_json::<Config>(&config_path)
            .or_else(|| load_json::<Config>(&config_path.with_extension("tmp")))
            .or(legacy_config)
            .unwrap_or_default();

        for dir in [
            root.clone(),
            data_root.clone(),
            data_root.join("logs"),
            data_root.join("runners"),
            data_root.join("downloads"),
        ] {
            std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        let records: HashMap<String, RunnerRecord> = load_json(&data_root.join("state.json"))
            .or_else(|| load_json(&root.join("state.json")))
            .unwrap_or_default();

        // A folder moved by an older build holds only runners/downloads. Bring
        // the settings, records and logs over once and write the pointer.
        if data_root != root {
            let config_path = data_root.join("config.json");
            if !config_path.exists() {
                if let Ok(json) = serde_json::to_vec_pretty(&config) {
                    let _ = crate::util::atomic_write(&config_path, &json);
                }
            }
            let records_path = data_root.join("state.json");
            if !records_path.exists() {
                if let Ok(json) = std::fs::read(root.join("state.json")) {
                    if crate::util::atomic_write(&records_path, &json).is_ok() {
                        let _ = std::fs::remove_file(root.join("state.json"));
                    }
                }
            }
            let logs_empty = std::fs::read_dir(data_root.join("logs"))
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(true);
            if logs_empty {
                if let Ok(entries) = std::fs::read_dir(root.join("logs")) {
                    for entry in entries.flatten() {
                        let _ = std::fs::rename(
                            entry.path(),
                            data_root.join("logs").join(entry.file_name()),
                        );
                    }
                }
            }
            let pointer = root.join("location.json");
            if !pointer.exists() {
                let location = Location {
                    root: data_root.to_string_lossy().to_string(),
                };
                if let Ok(json) = serde_json::to_vec_pretty(&location) {
                    let _ = crate::util::atomic_write(&pointer, &json);
                }
            }
        }

        let client = reqwest::Client::builder()
            .user_agent(concat!("LarpLauncher/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(20))
            .timeout(std::time::Duration::from_secs(60 * 30))
            .build()
            .map_err(|e| format!("http client: {e}"))?;

        Ok(Self {
            root,
            data_root: Mutex::new(data_root),
            client,
            github: crate::github::Github::new(),
            config: Mutex::new(config),
            records: Mutex::new(records),
            runtime: Mutex::new(HashMap::new()),
        })
    }

    pub fn data_root(&self) -> PathBuf {
        self.data_root
            .lock()
            .map(|path| path.clone())
            .unwrap_or_else(|_| self.root.clone())
    }

    pub fn set_data_root(&self, path: PathBuf) {
        if let Ok(mut guard) = self.data_root.lock() {
            *guard = path;
        }
    }

    pub fn runners_dir(&self) -> PathBuf {
        self.data_root().join("runners")
    }
    pub fn downloads_dir(&self) -> PathBuf {
        self.data_root().join("downloads")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.data_root().join("logs")
    }
    /// Where the pointer to a relocated data folder lives (always in AppData).
    pub fn location_path(&self) -> PathBuf {
        self.root.join("location.json")
    }
    pub fn install_dir(&self, id: &str) -> PathBuf {
        let custom = self.record(id).install_dir;
        if custom.trim().is_empty() {
            self.runners_dir().join(id)
        } else {
            crate::util::clean_windows_path(Path::new(custom.trim()))
        }
    }
    pub fn runner_log_path(&self, id: &str) -> PathBuf {
        self.logs_dir().join(format!("runner-{id}.log"))
    }

    pub fn config_snapshot(&self) -> Config {
        self.config.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// A JSON document from api.github.com: cached, ETag-revalidated, and
    /// authenticated when the user pasted a token in Settings.
    pub async fn github_json(&self, url: &str) -> Result<String, crate::github::GhError> {
        let token = self.config_snapshot().github_token;
        self.github.get_json(&self.client, url, Some(&token)).await
    }

    pub fn save_config(&self) -> Result<(), String> {
        let cfg = self.config_snapshot();
        let json = serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?;
        crate::util::atomic_write(&self.data_root().join("config.json"), &json)
            .map_err(|e| format!("save config: {e}"))
    }

    pub fn record(&self, id: &str) -> RunnerRecord {
        self.records
            .lock()
            .ok()
            .and_then(|m| m.get(id).cloned())
            .unwrap_or_default()
    }

    pub fn set_record(&self, id: &str, record: RunnerRecord) -> Result<(), String> {
        {
            let mut map = self.records.lock().map_err(|_| "state lock poisoned".to_string())?;
            map.insert(id.to_string(), record);
        }
        let json = {
            let map = self.records.lock().map_err(|_| "state lock poisoned".to_string())?;
            serde_json::to_vec_pretty(&*map).map_err(|e| e.to_string())?
        };
        crate::util::atomic_write(&self.data_root().join("state.json"), &json)
            .map_err(|e| format!("save state: {e}"))
    }

    pub fn clear_record(&self, id: &str) -> Result<(), String> {
        {
            let mut map = self.records.lock().map_err(|_| "state lock poisoned".to_string())?;
            map.remove(id);
        }
        let json = {
            let map = self.records.lock().map_err(|_| "state lock poisoned".to_string())?;
            serde_json::to_vec_pretty(&*map).map_err(|e| e.to_string())?
        };
        crate::util::atomic_write(&self.data_root().join("state.json"), &json)
            .map_err(|e| format!("save state: {e}"))
    }

    pub fn state_of(&self, id: &str) -> String {
        self.runtime
            .lock()
            .ok()
            .and_then(|m| m.get(id).map(|r| r.state.clone()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "idle".to_string())
    }

    pub fn error_of(&self, id: &str) -> Option<String> {
        self.runtime.lock().ok().and_then(|m| m.get(id).and_then(|r| r.error.clone()))
    }

    pub fn pid_of(&self, id: &str) -> Option<u32> {
        self.runtime.lock().ok().and_then(|m| m.get(id).and_then(|r| r.pid))
    }

    pub fn is_busy(&self, id: &str) -> bool {
        self.runtime.lock().map(|m| m.get(id).map(|r| r.busy).unwrap_or(false)).unwrap_or(false)
    }

    pub fn begin(&self, id: &str, state: &str) -> Result<tokio_util::sync::CancellationToken, String> {
        let token = tokio_util::sync::CancellationToken::new();
        let mut map = self.runtime.lock().map_err(|_| "runtime lock poisoned".to_string())?;
        if map.get(id).map(|r| r.busy).unwrap_or(false) {
            return Err("another operation is already running".to_string());
        }
        let entry = map.entry(id.to_string()).or_default();
        entry.busy = true;
        entry.state = state.to_string();
        entry.error = None;
        entry.cancel = Some(token.clone());
        Ok(token)
    }

    pub fn finish(&self, app: &AppHandle, id: &str, state: &str, error: Option<String>) {
        if let Ok(mut map) = self.runtime.lock() {
            let entry = map.entry(id.to_string()).or_default();
            entry.busy = false;
            entry.cancel = None;
            entry.state = state.to_string();
            entry.error = error.clone();
        }
        let payload = StatusEvent {
            runner_id: id.to_string(),
            state: state.to_string(),
            error,
        };
        let _ = app.emit("runner-status", payload);
    }

    /// Emits a state change without touching the busy flag (used for running/idle).
    pub fn announce(&self, app: &AppHandle, id: &str, state: &str) {
        if let Ok(mut map) = self.runtime.lock() {
            let entry = map.entry(id.to_string()).or_default();
            entry.state = state.to_string();
            if state != "error" {
                entry.error = None;
            }
        }
        let payload = StatusEvent {
            runner_id: id.to_string(),
            state: state.to_string(),
            error: None,
        };
        let _ = app.emit("runner-status", payload);
    }

    pub fn set_pid(&self, id: &str, pid: Option<u32>) {
        if let Ok(mut map) = self.runtime.lock() {
            let entry = map.entry(id.to_string()).or_default();
            entry.pid = pid;
            if pid.is_some() {
                // A fresh launch clears any earlier Stop request.
                entry.user_stopped = false;
            } else {
                entry.state = "idle".to_string();
            }
        }
    }

    pub fn mark_stopped(&self, id: &str) {
        if let Ok(mut map) = self.runtime.lock() {
            map.entry(id.to_string()).or_default().user_stopped = true;
        }
    }

    /// Reads and clears the Stop flag, so a deliberate stop never shows as a crash.
    pub fn take_stopped(&self, id: &str) -> bool {
        self.runtime
            .lock()
            .ok()
            .and_then(|mut map| map.get_mut(id).map(|entry| std::mem::replace(&mut entry.user_stopped, false)))
            .unwrap_or(false)
    }

    pub fn emit_log(&self, app: &AppHandle, id: &str, line: &str, stream: &str) {
        let clean = crate::util::strip_ansi(line);
        if clean.trim().is_empty() {
            return;
        }
        // Keep a per-runner log on disk so the UI can restore it after a page switch.
        let path = self.runner_log_path(id);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{clean}");
        }
        let payload = LogLine {
            runner_id: id.to_string(),
            line: clean,
            stream: stream.to_string(),
        };
        let _ = app.emit("log", payload);
    }

    pub fn emit_progress(&self, app: &AppHandle, id: &str, phase: &str, received: u64, total: u64) {
        let payload = Progress {
            runner_id: id.to_string(),
            phase: phase.to_string(),
            received,
            total,
        };
        let _ = app.emit("progress", payload);
    }

    /// Appends to the launcher's own log, rotating at 4 MB.
    pub fn launcher_log(&self, message: &str) {
        let path = self.logs_dir().join("launcher.log");
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let line = format!("[{stamp}] {message}\n");
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > 4 * 1024 * 1024 {
                let _ = std::fs::rename(&path, self.logs_dir().join("launcher.1.log"));
            }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

fn load_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Option<T> {
    let raw = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<T>(&raw) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("{} is unreadable ({e}); using defaults", path.display());
            let _ = std::fs::rename(path, path.with_extension("corrupt"));
            None
        }
    }
}
