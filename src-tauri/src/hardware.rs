use serde::Serialize;
use std::process::Command;
use std::sync::Mutex;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct HardwareInfo {
    pub gpu: String,
    /// "nvidia" | "amd" | "intel" | "unknown"
    pub gpu_vendor: String,
    pub vram_mb: u64,
    pub driver: String,
    pub cpu: String,
    pub cores: u32,
    pub threads: u32,
    pub ram_gb: u64,
    pub os: String,
    pub os_build: u32,
    pub windows11: bool,
    /// HAGS on/off, when readable.
    pub hags: Option<bool>,
    /// True when Windows manages the page file itself.
    pub page_file_auto: bool,
    /// Sum of the page files' maximum sizes in MB (0 when automatic/unknown).
    pub page_file_max_mb: u64,
    pub detection_note: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecSetting {
    /// "options.ini" (read by the launch scripts) or "settings.ini" (the title/layer settings).
    pub file: String,
    pub key: String,
    pub value: String,
    /// One line explaining the value for the UI.
    pub why: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    pub runner_id: String,
    pub console_mode: String,
    /// Written to options.ini; None means "keep the package default".
    pub stream_budget: Option<u32>,
    pub headline: String,
    pub notes: Vec<String>,
    /// Every value Apply writes, in order.
    pub settings: Vec<RecSetting>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HardwareReply {
    pub hardware: HardwareInfo,
    pub recommendation: Recommendation,
}

static CACHE: Mutex<Option<HardwareInfo>> = Mutex::new(None);

pub fn detect_cached(force: bool) -> HardwareInfo {
    if !force {
        if let Ok(guard) = CACHE.lock() {
            if let Some(cached) = guard.as_ref() {
                return cached.clone();
            }
        }
    }
    let fresh = detect();
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some(fresh.clone());
    }
    fresh
}

pub fn detect() -> HardwareInfo {
    let mut info = HardwareInfo {
        gpu_vendor: "unknown".to_string(),
        ..Default::default()
    };

    let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$gpu = Get-CimInstance Win32_VideoController |
  Where-Object { $_.Name -notmatch 'Microsoft Basic|Remote|Parsec' } |
  Sort-Object -Property @{Expression={ if ($_.Name -match 'NVIDIA|Radeon|Arc') {0} else {1} }} |
  Select-Object -First 1
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$os  = Get-CimInstance Win32_OperatingSystem
$cs  = Get-CimInstance Win32_ComputerSystem
$ram = $cs.TotalPhysicalMemory
$pfMax = (Get-CimInstance Win32_PageFileSetting | Measure-Object -Property MaximumSize -Sum).Sum
$hags = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers' -Name HwSchMode -ErrorAction SilentlyContinue).HwSchMode
[pscustomobject]@{
  gpu = $gpu.Name
  driver = $gpu.DriverVersion
  adapterRam = $gpu.AdapterRAM
  cpu = $cpu.Name
  cores = $cpu.NumberOfCores
  threads = $cpu.NumberOfLogicalProcessors
  os = $os.Caption
  build = [int]$os.BuildNumber
  ramBytes = $ram
  pageFileAuto = $cs.AutomaticManagedPagefile
  pageFileMaxMb = $pfMax
  hags = $hags
} | ConvertTo-Json -Compress
"#;

    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(output) = output {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim()) {
                info.gpu = value["gpu"].as_str().unwrap_or("").trim().to_string();
                info.driver = value["driver"].as_str().unwrap_or("").to_string();
                info.cpu = value["cpu"].as_str().unwrap_or("").trim().to_string();
                info.cores = value["cores"].as_u64().unwrap_or(0) as u32;
                info.threads = value["threads"].as_u64().unwrap_or(0) as u32;
                info.os = value["os"].as_str().unwrap_or("").to_string();
                info.os_build = value["build"].as_u64().unwrap_or(0) as u32;
                let ram_bytes = value["ramBytes"].as_f64().unwrap_or(0.0);
                info.ram_gb = (ram_bytes / 1024.0 / 1024.0 / 1024.0).round() as u64;
                info.windows11 = info.os_build >= 22000;
                info.page_file_auto = value["pageFileAuto"].as_bool().unwrap_or(false);
                info.page_file_max_mb = value["pageFileMaxMb"].as_u64().unwrap_or(0);
                info.hags = match value["hags"].as_u64() {
                    Some(mode) => Some(mode == 2),
                    None => None,
                };
            }
        } else {
            info.detection_note = "WMI query failed".to_string();
        }
    } else {
        info.detection_note = "PowerShell is unavailable".to_string();
    }

    let name = info.gpu.to_ascii_lowercase();
    info.gpu_vendor = if name.contains("nvidia") {
        "nvidia"
    } else if name.contains("amd") || name.contains("radeon") {
        "amd"
    } else if name.contains("intel") || name.contains("arc") {
        "intel"
    } else {
        "unknown"
    }
    .to_string();

    info.vram_mb = detect_vram(&info.gpu, &info.gpu_vendor);
    if info.vram_mb == 0 {
        info.detection_note = "VRAM size could not be read".to_string();
    }
    info
}

fn detect_vram(gpu: &str, vendor: &str) -> u64 {
    // NVIDIA reports the true size; WMI's AdapterRAM is capped at 4 GB.
    if vendor == "nvidia" {
        if let Ok(output) = Command::new("nvidia-smi")
            .args(["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                let entries: Vec<(String, u64)> = text
                    .lines()
                    .filter_map(|line| {
                        let (name, mb) = line.split_once(',')?;
                        Some((name.trim().to_string(), mb.trim().parse::<u64>().ok()?))
                    })
                    .collect();
                let mb = pick_memory(gpu, &entries);
                if mb > 0 {
                    return mb;
                }
            }
        }
    }

    // Every adapter keeps its real memory size here, next to its description,
    // so the entry for the card we picked is used rather than the largest one
    // (a laptop's second adapter or an eGPU would otherwise win).
    let script = r#"
Get-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Video\*\0000' -ErrorAction SilentlyContinue |
  Where-Object { $_.'HardwareInformation.qwMemorySize' -gt 0 } |
  ForEach-Object { '{0}|{1}' -f $_.'HardwareInformation.qwMemorySize', $_.DriverDesc }
"#;
    if let Ok(output) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        let entries: Vec<(String, u64)> = text
            .lines()
            .filter_map(|line| {
                let (bytes, name) = line.split_once('|')?;
                Some((
                    name.trim().to_string(),
                    bytes.trim().parse::<u64>().ok()? / 1024 / 1024,
                ))
            })
            .collect();
        return pick_memory(gpu, &entries);
    }
    0
}

/// The memory of the adapter we identified. Exact name matching is fragile
/// (WMI says "Intel(R) UHD Graphics 630", the registry may say
/// "Intel(R) UHD Graphics 630"), so a name contained in the other counts; with
/// no match at all the largest adapter is the best guess and the old
/// behaviour.
fn pick_memory(gpu: &str, entries: &[(String, u64)]) -> u64 {
    let wanted = gpu.trim().to_ascii_lowercase();
    if !wanted.is_empty() {
        if let Some((_, mb)) = entries.iter().find(|(name, _)| {
            let name = name.to_ascii_lowercase();
            name.contains(&wanted) || wanted.contains(name.trim())
        }) {
            return *mb;
        }
    }
    entries.iter().map(|(_, mb)| *mb).max().unwrap_or(0)
}

/// Integrated adapters share system memory, so a profile cut for a dedicated
/// card's VRAM does not describe them.
fn is_integrated(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "uhd graphics",
        "hd graphics",
        "iris",
        "vega",
        "radeon(tm) graphics",
        "radeon graphics",
        "arc(tm) graphics",
    ]
    .iter()
    .any(|marker| name.contains(marker))
}

pub fn recommend(hw: &HardwareInfo) -> Recommendation {
    let runner_id = match hw.gpu_vendor.as_str() {
        "amd" => "larp-amd",
        _ => "larp-nvidia",
    };

    // Thresholds and budget numbers come from the package's SETTINGS-GUIDE
    // (measured on an 8 GB RTX 3070): up to ~10 GB stays on series-s, 12 GB is
    // Series S at 1440p with the default 3977 MB budget, 16 GB+ can run Series X.
    let (console_mode, stream_budget, headline) = if hw.vram_mb >= 16_000 {
        ("x", None, "Series X · 1440p or 4K · default stream budget")
    } else if hw.vram_mb >= 12_000 {
        ("s", None, "Series S · 1440p · default budget (3977 MB)")
    } else if hw.vram_mb >= 8_000 {
        ("s", Some(2_500), "Series S · 1080p/1440p · stream budget 2500 MB")
    } else if hw.vram_mb >= 6_000 {
        ("s", Some(2_000), "Series S · 1080p · stream budget 2000 MB")
    } else if hw.vram_mb > 0 {
        (
            "s",
            Some(1_800),
            "Series S · 1080p · 1800 MB budget, below the ~6 GB the title wants",
        )
    } else {
        ("s", None, "Series S · safe profile (VRAM unknown)")
    };

    let mut notes = Vec::new();
    if hw.gpu_vendor == "amd" {
        notes.push("AMD card detected: the AMD build is tuned for Radeon; the NVIDIA stable binary is not.".to_string());
    }
    if hw.gpu_vendor == "intel" {
        notes.push("Intel Arc detected: no dedicated build exists, so the NVIDIA stable package is the closest fit.".to_string());
    }
    if hw.gpu_vendor == "unknown" {
        notes.push(if hw.gpu.is_empty() {
            "No GPU was identified: the NVIDIA package and FSR are the safe fallback.".to_string()
        } else {
            format!(
                "{} is not a vendor with a dedicated build: the NVIDIA package and FSR are the safe fallback.",
                hw.gpu
            )
        });
    }
    if hw.vram_mb > 0 && hw.vram_mb < 6_000 {
        notes.push("This card is below the ~6 GB the title wants: expect stutter even on series-s, so run 1080p with texture detail already one level down.".to_string());
    }
    if is_integrated(&hw.gpu) {
        notes.push("Integrated graphics detected: the title expects a dedicated card, so the VRAM tier above describes only a slice of shared system memory.".to_string());
    }
    if hw.vram_mb > 0 && hw.vram_mb <= 10_000 {
        notes.push("Cards up to about 10 GB should use series-s.cmd: series-x.cmd allocates bigger heaps and thrashes a small card.".to_string());
    }
    if (8_000..=10_000).contains(&hw.vram_mb) {
        notes.push("On 8 GB: 2000–2500 MB is the safe budget at 1080p, 2500 MB at 1440p. If it still ends with 0x887A0005, drop texture_detail one level.".to_string());
    }
    if (12_000..16_000).contains(&hw.vram_mb) {
        notes.push("12 GB is what Series S is designed for at 1440p with the default budget.".to_string());
    }
    if hw.vram_mb >= 16_000 {
        notes.push("16 GB+ is the only tier where keep_graphics_pipelines is worth turning on.".to_string());
    }
    if hw.ram_gb > 0 && hw.ram_gb < 64 {
        notes.push("Leave keep_graphics_pipelines off below 64 GB RAM: it pushed commit to 31 of 39 GB on a 32 GB machine.".to_string());
    }
    if hw.hags == Some(false) {
        notes.push("HAGS is off. Turn it on in Settings → System → Display → Graphics and reboot; it is one of the four fixes to do before tuning.".to_string());
    }
    if !hw.page_file_auto && hw.page_file_max_mb > 0 && hw.ram_gb > 0
        && hw.page_file_max_mb < hw.ram_gb * 1024
    {
        notes.push(format!(
            "Page file maximum is {} MB on {} GB RAM. The title commits more than RAM; set it to system-managed (or about twice RAM).",
            hw.page_file_max_mb, hw.ram_gb
        ));
    }
    if hw.gpu_vendor == "nvidia" && hw.vram_mb > 0 && hw.vram_mb <= 12_000 {
        notes.push("Raise the NVIDIA shader heap before tuning: bin\\larp.exe nv-profile --mb 1024 (8–10 GB) or --mb 2048 (12 GB+), as administrator.".to_string());
    }
    if is_rtx20_or_30(&hw.gpu) {
        notes.push("RTX 20/30: DLSS frame generation needs Streamline plus the unlocker on this card; the layer's MVFG at 2x is the simpler path.".to_string());
    }
    if hw.os_build > 0 && hw.os_build < 22_000 {
        notes.push("Windows 10 detected: the runner needs the D3D12 Agility SDK next to larp.exe. The packaged FULL build ships it.".to_string());
    }
    if hw.cores > 0 && hw.cores < 6 {
        notes.push("Six CPU cores or more is recommended for smooth frame pacing.".to_string());
    }
    if hw.vram_mb == 0 {
        notes.push("VRAM could not be read; the recommendation stays on the safe 1080p profile.".to_string());
    }

    let mut settings = Vec::new();
    settings.push(RecSetting {
        file: "options.ini".into(),
        key: "frame_rate".into(),
        value: "60".into(),
        why: "The guide tunes around a 60 fps cap; the runner reads it from options.ini.".into(),
    });
    settings.push(RecSetting {
        file: "options.ini".into(),
        key: "stream_budget".into(),
        value: stream_budget
            .map(|budget| budget.to_string())
            .unwrap_or_else(|| "default".to_string()),
        why: match stream_budget {
            Some(_) => "Textures streamed within the card's VRAM, from the guide's VRAM table.".into(),
            None => "Default budget; this tier does not need a lower one.".into(),
        },
    });

    let texture_detail = if hw.vram_mb > 0 && hw.vram_mb < 12_000 {
        "1 level down"
    } else {
        "default"
    };
    settings.push(RecSetting {
        file: "settings.ini".into(),
        key: "texture_detail".into(),
        value: texture_detail.into(),
        why: if texture_detail == "default" {
            "Enough VRAM for the title's own texture detail.".into()
        } else {
            "Each level down takes about three quarters off the nearest texture memory.".into()
        },
    });

    let upscaler = recommended_upscaler(hw);
    let upscaler_why = match upscaler {
        "dlss" => "DLSS keeps the render size down while the output stays sharp.",
        "fsr" if hw.gpu_vendor == "intel" => {
            "Intel has no DLSS and settings.ini has no XeSS value; FSR runs on Arc and is the supported path."
        }
        "fsr" if hw.gpu_vendor == "nvidia" => {
            "This NVIDIA card has no RT cores, so DLSS is unavailable; FSR runs on it."
        }
        "fsr" if hw.gpu_vendor == "unknown" => {
            "Unknown vendor, so FSR: it runs on any D3D12 card, unlike DLSS."
        }
        _ => "FSR is the Radeon path the layer supports.",
    };
    settings.push(RecSetting {
        file: "settings.ini".into(),
        key: "upscaler".into(),
        value: upscaler.into(),
        why: upscaler_why.into(),
    });

    if hw.gpu_vendor == "nvidia" {
        settings.push(RecSetting {
            file: "settings.ini".into(),
            key: "nvapi_cvv".into(),
            value: "on".into(),
            why: "Opt-in CPU-visible VRAM; falls back on its own when the driver does not offer it.".into(),
        });
    }

    let keep = hw.ram_gb >= 64 && hw.vram_mb >= 16_000;
    settings.push(RecSetting {
        file: "settings.ini".into(),
        key: "keep_graphics_pipelines".into(),
        value: if keep { "on" } else { "off" }.into(),
        why: if keep {
            "64 GB RAM or more: keeping warmed pipelines in RAM pays off.".into()
        } else {
            "Below 64 GB RAM it pushes commit to the limit, so pipelines stay on disk.".into()
        },
    });

    // DLSS frame generation exists from Ada (40-series) up; a 20/30-series card is
    // refused by the driver, so the layer's own MVFG is the path there.
    let generator = if hw.gpu_vendor == "nvidia" && is_rtx40(&hw.gpu) {
        "dlss"
    } else if hw.gpu_vendor == "nvidia" && is_rtx(&hw.gpu) {
        "mvfg"
    } else {
        "fsr"
    };
    settings.push(RecSetting {
        file: "settings.ini".into(),
        key: "frame_generator".into(),
        value: generator.into(),
        why: match generator {
            "dlss" => "This card runs DLSS frame generation natively; 2x is the safe start.".into(),
            "mvfg" => {
                "DLSS-G is refused on 20/30-series cards, so the layer's own MVFG generates the frames (up to 6x).".into()
            }
            _ => "FSR frame generation runs on this card and needs FSR upscaling.".into(),
        },
    });
    settings.push(RecSetting {
        file: "settings.ini".into(),
        key: "frame_generation".into(),
        value: "2x".into(),
        why: "2x is the safe start; raise it in the layer's menu once the frame times hold.".into(),
    });
    // Small cards keep fewer textures resident; the stream budget alone does not
    // cover it. Packages that do not ship the key are reported as skipped.
    settings.push(RecSetting {
        file: "options.ini".into(),
        key: "kept_textures".into(),
        value: if hw.vram_mb >= 12_000 { "default" } else { "1 level down" }.into(),
        why: "Small cards keep fewer textures resident; the stream budget alone does not cover it.".into(),
    });
    // The console preset this tier maps to. Runners whose Play is an .exe read it
    // from options.ini (the `consoleIni` profiles); .cmd entries ignore the key.
    settings.push(RecSetting {
        file: "options.ini".into(),
        key: "console".into(),
        value: if console_mode == "s" { "series-s" } else { "series-x" }.into(),
        why: "The console preset this tier maps to; runners whose Play is an .exe read it from options.ini.".into(),
    });

    Recommendation {
        runner_id: runner_id.to_string(),
        console_mode: console_mode.to_string(),
        stream_budget,
        headline: headline.to_string(),
        notes,
        settings,
    }
}

/// The upscaler this machine can actually run. Vendor alone is not enough:
/// a GTX 10/16-series is NVIDIA but has no RT cores for DLSS, and Intel has
/// no DLSS at all.
pub(crate) fn recommended_upscaler(hw: &HardwareInfo) -> &'static str {
    // settings.ini accepts only default, off, dlss, fsr and dittosr, so an
    // Intel Arc (which ships an XeSS runtime but no XeSS setting) falls back
    // to FSR like any other non-RTX card.
    match hw.gpu_vendor.as_str() {
        "amd" | "intel" | "unknown" => "fsr",
        _ if is_rtx(&hw.gpu) => "dlss",
        _ => "fsr",
    }
}

pub(crate) fn is_rtx20_or_30(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("rtx 20") || name.contains("rtx 30") || name.contains("rtx20") || name.contains("rtx30")
}

/// Ada and up (RTX 40/50): the cards whose driver offers DLSS frame generation.
pub(crate) fn is_rtx40(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("rtx 40") || name.contains("rtx 50") || name.contains("rtx40") || name.contains("rtx50")
}

/// Any RTX card: the unlocker is needed for DLSS-G on 20/30 and lifts the
/// multiplier above 2x on 40/50.
pub(crate) fn is_rtx(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["rtx 20", "rtx 30", "rtx 40", "rtx 50", "rtx20", "rtx30", "rtx40", "rtx50"]
        .iter()
        .any(|marker| name.contains(marker))
        || name.contains("rtx")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(vendor: &str, vram: u64) -> HardwareInfo {
        let gpu = match vendor {
            "nvidia" => "NVIDIA GeForce RTX 3070",
            "amd" => "AMD Radeon RX 6700 XT",
            "intel" => "Intel Arc A770",
            other => other,
        };
        HardwareInfo {
            gpu: gpu.to_string(),
            gpu_vendor: vendor.to_string(),
            vram_mb: vram,
            os_build: 22631,
            ram_gb: 32,
            cores: 8,
            ..Default::default()
        }
    }

    #[test]
    fn the_upscaler_follows_the_card_not_only_the_vendor() {
        // DLSS needs RT cores: a GTX 16-series is NVIDIA but cannot run it.
        let mut gtx = hw("nvidia", 6_000);
        gtx.gpu = "NVIDIA GeForce GTX 1660 SUPER".into();
        assert_eq!(upscaler_of(&recommend(&gtx)), "fsr");

        // Intel has no DLSS, and settings.ini has no XeSS value, so FSR.
        assert_eq!(upscaler_of(&recommend(&hw("intel", 8_000))), "fsr");
        // Unknown vendors get the one upscaler every D3D12 card can run.
        assert_eq!(upscaler_of(&recommend(&hw("unknown", 8_000))), "fsr");
        assert_eq!(upscaler_of(&recommend(&hw("nvidia", 24_000))), "dlss");
    }

    #[test]
    fn a_card_below_six_gigabytes_is_called_out() {
        let rec = recommend(&hw("nvidia", 4_000));
        assert!(rec
            .notes
            .iter()
            .any(|note| note.contains("below the ~6 GB")));
        assert!(rec.headline.contains("below the ~6 GB"));
    }

    #[test]
    fn the_memory_of_the_detected_adapter_is_used_not_another_one() {
        let adapters = vec![
            ("Intel(R) UHD Graphics 630".to_string(), 128),
            ("NVIDIA GeForce RTX 4070".to_string(), 12_282),
            ("AMD Radeon(TM) Graphics".to_string(), 512),
        ];
        assert_eq!(pick_memory("NVIDIA GeForce RTX 4070", &adapters), 12_282);
        // WMI and the registry word the same adapter differently.
        assert_eq!(pick_memory("Intel(R) UHD Graphics 630", &adapters), 128);
        // Unknown name keeps the old "largest adapter" guess.
        assert_eq!(pick_memory("Some Adapter", &adapters), 12_282);
        assert_eq!(pick_memory("anything", &[]), 0);
    }

    #[test]
    fn integrated_adapters_are_recognised_and_called_out() {
        for integrated in [
            "Intel(R) UHD Graphics 630",
            "Intel(R) Iris(R) Xe Graphics",
            "AMD Radeon(TM) Graphics",
            "AMD Radeon Vega 8",
            "Intel(R) Arc(TM) Graphics",
        ] {
            assert!(is_integrated(integrated), "{integrated} should be integrated");
        }
        for dedicated in [
            "NVIDIA GeForce RTX 4070",
            "AMD Radeon RX 6700 XT",
            "Intel Arc A770",
        ] {
            assert!(!is_integrated(dedicated), "{dedicated} should be dedicated");
        }

        let mut machine = hw("intel", 128);
        machine.gpu = "Intel(R) UHD Graphics 630".into();
        let rec = recommend(&machine);
        assert!(rec
            .notes
            .iter()
            .any(|note| note.contains("Integrated graphics")));
    }

    #[test]
    fn an_unknown_vendor_says_which_fallback_it_used() {
        let rec = recommend(&hw("unknown", 8_000));
        assert!(rec.notes.iter().any(|note| note.contains("FSR")));
        assert!(rec.notes.iter().any(|note| note.contains("fallback")));
    }

    #[test]
    fn vram_tiers_pick_the_documented_profiles() {
        assert_eq!(recommend(&hw("nvidia", 24_000)).console_mode, "x");
        assert_eq!(recommend(&hw("nvidia", 16_000)).console_mode, "x");
        assert_eq!(recommend(&hw("nvidia", 12_000)).console_mode, "s");
        assert_eq!(recommend(&hw("nvidia", 8_000)).console_mode, "s");
        assert_eq!(recommend(&hw("nvidia", 0)).console_mode, "s");
    }

    #[test]
    fn vendor_selects_the_runner() {
        assert_eq!(recommend(&hw("nvidia", 8000)).runner_id, "larp-nvidia");
        assert_eq!(recommend(&hw("amd", 16000)).runner_id, "larp-amd");
        assert_eq!(recommend(&hw("intel", 8000)).runner_id, "larp-nvidia");
    }

    #[test]
    fn windows_10_is_called_out() {
        let mut machine = hw("nvidia", 8000);
        machine.os_build = 19045;
        assert!(recommend(&machine).notes.iter().any(|n| n.contains("Windows 10")));
    }

    fn upscaler_of(rec: &Recommendation) -> String {
        setting(rec, "upscaler").value.clone()
    }

    fn setting<'a>(rec: &'a Recommendation, key: &str) -> &'a RecSetting {
        rec.settings
            .iter()
            .find(|item| item.key == key)
            .unwrap_or_else(|| panic!("missing setting {key}"))
    }

    #[test]
    fn apply_covers_every_gpu_setting_not_only_the_budget() {
        let rec = recommend(&hw("nvidia", 8000));
        assert_eq!(setting(&rec, "frame_rate").value, "60");
        assert_eq!(setting(&rec, "stream_budget").value, "2500");
        assert_eq!(setting(&rec, "texture_detail").value, "1 level down");
        assert_eq!(setting(&rec, "upscaler").value, "dlss");
        assert_eq!(setting(&rec, "nvapi_cvv").value, "on");
        assert_eq!(setting(&rec, "keep_graphics_pipelines").value, "off");

        let amd = recommend(&hw("amd", 8000));
        assert_eq!(setting(&amd, "upscaler").value, "fsr");
        assert!(amd.settings.iter().all(|item| item.key != "nvapi_cvv"));
    }

    #[test]
    fn large_tiers_keep_defaults_and_enable_pipelines_only_with_enough_ram() {
        let mut big = hw("nvidia", 16_000);
        big.ram_gb = 32;
        let rec = recommend(&big);
        assert_eq!(setting(&rec, "stream_budget").value, "default");
        assert_eq!(setting(&rec, "texture_detail").value, "default");
        assert_eq!(setting(&rec, "keep_graphics_pipelines").value, "off");

        let mut huge = hw("nvidia", 24_000);
        huge.ram_gb = 64;
        assert_eq!(
            setting(&recommend(&huge), "keep_graphics_pipelines").value,
            "on"
        );
    }

    #[test]
    fn the_generator_follows_the_card_generation() {
        // 40/50-series can run DLSS frame generation; 20/30-series cannot (the
        // driver refuses it) and use the layer's own MVFG; Radeon and Arc use FSR.
        let mut rtx40 = hw("nvidia", 16_000);
        rtx40.gpu = "NVIDIA GeForce RTX 4070".into();
        assert_eq!(setting(&recommend(&rtx40), "frame_generator").value, "dlss");
        assert_eq!(
            setting(&recommend(&rtx40), "frame_generation").value,
            "2x"
        );

        let mut rtx30 = hw("nvidia", 8_000);
        rtx30.gpu = "NVIDIA GeForce RTX 3070".into();
        assert_eq!(setting(&recommend(&rtx30), "frame_generator").value, "mvfg");

        assert_eq!(
            setting(&recommend(&hw("amd", 12_000)), "frame_generator").value,
            "fsr"
        );
        assert_eq!(
            setting(&recommend(&hw("intel", 12_000)), "frame_generator").value,
            "fsr"
        );
    }

    #[test]
    fn the_recommendation_covers_the_whole_tier_table() {
        let rec = recommend(&hw("nvidia", 8_000));
        for key in [
            "frame_rate",
            "stream_budget",
            "kept_textures",
            "texture_detail",
            "upscaler",
            "frame_generator",
            "frame_generation",
            "nvapi_cvv",
            "keep_graphics_pipelines",
            "console",
        ] {
            assert!(
                rec.settings.iter().any(|item| item.key == key),
                "missing {key}"
            );
        }
        // Console is part of the recommendation now: a Series S tier must say s.
        assert_eq!(rec.console_mode, "s");
        assert_eq!(setting(&rec, "console").value, "series-s");
    }

    #[test]
    fn every_setting_names_a_real_file() {
        for tier in [0, 6_000, 8_000, 12_000, 16_000, 24_000] {
            let rec = recommend(&hw("nvidia", tier));
            assert!(rec
                .settings
                .iter()
                .all(|item| item.file == "options.ini" || item.file == "settings.ini"));
        }
    }
}
