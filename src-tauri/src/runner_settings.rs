use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::catalog;
use crate::state::AppState;
use crate::util;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SettingRow {
    pub section: String,
    pub key: String,
    pub value: String,
    /// Allowed values parsed from the file's own `; Values:` comment (empty = free text).
    pub values: Vec<String>,
    /// First comment line above the key, for the row's tooltip.
    pub help: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RunnerSettings {
    pub options_path: String,
    pub settings_path: String,
    /// options.ini: frame_rate, stream_budget.
    pub options: Vec<SettingRow>,
    /// settings.ini [picture] keys.
    pub picture: Vec<SettingRow>,
    /// settings.ini [layer] keys.
    pub layer: Vec<SettingRow>,
    pub has_settings: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SettingPatch {
    pub file: String,
    pub key: String,
    pub value: String,
}

fn profile(id: &str) -> Result<(), String> {
    catalog::profiles()
        .into_iter()
        .find(|p| p.id == id)
        .map(|_| ())
        .ok_or_else(|| format!("unknown runner {id}"))
}

fn read_ini(path: &Path) -> Option<(String, HashMap<String, String>)> {
    let text = fs::read_to_string(path).ok()?;
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.trim().to_lowercase(), value.trim().to_string());
        }
    }
    Some((text, map))
}

/// The `Values:` comment carries the allowed list, e.g.
/// `; Values: default, off, dlss, fsr, dittosr. Takes effect at once: ...`.
fn parse_values(comment: &str) -> Vec<String> {
    let Some(rest) = comment.split("Values:").nth(1) else {
        return Vec::new();
    };
    let mut list = rest.trim();
    for marker in [". Takes effect", ". LARP_", ". Works", ". The ", ". Each "] {
        if let Some(index) = list.find(marker) {
            list = &list[..index];
        }
    }
    let list = list.trim().trim_end_matches('.');
    if list.contains("a folder") || list.contains(" to ") {
        return Vec::new();
    }
    list.split(',')
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect()
}

/// Parses the sections that hold real settings ([picture] and [layer]), skipping
/// the [untested] block whose controls have no confirmed readers.
fn parse_settings(text: &str) -> (Vec<SettingRow>, Vec<SettingRow>) {
    let mut picture = Vec::new();
    let mut layer = Vec::new();
    let mut section = String::new();
    let mut comments: Vec<String> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_lowercase();
            comments.clear();
            continue;
        }
        if trimmed.starts_with(';') || trimmed.starts_with('#') {
            comments.push(trimmed.trim_start_matches([';', '#']).trim().to_string());
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            comments.clear();
            continue;
        };
        let key = key.trim().to_lowercase();
        let value = value.trim().to_string();

        let values = comments
            .iter()
            .rev()
            .find(|comment| comment.contains("Values:"))
            .map(|comment| parse_values(comment))
            .unwrap_or_default();
        // "0 to 30" and free-form numbers stay text; a list with one range is not a choice.
        let values = if values.len() <= 1 { Vec::new() } else { values };
        let help = comments.first().cloned().unwrap_or_default();

        let row = SettingRow {
            section: section.clone(),
            key,
            value,
            values,
            help,
        };
        match section.as_str() {
            "picture" => picture.push(row),
            "layer" => layer.push(row),
            _ => {}
        }
        comments.clear();
    }

    (picture, layer)
}

fn options_rows(options_path: &Path) -> (Vec<SettingRow>, bool) {
    let exists = options_path.is_file();
    let (_, map) = if exists {
        read_ini(options_path).unwrap_or_default()
    } else {
        (String::new(), HashMap::new())
    };

    let rows = vec![
        SettingRow {
            section: "options.ini".into(),
            key: "frame_rate".into(),
            value: map.get("frame_rate").cloned().unwrap_or_else(|| "default".into()),
            values: vec!["default".into(), "30".into(), "40".into(), "60".into()],
            help: "Frame-rate cap the runner reads at every start.".into(),
        },
        SettingRow {
            section: "options.ini".into(),
            key: "stream_budget".into(),
            value: map.get("stream_budget").cloned().unwrap_or_else(|| "default".into()),
            values: Vec::new(),
            help: "MB of streamed textures; `default` keeps the package value.".into(),
        },
    ];
    (rows, exists)
}

fn settings_path_for(state: &AppState, id: &str) -> PathBuf {
    let install = state.install_dir(id);
    let data = install.join("data");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = fs::read_dir(&data) {
        for entry in entries.flatten() {
            let ini = entry.path().join("settings.ini");
            let Ok(meta) = fs::metadata(&ini) else { continue };
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().map(|(stamp, _)| modified > *stamp).unwrap_or(true) {
                best = Some((modified, ini));
            }
        }
    }
    best.map(|(_, path)| path).unwrap_or_else(|| data.join("<title-id>").join("settings.ini"))
}

fn load(state: &AppState, id: &str) -> RunnerSettings {
    let install = state.install_dir(id);
    let options_path = install.join("options.ini");
    let settings_path = settings_path_for(state, id);
    let (options, _) = options_rows(&options_path);
    let has_settings = settings_path.is_file();
    let (picture, layer) = fs::read_to_string(&settings_path)
        .map(|text| parse_settings(&text))
        .unwrap_or_default();

    RunnerSettings {
        options_path: options_path.to_string_lossy().to_string(),
        settings_path: settings_path.to_string_lossy().to_string(),
        options,
        picture,
        layer,
        has_settings,
    }
}

#[tauri::command]
pub fn read_runner_settings(state: State<'_, AppState>, id: String) -> Result<RunnerSettings, String> {
    profile(&id)?;
    Ok(load(&state, &id))
}

fn check_value(row: &SettingRow, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{} needs a value.", row.key));
    }
    if !row.values.is_empty() && !row.values.iter().any(|allowed| allowed == value) {
        return Err(format!(
            "{} must be one of {}.",
            row.key,
            row.values.join(", ")
        ));
    }
    if row.key == "stream_budget" {
        let lowered = value.to_lowercase();
        if lowered != "default"
            && (value.len() > 7 || !value.chars().all(|c| c.is_ascii_digit()) || value.starts_with('0'))
        {
            return Err("stream_budget is `default` or a number of MB, like 2500.".to_string());
        }
    }
    Ok(())
}

#[tauri::command]
pub fn write_runner_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    patches: Vec<SettingPatch>,
) -> Result<Vec<String>, String> {
    profile(&id)?;
    if state.pid_of(&id).is_some() {
        return Err("Stop the runner before changing its settings.".to_string());
    }
    if state.is_busy(&id) {
        return Err("An install is still running.".to_string());
    }

    let current = load(&state, &id);
    let mut changes = Vec::new();
    for patch in &patches {
        let path = match patch.file.as_str() {
            "options.ini" => PathBuf::from(&current.options_path),
            "settings.ini" => {
                if !current.has_settings {
                    return Err(
                        "settings.ini does not exist yet: launch the game once, then edit these settings."
                            .to_string(),
                    );
                }
                PathBuf::from(&current.settings_path)
            }
            other => return Err(format!("unknown file {other}")),
        };

        let row = current
            .options
            .iter()
            .chain(current.picture.iter())
            .chain(current.layer.iter())
            .find(|row| row.key == patch.key && row.section_matches(&patch.file))
            .ok_or_else(|| format!("{} is not an editable key.", patch.key))?;
        check_value(row, &patch.value)?;

        let content = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let (next, _) = util::set_ini_value(&content, &patch.key, &patch.value);
        if next != content {
            util::atomic_write(&path, next.as_bytes())
                .map_err(|e| format!("write {}: {e}", path.display()))?;
            changes.push(format!("{} = {}", patch.key, patch.value));
        }
    }

    let message = if changes.is_empty() {
        "Settings already matched.".to_string()
    } else {
        format!("Updated: {}", changes.join(", "))
    };
    state.emit_log(&app, &id, &message, "launcher");
    state.launcher_log(&format!("settings written id={id} changes={changes:?}"));
    Ok(changes)
}

impl SettingRow {
    fn section_matches(&self, file: &str) -> bool {
        (file == "options.ini") == (self.section == "options.ini")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_values_lists_out_of_the_comments() {
        assert_eq!(
            parse_values("Upscaler. Values: default, off, dlss, fsr, dittosr. Takes effect at once: the title makes its renderer's resources again."),
            vec!["default", "off", "dlss", "fsr", "dittosr"]
        );
        assert_eq!(
            parse_values("Gamma. Values: default, 0 to 30. Takes effect at once."),
            Vec::<String>::new()
        );
        assert_eq!(
            parse_values("Pipeline cache folder. Values: default, a folder's path. Takes effect at the next start."),
            Vec::<String>::new()
        );
        assert_eq!(
            parse_values("Sharpening. Values: default, off, 0.1, 0.2, 1. Takes effect at once."),
            vec!["default", "off", "0.1", "0.2", "1"]
        );
    }

    #[test]
    fn parses_picture_and_layer_and_skips_untested() {
        let text = "[picture]\n\n; Frame-rate cap.\n; Values: default, 30, 40, 60. Takes effect at once.\nframe_rate = 60\n\n; Texture detail.\n; Values: default, full, 1 level down, 2 levels down. Takes effect at once.\ntexture_detail = default\n\n[untested]\nwater_quality = default\n\n[layer]\n; Values: default (off), off, on.\nkeep_graphics_pipelines = off\n";

        let (picture, layer) = parse_settings(text);
        assert_eq!(picture.len(), 2);
        assert_eq!(picture[0].key, "frame_rate");
        assert_eq!(picture[0].values, ["default", "30", "40", "60"]);
        assert_eq!(picture[1].key, "texture_detail");
        assert_eq!(picture[1].value, "default");
        assert_eq!(layer.len(), 1);
        assert_eq!(layer[0].key, "keep_graphics_pipelines");
        assert!(picture.iter().all(|row| row.key != "water_quality"));
    }

    #[test]
    fn rejects_values_outside_the_allowed_list() {
        let row = SettingRow {
            section: "picture".into(),
            key: "upscaler".into(),
            value: "dlss".into(),
            values: vec!["default".into(), "off".into(), "dlss".into(), "fsr".into()],
            help: String::new(),
        };
        assert!(check_value(&row, "fsr").is_ok());
        assert!(check_value(&row, "vulkan").is_err());

        let budget = SettingRow {
            section: "options.ini".into(),
            key: "stream_budget".into(),
            value: "default".into(),
            values: Vec::new(),
            help: String::new(),
        };
        assert!(check_value(&budget, "2500").is_ok());
        assert!(check_value(&budget, "default").is_ok());
        assert!(check_value(&budget, "lots").is_err());
        assert!(check_value(&budget, "02500").is_err());
    }
}
