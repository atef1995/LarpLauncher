use crate::state::AppState;
use serde::Serialize;
use std::fmt::Write as _;
use std::path::Path;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CrashReport {
    pub runner_id: String,
    pub runner_name: String,
    pub code: i64,
    pub code_hex: String,
    pub title: String,
    pub summary: String,
    pub causes: Vec<String>,
    pub actions: Vec<String>,
    pub log_tail: Vec<String>,
    pub at: String,
    pub report_path: String,
}

fn push_unique(list: &mut Vec<String>, value: impl Into<String>) {
    let value = value.into();
    if !list.iter().any(|item| item == &value) {
        list.push(value);
    }
}

/// True when one line contains every needle. Tokens from different lines must
/// never be combined: a "shader-replace" line plus an unrelated "error" line is
/// not a shader compile failure, and advising a cache wipe for it is noise.
fn any_line(lines: &[String], needles: &[&str]) -> bool {
    lines.iter().any(|line| {
        let lower = line.to_ascii_lowercase();
        needles.iter().all(|needle| lower.contains(needle))
    })
}

struct Diagnosis {
    title: &'static str,
    summary: &'static str,
    causes: Vec<&'static str>,
    actions: Vec<&'static str>,
}

fn diagnose(bits: u32) -> Diagnosis {
    match bits {
        0xC000_0005 => Diagnosis {
            title: "Access violation (0xC0000005)",
            summary: "The runner read or wrote memory it does not own. That is usually a bad pointer inside the game or an injected module, not a hardware fault.",
            causes: vec![
                "A mod, overlay or injector hooking the game",
                "A bad shader/pipeline blob being loaded",
                "A stale or partially updated runner install",
            ],
            actions: vec![
                "Turn off overlays (NVIDIA/AMD/Discord/RTSS) and retry",
                "Reinstall the runner (full download) to rule out a broken build",
                "Clear the shader cache and start once more",
                "If it only happens with mods, remove them one at a time",
            ],
        },
        0x887A_0005 => Diagnosis {
            title: "GPU device removed (0x887A0005)",
            summary: "Windows reset the graphics device. Below 12 GB this is almost always VRAM pressure; otherwise it is the driver, the shader heap, or system commit headroom.",
            causes: vec![
                "VRAM budget exhausted (the log's last \"card's own in use\" line says how close)",
                "NVIDIA shader heap too small (the driver default is 512 MB)",
                "Page file too small / Windows commit headroom low",
                "GPU driver timeout (TDR), an unstable overclock, or Windows 10 without the D3D12 Agility SDK",
            ],
            actions: vec![
                "Read the VRAM line below: at 94% or more, drop texture_detail one level, then stream_budget by ~300 MB, then resolution",
                "Raise the shader heap: bin\\larp.exe nv-profile --mb 1024 on 8–10 GB, --mb 2048 on 12 GB+ (as administrator)",
                "Add LARP_D3D12_DRED=1 to the runner's user.env and reproduce, so the report names the faulting command",
                "Turn on HAGS and give the page file room; the title commits more than RAM",
                "Remove GPU overclocks, and frame generation if it repeats below 90% VRAM",
            ],
        },
        0x887A_0006 => Diagnosis {
            title: "GPU hang (0x887A0006)",
            summary: "The GPU stopped responding while the runner was waiting for it. Long shader/pipeline work, an unstable clock, or a bad driver can all cause this.",
            causes: vec![
                "A shader/pipeline compile that never finishes",
                "Unstable GPU clocks or power limits",
                "Driver bug triggered by a specific pipeline",
            ],
            actions: vec![
                "Clear the shader cache so pipelines are rebuilt cleanly",
                "Remove GPU overclocks and retry",
                "Try Series S (smaller budgets, fewer pipelines)",
                "Update the GPU driver if it repeats",
            ],
        },
        0x887A_0007 => Diagnosis {
            title: "GPU device reset (0x887A0007)",
            summary: "The driver reset the device after an internal error. Data from the GPU is lost and the frame cannot be recovered.",
            causes: vec!["Driver internal error", "Unstable clocks", "Overheating or power delivery"],
            actions: vec![
                "Restart the game; if it repeats, update the driver",
                "Check GPU temperatures and remove overclocks",
                "Lower the console profile to Series S",
            ],
        },
        0xC000_0409 => Diagnosis {
            title: "Stack buffer overrun (0xC0000409)",
            summary: "A fail-fast abort: the game detected corrupted memory or an invalid state and stopped itself on purpose.",
            causes: vec![
                "Call stack corruption from a hook or mod",
                "A corrupted file in the runner install",
                "A genuine bug in the runner build",
            ],
            actions: vec![
                "Turn off overlays and mods, then retry",
                "Reinstall the runner (full) to restore clean files",
                "Report the crash with this log if it persists",
            ],
        },
        0xC000_0374 => Diagnosis {
            title: "Heap corruption (0xC0000374)",
            summary: "The heap was written past its bounds. Something in-process corrupted memory.",
            causes: vec!["A mod or injector", "A corrupted runner file", "Runner bug"],
            actions: vec![
                "Remove mods/overlays and retry",
                "Reinstall the runner",
                "Capture the log if it repeats without mods",
            ],
        },
        0xC000_001D => Diagnosis {
            title: "Illegal instruction (0xC000001D)",
            summary: "The binary used a CPU instruction this processor does not support.",
            causes: vec!["The build targets a newer CPU feature set", "A binary built for the wrong architecture"],
            actions: vec![
                "Use the official prebuilt release for this CPU",
                "If you built from source, build for this machine's CPU instead of -C target-cpu=native on another PC",
            ],
        },
        0xC000_0135 => Diagnosis {
            title: "Missing DLL (0xC0000135)",
            summary: "A required DLL was not found when the runner started.",
            causes: vec![
                "Visual C++ runtime is not installed",
                "D3D12 Agility SDK files are missing next to larp.exe",
                "The install is incomplete",
            ],
            actions: vec![
                "Install the Visual C++ 2015-2022 x64 runtime",
                "Reinstall the runner so bundled DLLs are restored",
                "On Windows 10, make sure the D3D12 folder ships next to larp.exe",
            ],
        },
        0xC000_007B => Diagnosis {
            title: "Bad image (0xC000007B)",
            summary: "A 32-bit DLL was loaded into the 64-bit runner (or the reverse), so Windows rejected it.",
            causes: vec!["A wrong-architecture DLL in the install or system path", "A stale copy of a dependency"],
            actions: vec![
                "Reinstall the runner",
                "Remove third-party DLLs dropped into the runner folder",
            ],
        },
        0xC000_0006 => Diagnosis {
            title: "In-page I/O error (0xC0000006)",
            summary: "Windows could not read memory that had to be paged back in from disk.",
            causes: vec!["Disk or network-drive errors", "Antivirus locking game files", "Failing storage"],
            actions: vec![
                "Keep the game and runner on a local disk, not a network share",
                "Check the disk health and exclude the game folder from real-time scanning",
                "Retry after closing other heavy I/O apps",
            ],
        },
        0xE06D_7363 => Diagnosis {
            title: "Unhandled C++ exception (0xE06D7363)",
            summary: "A C++ exception reached the top of the process and terminated it.",
            causes: vec!["A file the runner needed was missing or invalid", "Runner bug"],
            actions: vec![
                "Open the log: the exception message is usually the last line",
                "Reinstall the runner",
            ],
        },
        9009 => Diagnosis {
            title: "Command not found (9009)",
            summary: "The launcher script could not find the program it tried to run.",
            causes: vec!["The install is incomplete", "larp.exe is missing from bin\\"],
            actions: vec!["Reinstall the runner (full download)"],
        },
        0xFFFF_FFFF => Diagnosis {
            title: "Runner exited with -1",
            summary: "The wrapper script failed before the game could report a real exit code.",
            causes: vec!["PowerShell script error", "The install is incomplete"],
            actions: vec!["Open the log, reinstall if it repeats"],
        },
        1 => Diagnosis {
            title: "Runner exited with code 1",
            summary: "The runner reported a generic failure. Its own log almost always names the cause on the last lines.",
            causes: vec!["A configuration problem (game folder, options.ini)", "A missing file", "The game failed to start"],
            actions: vec![
                "Read the last lines of the log below",
                "Check the game folder and executable in Settings",
            ],
        },
        _ => Diagnosis {
            title: "Runner crashed",
            summary: "The runner stopped with a non-zero exit code. The log below usually contains the real reason.",
            causes: vec!["See the log tail for the failing subsystem"],
            actions: vec![
                "Read the log tail below",
                "Try the Series S profile",
                "Reinstall the runner if it repeats",
            ],
        },
    }
}

pub fn analyze(
    runner_id: &str,
    runner_name: &str,
    code: i64,
    log_tail: Vec<String>,
) -> CrashReport {
    let bits = code as u32;
    let base = diagnose(bits);
    let mut causes: Vec<String> = base.causes.into_iter().map(str::to_string).collect();
    let mut actions: Vec<String> = base.actions.into_iter().map(str::to_string).collect();

    let lower = log_tail.join("\n").to_ascii_lowercase();
    if lower.contains("device_removed") || lower.contains("device removed") {
        push_unique(&mut causes, "The log shows DXGI_ERROR_DEVICE_REMOVED");
        push_unique(&mut actions, "Update the GPU driver before changing anything else");
    }
    if lower.contains("device_hung") || lower.contains("device hung") {
        push_unique(&mut causes, "The log shows DXGI_ERROR_DEVICE_HUNG");
    }
    let shader_compile = any_line(&log_tail, &["shader", "compile"])
        || any_line(&log_tail, &["pipeline", "error"])
        || any_line(&log_tail, &["pipeline", "fail"])
        || any_line(&log_tail, &["permutation", "error"]);
    let has_cache_action = actions
        .iter()
        .any(|action| action.to_ascii_lowercase().contains("cache"));
    if !has_cache_action && shader_compile {
        push_unique(
            &mut actions,
            "Clear the shader cache only because the log shows a shader compile error",
        );
    }
    if lower.contains("commit headroom") {
        push_unique(&mut causes, "Windows commit headroom is low (page file too small)");
        push_unique(&mut actions, "Set the page file to system-managed, or about twice your RAM");
    }
    if lower.contains("keep_graphics_pipelines") || lower.contains("resident graphics pipelines") {
        push_unique(&mut causes, "keep_graphics_pipelines is on with limited RAM");
        push_unique(&mut actions, "Set keep_graphics_pipelines = off below 64 GB of RAM");
    }
    if lower.contains("0xbad00001") || lower.contains("featurenotsupported") {
        push_unique(&mut causes, "DLSS frame generation is not supported on this card by the default path");
        push_unique(&mut actions, "Use the layer's MVFG at 2x, or set up Streamline + the unlocker (guide §5)");
    }
    if lower.contains("0xbad00004") {
        push_unique(&mut causes, "The DLSS-G unlocker is breaking the DLSS upscaler");
        push_unique(&mut actions, "Move the upscaler to FSR and keep frame generation running");
    }
    if lower.contains("frame rate over 100.00ms") {
        push_unique(&mut causes, "The base frame time is too slow for frame generation");
        push_unique(&mut actions, "Lower the frame-generation multiplier to 2x or turn it off");
    }
    if any_line(&log_tail, &["shader heap"]) {
        if !actions.iter().any(|action| action.to_ascii_lowercase().contains("shader heap")) {
            push_unique(&mut actions, "Raise the NVIDIA shader heap with bin\\larp.exe nv-profile --mb 1024 or 2048");
        }
    }
    if lower.contains("out of memory") || lower.contains("out_of_memory") {
        push_unique(&mut causes, "The log reports running out of memory");
        push_unique(&mut actions, "Close other apps and use the Series S profile");
    }
    if lower.contains("no game-dir") || (lower.contains("game-dir.txt") && lower.contains("not")) {
        push_unique(&mut causes, "The game folder is not configured properly");
        push_unique(&mut actions, "Set the game folder in Settings, then launch again");
    }
    if lower.contains("options.ini") && lower.contains("not an option") {
        push_unique(&mut causes, "options.ini contains an option the build does not accept");
        push_unique(&mut actions, "Remove the invalid line from options.ini in the runner folder");
    }
    if lower.contains("sm 0x65") || lower.contains("shader model 0x65") {
        push_unique(&mut causes, "The runner needs the D3D12 Agility SDK (shown as SM 0x65)");
        push_unique(&mut actions, "Reinstall the FULL package so the D3D12 folder is restored");
    }
    if shader_compile {
        push_unique(&mut causes, "Shader/pipeline compilation failed");
        push_unique(&mut actions, "Clear the shader cache and let it rebuild");
    }
    if any_line(&log_tail, &["d3d12serializeversionedrootsignature"]) {
        push_unique(
            &mut causes,
            "The title's D3D12 root signature failed to serialize — the D3D12 Agility runtime is missing or mismatched",
        );
        push_unique(
            &mut actions,
            "Install the runner's runtimes (VODKA: card menu → Install runtimes), then launch again",
        );
    }
    if any_line(&log_tail, &["sdl3.dll not loaded"]) || any_line(&log_tail, &["sdl3", "could not be found"]) {
        push_unique(
            &mut causes,
            "SDL3.dll is missing, so pads fall back to XInput and the runtime may fail later",
        );
        push_unique(
            &mut actions,
            "Run the runner's runtime download (VODKA: card menu → Install runtimes) to fetch SDL3",
        );
    }
    if any_line(&log_tail, &["refused dll"]) {
        push_unique(&mut causes, "A host DLL was refused by the runner's policy");
    }
    if lower.contains("access is denied") || lower.contains("permission denied") {
        push_unique(&mut causes, "A file was locked or access was denied");
        push_unique(&mut actions, "Close the game and launchers, then retry; check antivirus exclusions");
    }

    // The guide's measured failure mode: a device removal below 12 GB is memory.
    // The runner logs "card's own in use NNNN MB of a budget of NNNN MB" each second.
    if let Some((used, budget, pct)) = vram_pressure(&log_tail) {
        push_unique(
            &mut causes,
            format!("GPU memory at {pct}% of the budget ({used} of {budget} MB)"),
        );
        if pct >= 94 {
            actions.insert(
                0,
                "VRAM is the limit: drop texture_detail one level, then stream_budget by ~300 MB, then resolution".to_string(),
            );
            // The generic versions of the same advice, and the driver-first hint,
            // are redundant once the budget is provably the limit.
            actions.retain(|action| !action.starts_with("Read the VRAM line below"));
            actions.retain(|action| !action.starts_with("Update the GPU driver before changing anything else"));
        } else if pct < 90 {
            push_unique(&mut causes, "GPU memory was NOT the limit");
            push_unique(
                &mut actions,
                "Work the crash checklist: shader heap, DRED, page file, then frame generation",
            );
        }
    }

    CrashReport {
        runner_id: runner_id.to_string(),
        runner_name: runner_name.to_string(),
        code,
        code_hex: format!("0x{:08X}", bits),
        title: base.title.to_string(),
        summary: base.summary.to_string(),
        causes,
        actions,
        log_tail,
        at: crate::util::now_iso(),
        report_path: String::new(),
    }
}

/// Finds the last "card's own in use N MB of a budget of N MB" line.
pub fn vram_pressure(lines: &[String]) -> Option<(u64, u64, u32)> {
    let mut found = None;
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if lower.contains("in use") && lower.contains("budget") {
            let numbers: Vec<u64> = line
                .split(|c: char| !c.is_ascii_digit())
                .filter(|part| !part.is_empty())
                .filter_map(|part| part.parse().ok())
                .collect();
            if numbers.len() >= 2 {
                let used = numbers[numbers.len() - 2];
                let budget = numbers[numbers.len() - 1];
                if budget > 0 {
                    let pct = ((used as f64 / budget as f64) * 100.0).round() as u32;
                    found = Some((used, budget, pct));
                }
            }
        }
    }
    found
}

pub fn read_tail(path: &Path, max: usize) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max);
    lines[start..]
        .iter()
        .map(|line| crate::util::strip_ansi(line))
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            if line.chars().count() > 400 {
                format!("{}…", line.chars().take(400).collect::<String>())
            } else {
                line
            }
        })
        .collect()
}

pub fn write_report(st: &AppState, report: &mut CrashReport) -> Option<String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let path = st
        .logs_dir()
        .join(format!("crash-{}-{stamp}.txt", report.runner_id));
    let mut text = String::new();
    let _ = writeln!(text, "Larp Launcher crash report");
    let _ = writeln!(text, "Runner : {} ({})", report.runner_name, report.runner_id);
    let _ = writeln!(text, "Code   : {} ({}), {}", report.code_hex, report.code, report.at);
    let _ = writeln!(text, "Result : {}", report.title);
    let _ = writeln!(text, "\n{}", report.summary);
    let _ = writeln!(text, "\nLikely causes:");
    for cause in &report.causes {
        let _ = writeln!(text, "  - {cause}");
    }
    let _ = writeln!(text, "\nSuggested actions:");
    for action in &report.actions {
        let _ = writeln!(text, "  - {action}");
    }
    let _ = writeln!(text, "\nLog tail:");
    for line in &report.log_tail {
        let _ = writeln!(text, "  {line}");
    }
    std::fs::write(&path, text).ok()?;
    Some(path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_removed_is_classified_with_gpu_advice() {
        let report = analyze("larp-nvidia", "LarpCity", 0x887A_0005u32 as i64, vec![]);
        assert!(report.title.contains("device removed"));
        assert!(report.actions.iter().any(|a| a.contains("shader heap")));
        // Clearing the cache does not fix a device removal (SETTINGS-GUIDE §8).
        assert!(!report.actions.iter().any(|a| a.to_lowercase().contains("cache")));
        assert_eq!(report.code_hex, "0x887A0005");
    }

    #[test]
    fn log_signals_add_causes_and_actions() {
        let tail = vec![
            "error: DXGI_ERROR_DEVICE_REMOVED".to_string(),
            "options.ini: not an option: game_dir".to_string(),
        ];
        let report = analyze("larp-nvidia", "LarpCity", 1, tail);
        assert!(report.causes.iter().any(|c| c.contains("DXGI_ERROR_DEVICE_REMOVED")));
        assert!(report.causes.iter().any(|c| c.contains("options.ini")));
        assert!(report.actions.iter().any(|a| a.contains("options.ini")));
    }

    #[test]
    fn a_root_signature_failure_does_not_blame_a_shader_cache() {
        let tail = vec![
            "INFO larp_gpu::shader_replace: shader replacements: folder read refused=0".to_string(),
            "title: Unexpected internal Failure: D3D12SerializeVersionedRootSignature(&desc, &pRootSignatureBlob, nullptr)".to_string(),
            "WARN larp_hle::modules::gameinput: host pads: SDL3.dll not loaded from B:\\Vodka\\SDL3.dll (The specified module could not be found.)".to_string(),
        ];
        let report = analyze("vodka", "VODKA", 0xE06D_7363u32 as i64, tail);
        assert!(report.causes.iter().any(|c| c.contains("root signature")));
        assert!(report.actions.iter().any(|a| a.contains("Install runtimes")));
        assert!(!report
            .actions
            .iter()
            .any(|a| a.to_lowercase().contains("clear the shader cache")));
        assert!(!report
            .causes
            .iter()
            .any(|c| c.contains("Shader/pipeline compilation failed")));
    }

    #[test]
    fn unknown_codes_still_get_a_report() {
        let report = analyze("x", "X", 42, vec![]);
        assert_eq!(report.code_hex, "0x0000002A");
        assert!(!report.actions.is_empty());
    }

    #[test]
    fn reads_vram_pressure_from_the_runner_log() {
        let tail = vec![
            "INFO card's own in use 4968 MB of a budget of 7250 MB".to_string(),
            "INFO card's own in use 7225 MB of a budget of 7080 MB".to_string(),
        ];
        let (used, budget, pct) = vram_pressure(&tail).expect("vram line");
        assert_eq!((used, budget), (7225, 7080));
        assert!(pct >= 100);
    }

    #[test]
    fn vram_pressure_changes_the_device_removed_advice() {
        let tail = vec!["ERROR host GPU device removed 0x887A0005".to_string(),
                        "INFO card's own in use 7225 MB of a budget of 7080 MB".to_string()];
        let report = analyze("larp-nvidia", "LarpCity", 0x887A_0005u32 as i64, tail);
        assert!(report.actions[0].contains("VRAM is the limit"));
        assert!(report.causes.iter().any(|c| c.contains("GPU memory at")));
        // No duplicated VRAM advice, and no driver-first hint when memory is the limit.
        assert!(!report.actions.iter().any(|a| a.starts_with("Read the VRAM line below")));
        assert!(!report.actions.iter().any(|a| a.starts_with("Update the GPU driver")));
        assert_eq!(
            report.actions.iter().filter(|a| a.contains("texture_detail")).count(),
            1
        );

        let fine = vec!["INFO card's own in use 4968 MB of a budget of 7250 MB".to_string()];
        let report2 = analyze("larp-nvidia", "LarpCity", 0x887A_0005u32 as i64, fine);
        assert!(report2.causes.iter().any(|c| c.contains("NOT the limit")));
    }
}
