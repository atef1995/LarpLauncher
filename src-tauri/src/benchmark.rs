//! PortWatch VI (portwatchvi.org) readings for the GPU in this machine.
//!
//! The site has no JSON endpoint — every URL answers `text/html`, including the
//! `?_rsc=` variants — so this module scrapes two server-rendered tables: the
//! per-GPU FPS table on `/gpu/<slug>` and the top-7 leaderboard on `/`.
//! Scraping is best-effort by design: when the markup stops matching we return
//! `None` / `available: false` and the UI hides the panel. Nothing here may fail
//! an install, an update or a launch.

/// The GPUs the site publishes a page for (scraped from `/fps-estimator`).
pub const SLUGS: &[&str] = &[
    "gtx-1650",
    "gtx-1660-super",
    "rtx-2060",
    "rtx-3050",
    "rtx-3060-12gb",
    "rtx-3060-ti",
    "rtx-3070",
    "rtx-3080",
    "rtx-4050-laptop",
    "rtx-4060",
    "rtx-4060-laptop",
    "rtx-4060-ti-16gb",
    "rtx-4060-ti-8gb",
    "rtx-4070",
    "rtx-4070-super",
    "rtx-4070-ti-super",
    "rtx-4080-super",
    "rtx-4090",
    "rtx-5070",
    "rtx-5080",
    "rtx-5090",
    "rx-6600",
    "rx-6700-xt",
    "rx-7800-xt",
    "rx-7900-xtx",
    "rx-9060-xt",
    "rx-9070-xt",
    "steam-deck",
];

/// Maps a Windows adapter name to the slug the site uses.
///
/// `detect_vram` gives the real VRAM, which is what disambiguates the skus the
/// site splits by memory (`rtx-3060-12gb`, `rtx-4060-ti-8gb` / `-16gb`).
/// Returns `None` for cards the site does not cover (integrated Intel, the Steam
/// Deck's "AMD Custom GPU 0405", …) — the panel then stays hidden.
pub fn gpu_slug(name: &str, vram_mb: u64) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let mut token_filter = |token: &str| {
        !token.is_empty()
            && !matches!(
                token,
                "nvidia"
                    | "geforce"
                    | "amd"
                    | "radeon"
                    | "intel"
                    | "graphics"
                    | "gpu"
                    | "laptop"
                    | "ti"
                    | "r"
                    | "arc"
                    | "corporation"
                    | "inc"
                    | "series"
            )
    };
    let mut tokens: Vec<String> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| token_filter(token))
        .map(str::to_string)
        .collect();
    if tokens.len() < 2 {
        return None;
    }
    // "ti" is part of four slugs but is only a suffix, so re-add it right after
    // the model number ("RTX 4070 Ti Super" → rtx-4070-ti-super).
    if lower.contains(" ti") || lower.contains("-ti") {
        let at = tokens
            .iter()
            .rposition(|token| token.chars().all(|c| c.is_ascii_digit()))
            .map(|i| i + 1)
            .unwrap_or(tokens.len());
        tokens.insert(at, "ti".to_string());
    }
    let stem = tokens.join("-");
    // Windows pads VRAM down (16376 MiB for a 16 GB card), so round to the
    // nearest whole GB before matching the site's "-16gb" style slugs.
    let vram_gb = (vram_mb as f64 / 1024.0).round() as u64;
    let mut candidates = Vec::new();
    // Laptops come first: "RTX 4060 Laptop GPU" must not fall through to the
    // desktop rtx-4060 page.
    if lower.contains("laptop") {
        candidates.push(format!("{stem}-laptop"));
    }
    candidates.push(stem.clone());
    if vram_gb > 0 {
        candidates.push(format!("{stem}-{vram_gb}gb"));
    }
    candidates
        .into_iter()
        .find(|candidate| SLUGS.contains(&candidate.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_gpus_people_actually_have() {
        assert_eq!(
            gpu_slug("NVIDIA GeForce RTX 4070 SUPER", 12282).as_deref(),
            Some("rtx-4070-super")
        );
        assert_eq!(
            gpu_slug("NVIDIA GeForce RTX 4070", 12282).as_deref(),
            Some("rtx-4070")
        );
        assert_eq!(
            gpu_slug("AMD Radeon RX 7800 XT", 16384).as_deref(),
            Some("rx-7800-xt")
        );
        // The site splits the 3060 by memory; only the 12 GB slug exists.
        assert_eq!(
            gpu_slug("NVIDIA GeForce RTX 3060", 12288).as_deref(),
            Some("rtx-3060-12gb")
        );
        assert_eq!(
            gpu_slug("NVIDIA GeForce RTX 4060 Ti", 16376).as_deref(),
            Some("rtx-4060-ti-16gb")
        );
        assert_eq!(
            gpu_slug("NVIDIA GeForce RTX 4060 Laptop GPU", 8188).as_deref(),
            Some("rtx-4060-laptop")
        );
        assert_eq!(
            gpu_slug("NVIDIA GeForce GTX 1660 SUPER", 6144).as_deref(),
            Some("gtx-1660-super")
        );
        assert_eq!(
            gpu_slug("NVIDIA GeForce RTX 4070 Ti SUPER", 16376).as_deref(),
            Some("rtx-4070-ti-super")
        );
    }

    #[test]
    fn unknown_cards_have_no_page() {
        assert_eq!(gpu_slug("Intel(R) UHD Graphics 630", 0), None);
        assert_eq!(gpu_slug("AMD Custom GPU 0405", 0), None);
        assert_eq!(gpu_slug("", 0), None);
    }
}
