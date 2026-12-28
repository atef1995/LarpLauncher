//! PortWatch VI (portwatchvi.org) readings for the GPU in this machine.
//!
//! The site has no JSON endpoint — every URL answers `text/html`, including the
//! `?_rsc=` variants — so this module scrapes two server-rendered tables: the
//! per-GPU FPS table on `/gpu/<slug>` and the top-7 leaderboard on `/`.
//! Scraping is best-effort by design: when the markup stops matching we return
//! `None` / `available: false` and the UI hides the panel. Nothing here may fail
//! an install, an update or a launch.

use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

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
    let token_filter = |token: &str| {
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

/// One row of the `/gpu/<slug>` FPS table.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BuildBench {
    /// `/builds/<slug>` — the site's build id.
    pub slug: String,
    pub name: String,
    pub fps_1080: Option<f32>,
    pub fps_1440: Option<f32>,
    pub fps_1440_rt: Option<f32>,
    /// "Fits", "Tight" or "Too much".
    pub vram_fit: String,
    /// GB the build wants on this card.
    pub vram_gb: Option<f32>,
}

/// One row of the top-7 leaderboard on `/`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LeaderRow {
    pub rank: u32,
    pub slug: String,
    pub name: String,
    /// Owner/repo the site lists under the name.
    pub repo: String,
    pub version: String,
    /// PortWatch VI score, e.g. 96.9.
    pub score: Option<f32>,
    pub buildwatch: Option<f32>,
    /// Reference FPS on an RTX 4070 (the site's anchor card).
    pub fps_4070: Option<f32>,
    pub vram_gb: Option<f32>,
    /// "Live" or "DMCA 451".
    pub status: String,
}

/// Everything the panel needs, cached on disk.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BenchReport {
    /// False when the GPU is not covered or the scrape stopped matching.
    pub available: bool,
    pub gpu: String,
    pub slug: String,
    /// Build the site calls the best pick for this card.
    pub best: String,
    pub builds: Vec<BuildBench>,
    pub leaderboard: Vec<LeaderRow>,
    /// Unix seconds the data was fetched.
    pub fetched: u64,
    /// Why `available` is false, for the empty state.
    pub reason: String,
}

/// React separates text nodes with `<!-- -->`; dropping them turns every cell
/// into the plain string a human sees.
fn flatten(fragment: &str) -> String {
    fragment.replace("<!-- -->", "")
}

/// The text node that follows `anchor`, skipping a tag when the anchor ends
/// right before one (`Best Build Pick</p><p …>Darner</p>` → `Darner`).
fn text_after<'a>(hay: &'a str, anchor: &str) -> Option<&'a str> {
    let rest = &hay[hay.find(anchor)? + anchor.len()..];
    let rest = match rest.find('<') {
        Some(0) => &rest[rest.find('>')? + 1..],
        _ => rest,
    };
    Some(&rest[..rest.find('<')?])
}

/// Every `<tr>` that carries a `/builds/<slug>` link, in page order.
/// Cutting at the neighbouring `</tr>` markers keeps this independent of the
/// table's class names, and identical rows (the row's own "Inspect" link points
/// at the same href) collapse into one.
fn build_rows<'a>(html: &'a str) -> Vec<&'a str> {
    let mut rows: Vec<&str> = Vec::new();
    for (index, _) in html.match_indices("href=\"/builds/").into_iter() {
        let start = html[..index].rfind("</tr>").map(|at| at + 5).unwrap_or(0);
        let end = match html[index..].find("</tr>") {
            Some(at) => index + at,
            None => html.len(),
        };
        if end <= start {
            continue;
        }
        let row = &html[start..end];
        if rows.last() != Some(&row) {
            rows.push(row);
        }
    }
    rows
}

/// The `/builds/<slug>` link inside one row, plus the link text.
fn build_link(row: &str) -> Option<(String, String)> {
    let anchor = "href=\"/builds/";
    let rest = &row[row.find(anchor)? + anchor.len()..];
    let slug = rest[..rest.find('"')?].to_string();
    let tail = &rest[rest.find('"')? + 1..];
    let name = tail[tail.find('>')? + 1..]
        .split("</a>")
        .next()?
        .trim()
        .to_string();
    Some((slug, name))
}

/// The number that sits immediately before `at` (an `"FPS"` marker), so
/// `…>48.1 FPS</td>` yields 48.1.
fn number_before(hay: &str, at: usize) -> Option<f32> {
    let digits: String = hay[..at]
        .trim_end()
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let trimmed = digits.trim_matches('.').trim();
    if trimmed.is_empty() {
        None
    } else {
        trimmed.parse().ok()
    }
}

/// Every FPS value in one row, in table order.
fn fps_values(row: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut rest = row;
    while let Some(i) = rest.find("FPS") {
        if let Some(value) = number_before(rest, i) {
            out.push(value);
        }
        rest = &rest[i + 3..];
    }
    out
}

/// The VRAM Fit cell: `Fits (10 GB)` / `Tight (10 GB needed)`.
fn vram_cell(row: &str) -> (String, Option<f32>) {
    for tone in ["text-emerald-300", "text-amber-300", "text-rose-300"] {
        if let Some(index) = row.find(tone) {
            let Some(cell) = text_after(&row[index..], ">") else {
                continue;
            };
            let word = cell.split_whitespace().next().unwrap_or("").to_string();
            let gb = cell
                .split_once('(')
                .and_then(|(_, rest)| rest.split_once(')'))
                .and_then(|(inner, _)| inner.split_whitespace().next())
                .and_then(|n| n.parse::<f32>().ok());
            return (word, gb);
        }
    }
    (String::new(), None)
}

/// Pulls the best pick and the FPS table out of a `/gpu/<slug>` page.
/// `None` when the page no longer looks like the one we scraped.
pub fn parse_gpu_page(html: &str) -> Option<(String, Vec<BuildBench>)> {
    let table_start = html.find("Frame Rates Across Top Builds")?;
    let head = flatten(&html[..table_start]);
    let best = text_after(&head, "Best Build Pick</p>")
        .unwrap_or_default()
        .trim()
        .to_string();
    let table = flatten(&html[table_start..]);
    // Stop at the table's own end: the footer repeats `/builds/…` links a few
    // hundred bytes later and they must not be read as rows.
    let table = match table.find("</table>") {
        Some(end) => &table[..end],
        None => &table[..],
    };
    let mut builds = Vec::new();
    for row in build_rows(&table) {
        let Some((slug, name)) = build_link(row) else {
            continue;
        };
        let fps = fps_values(row);
        let (vram_fit, vram_gb) = vram_cell(row);
        builds.push(BuildBench {
            slug,
            name,
            fps_1080: fps.first().copied(),
            fps_1440: fps.get(1).copied(),
            fps_1440_rt: fps.get(2).copied(),
            vram_fit,
            vram_gb,
        });
    }
    if builds.is_empty() {
        return None;
    }
    Some((best, builds))
}

/// Pulls the top-7 leaderboard out of the homepage.
pub fn parse_leaderboard(html: &str) -> Vec<LeaderRow> {
    let flat = flatten(html);
    // Only the leaderboard <table>. Before it sit the race-track bubbles and
    // after it the mobile card list, both of which link to /builds too.
    let table = match flat.find("Live GTA 6 PC Port Leaderboard") {
        Some(heading) => {
            let tail = &flat[heading..];
            let start = tail.find("<table").unwrap_or(0);
            let body = &tail[start..];
            match body.find("</table>") {
                Some(end) => &body[..end],
                None => body,
            }
        }
        None => &flat[..],
    };
    let mut rows = Vec::new();
    for row in build_rows(table) {
        let Some((slug, name)) = build_link(row) else {
            continue;
        };
        let rank = text_after(row, "text-amber-300/90\">#")
            .and_then(|n| n.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let status = if row.contains(">DMCA 451<") {
            "DMCA 451"
        } else {
            "Live"
        };
        let (repo, version) = match text_after(row, "text-slate-400\">") {
            Some(owner) => match owner.split_once('·') {
                Some((repo, version)) => (repo.trim().to_string(), version.trim().to_string()),
                None => (owner.trim().to_string(), String::new()),
            },
            None => (String::new(), String::new()),
        };
        let score = text_after(row, "font-bold text-cyan-300\">")
            .and_then(|n| n.trim().trim_end_matches('%').parse().ok());
        let buildwatch = text_after(row, "text-sm font-semibold text-amber-300\">")
            .and_then(|n| n.trim().trim_end_matches('%').parse().ok());
        let fps_4070 = text_after(row, "text-slate-100\">").and_then(|n| n.trim().parse().ok());
        let vram_gb = text_after(row, "text-xs text-slate-300\">")
            .and_then(|n| n.trim().trim_end_matches("GB").trim().parse().ok());
        rows.push(LeaderRow {
            rank,
            slug,
            name,
            repo,
            version,
            score,
            buildwatch,
            fps_4070,
            vram_gb,
            status: status.to_string(),
        });
    }
    rows
}

/// Six hours: the site recomputes a few times a day, and this keeps the panel
/// instant on the second open.
const TTL_SECS: u64 = 6 * 60 * 60;
const USER_AGENT: &str = concat!("LarpLauncher/", env!("CARGO_PKG_VERSION"));

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn cache_path(st: &AppState) -> std::path::PathBuf {
    st.data_root().join("portwatch.json")
}

fn load_cache(st: &AppState) -> Option<BenchReport> {
    let raw = std::fs::read_to_string(cache_path(st)).ok()?;
    serde_json::from_str::<BenchReport>(&raw).ok()
}

fn save_cache(st: &AppState, report: &BenchReport) {
    if let Ok(json) = serde_json::to_vec_pretty(report) {
        let _ = crate::util::atomic_write(&cache_path(st), &json);
    }
}

async fn fetch(client: &reqwest::Client, url: &str) -> Option<String> {
    let response = client
        .get(url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.text().await.ok()
}

/// Scrapes (or returns the cached copy of) the site's reading for this GPU.
/// Never fails: an uncovered card or a changed page comes back as
/// `available: false` with a reason the UI can print.
pub async fn report(st: &AppState, gpu: &str, slug: Option<String>, force: bool) -> BenchReport {
    let Some(slug) = slug else {
        return BenchReport {
            gpu: gpu.to_string(),
            reason: format!(
                "PortWatch VI does not publish a page for {gpu}, so there is no benchmark to show."
            ),
            ..Default::default()
        };
    };
    if !force {
        if let Some(cached) = load_cache(st) {
            if cached.slug == slug && now_unix().saturating_sub(cached.fetched) < TTL_SECS {
                return cached;
            }
        }
    }
    let page = fetch(&st.client, &format!("https://portwatchvi.org/gpu/{slug}")).await;
    let home = fetch(&st.client, "https://portwatchvi.org/").await;
    let Some((best, builds)) = page.as_deref().and_then(parse_gpu_page) else {
        // Keep a stale copy rather than blanking the panel.
        if let Some(stale) = load_cache(st) {
            if stale.slug == slug {
                return stale;
            }
        }
        return BenchReport {
            gpu: gpu.to_string(),
            slug,
            reason: "PortWatch VI could not be read (offline, or its page layout changed)."
                .to_string(),
            ..Default::default()
        };
    };
    let report = BenchReport {
        available: true,
        gpu: gpu.to_string(),
        slug,
        best,
        builds,
        leaderboard: home.as_deref().map(parse_leaderboard).unwrap_or_default(),
        fetched: now_unix(),
        reason: String::new(),
    };
    save_cache(st, &report);
    report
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

    // Trimmed copies of the live markup. The classes and the `<!-- -->`
    // comments are the point: they are what the parsers key off.
    const GPU_PAGE: &str = r#"<p class="text-[11px] uppercase tracking-wider text-slate-400">Best Build Pick</p><p class="mt-1 font-display text-2xl font-bold text-white">Darner</p>
<p class="mt-1.5 text-sm text-slate-400">RTX 4070 Super<!-- --> <!-- -->Frame Rates Across Top Builds</p><table><tbody class="divide-y divide-slate-800/70">
<tr class="hover:bg-slate-800/30"><td class="py-3.5 pl-5 pr-3 font-semibold text-white"><a class="hover:text-cyan-300" href="/builds/darner">Darner</a></td><td class="py-3.5 px-3 font-mono-nums font-bold text-cyan-300">59.7<!-- --> <!-- -->FPS</td><td class="py-3.5 px-3 font-mono-nums text-white">48.1<!-- --> <!-- -->FPS</td><td class="py-3.5 px-3 font-mono-nums text-slate-400">35.1<!-- --> <!-- -->FPS</td><td class="py-3.5 pl-3 pr-5 text-xs"><span class="text-emerald-300">Fits<!-- --> (<!-- -->10<!-- --> GB)</span></td></tr>
<tr class="hover:bg-slate-800/30"><td class="py-3.5 pl-5 pr-3 font-semibold text-white"><a class="hover:text-cyan-300" href="/builds/clancy-larp">clancy-larp</a></td><td class="py-3.5 px-3 font-mono-nums font-bold text-cyan-300">13.1<!-- --> <!-- -->FPS</td><td class="py-3.5 px-3 font-mono-nums text-white">10.5<!-- --> <!-- -->FPS</td><td class="py-3.5 px-3 font-mono-nums text-slate-400">6.0<!-- --> <!-- -->FPS</td><td class="py-3.5 pl-3 pr-5 text-xs"><span class="text-amber-300">Tight<!-- --> (<!-- -->10<!-- --> GB <!-- -->needed<!-- -->)</span></td></tr>
</tbody></table>"#;

    const HOME_PAGE: &str = r#"<h2>Live GTA 6 PC Port Leaderboard</h2><table><tbody><tr class="group transition-colors hover:bg-slate-800/35"><td class="py-3.5 pl-5 pr-2 font-mono-nums text-xs font-semibold text-amber-300/90">#<!-- -->1</td><td class="py-3.5 px-3"><div class="flex items-center gap-2.5"><a class="font-semibold text-white" href="/builds/darner">Darner</a><span class="inline-flex border-emerald-500/30 bg-emerald-500/15">Live</span></div><p class="mt-0.5 text-xs text-slate-400">TrustNo1/Darner<!-- --> · <!-- -->v0.1.9</p></td><td class="py-3.5 px-3"><div class="font-mono-nums font-bold text-cyan-300">96.9%</div><div class="mt-1.5 h-1.5 w-24"></div></td><td class="py-3.5 px-3 font-mono-nums text-sm font-semibold text-amber-300">83.0%</td><td class="py-3.5 px-3 font-mono-nums text-slate-100">30.3<!-- --> <span class="text-xs text-slate-400">FPS</span></td><td class="py-3.5 px-3 font-mono-nums text-xs text-slate-300">10.0 GB</td><td class="py-3.5 pl-3 pr-5 text-right"><a href="/builds/darner"><span>Inspect</span></a></td></tr>
<tr class="group transition-colors hover:bg-slate-800/35"><td class="py-3.5 pl-5 pr-2 font-mono-nums text-xs font-semibold text-amber-300/90">#<!-- -->2</td><td class="py-3.5 px-3"><div class="flex items-center gap-2.5"><a class="font-semibold text-white" href="/builds/victory-bogdy">victory-bogdy</a><span class="inline-flex border-rose-500/40 bg-rose-500/15">DMCA 451</span></div><p class="mt-0.5 text-xs text-slate-400">ByBogdy/victory-bogdy<!-- --> · <!-- -->v2.4.0</p></td><td class="py-3.5 px-3"><div class="font-mono-nums font-bold text-cyan-300">95.0%</div><div class="mt-1.5 h-1.5 w-24"></div></td><td class="py-3.5 px-3 font-mono-nums text-sm font-semibold text-amber-300">60.0%</td><td class="py-3.5 px-3 font-mono-nums text-slate-100">30.1<!-- --> <span class="text-xs text-slate-400">FPS</span></td><td class="py-3.5 px-3 font-mono-nums text-xs text-slate-300">12.0 GB</td><td class="py-3.5 pl-3 pr-5 text-right"><a href="/builds/victory-bogdy"><span>Inspect</span></a></td></tr></tbody></table>"#;

    #[test]
    fn reads_the_per_gpu_fps_table() {
        let (best, builds) = parse_gpu_page(GPU_PAGE).expect("table");
        assert_eq!(best, "Darner");
        assert_eq!(builds.len(), 2, "one row per build, Inspect links included");
        let darner = &builds[0];
        assert_eq!(darner.slug, "darner");
        assert_eq!(darner.name, "Darner");
        assert_eq!(darner.fps_1080, Some(59.7));
        assert_eq!(darner.fps_1440, Some(48.1));
        assert_eq!(darner.fps_1440_rt, Some(35.1));
        assert_eq!(darner.vram_fit, "Fits");
        assert_eq!(darner.vram_gb, Some(10.0));
        assert_eq!(builds[1].vram_fit, "Tight");
        assert_eq!(builds[1].vram_gb, Some(10.0));
    }

    #[test]
    fn reads_the_leaderboard_and_its_dmca_badge() {
        let rows = parse_leaderboard(HOME_PAGE);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].rank, 1);
        assert_eq!(rows[0].slug, "darner");
        assert_eq!(rows[0].repo, "TrustNo1/Darner");
        assert_eq!(rows[0].version, "v0.1.9");
        assert_eq!(rows[0].score, Some(96.9));
        assert_eq!(rows[0].buildwatch, Some(83.0));
        assert_eq!(rows[0].fps_4070, Some(30.3));
        assert_eq!(rows[0].vram_gb, Some(10.0));
        assert_eq!(rows[0].status, "Live");
        assert_eq!(rows[1].status, "DMCA 451");
        assert_eq!(rows[1].rank, 2);
    }

    #[test]
    fn a_changed_page_hides_the_panel_instead_of_panicking() {
        assert!(parse_gpu_page("<html>redesigned</html>").is_none());
        assert!(parse_leaderboard("<html>redesigned</html>").is_empty());
    }

    /// The one check that the scrape still matches the real site.
    /// `cargo test -- --ignored --nocapture scrapes_the_live_site`
    #[tokio::test]
    #[ignore = "network: hits portwatchvi.org"]
    async fn scrapes_the_live_site() {
        let client = reqwest::Client::builder()
            .user_agent("LarpLauncher-test")
            .build()
            .expect("client");
        let gpu = client
            .get("https://portwatchvi.org/gpu/rtx-4070-super")
            .send()
            .await
            .expect("gpu page")
            .text()
            .await
            .expect("body");
        let (best, builds) = parse_gpu_page(&gpu).expect("gpu table");
        println!("best: {best}");
        for build in &builds {
            println!(
                "{} {}/{}/{} {} {}",
                build.name,
                build.fps_1080.map(|v| v.to_string()).unwrap_or_default(),
                build.fps_1440.map(|v| v.to_string()).unwrap_or_default(),
                build.fps_1440_rt.map(|v| v.to_string()).unwrap_or_default(),
                build.vram_fit,
                build.vram_gb.map(|v| v.to_string()).unwrap_or_default()
            );
        }
        // The site re-ranks (and re-picks) as builds ship, so only require that
        // the pick names a build the same page lists.
        assert!(
            builds.iter().any(|b| b.name == best),
            "best pick {best:?} is not in the table"
        );
        // The page has shrunk to the builds still standing (DMCA'd ones are
        // dropped), so only require that it lists something the parser read.
        assert!(!builds.is_empty(), "the gpu page lists at least one build");
        let home = client
            .get("https://portwatchvi.org/")
            .send()
            .await
            .expect("home")
            .text()
            .await
            .expect("body");
        let rows = parse_leaderboard(&home);
        for row in &rows {
            println!(
                "#{} {} {} {} {:?}% {:?}fps {}",
                row.rank, row.name, row.repo, row.version, row.score, row.fps_4070, row.status
            );
        }
        // The board grew to ten rows and five of them are "Lab" builds that link
        // to the lab page instead of /builds/<slug>, so the panel keeps the
        // inspectable ones; only require that the table still parses.
        assert!(!rows.is_empty(), "the leaderboard table lists builds");
        assert!(rows.iter().any(|row| row.status == "DMCA 451"));
    }
}
