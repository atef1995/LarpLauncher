# Changelog

Newest first. Each released section is what the GitHub release shows: the release script
requires the version to have a section here, generates one from the commits when it is missing,
and publishes it as the release body.

## [Unreleased]

## [0.4.7] - 2026-12-28

### Fixed
- The four runners Take-Two took down now install again. GitHub answers HTTP 451 for
  `larpcity/larp`, `iceboerg00/larp-amd`, `ReTerryDavis/ReVIctory` and `skuza-oss/vodka`, so LarpCity
  keeps its own host (`git.larpcity.xyz`), and LarpCity (AMD), ReVIctory (both the exe and the
  source entry) and VODKA fall back to their gtahub mirrors. VODKA's mirror is a read-only copy of
  the last official release, v0.9.0, frozen when the repo went down on 2026-12-22.
- larp-more-better updates again: the package renamed its asset at 0.8.1, so `universal` no longer
  appears in the file name and the catalog matched nothing. The pattern is now
  `LarpMoreBetter-`, with the drop-in diff, source archive and checksum list excluded.
- Darner's size hint follows the current build (~40 MB; it swings between 38 and 320 MB).

### Changed
- The live scrape test no longer pins the tracker's ranking: portwatchvi.org re-picked
  `larp-more-better` over Darner, its GPU page now lists one build and its leaderboard grew to ten
  rows of which the five `Lab` entries link to the lab page instead of `/builds/<slug>`. The test
  asserts what the parser can still promise.
- Runners no longer share one shader/pipeline cache. VODKA's `cache\` used to be a junction to
  LarpCity's, and the machine-wide `%LOCALAPPDATA%\larp\cache` was pointed at it too — the
  compiled blobs are keyed by build, so a fork reading another build's cache misses the fast
  path instead of loading its pipelines. Each fork now compiles into its own `cache\`; linking
  the save store again drops an old cache junction and leaves the real folder alone.

## [0.4.6] - 2026-12-25

### Added
- Clancy and Darner are installable. Both come from the PortWatch VI top seven and both host
  their releases outside GitHub, so they use the pieces that were already there: Clancy
  (`ka1qux/clancy-larp`) ships one Windows zip whose root holds `Clancy Launcher.exe`, and Darner
  (`git.gtahub.st/TrustNo1/Darner`) ships a single `darner.exe` per release through the mirror
  path that larpcity already needed. Darner plays through its documented command line
  (`darner.exe run "<exe>" --execute --console series-x`); Play on Clancy opens its own launcher,
  where you pick the game folder once.
- The Runners page shows PortWatch VI's frame rates for the card in this machine. A new panel
  names the detected GPU, the build the site calls the best pick, and each tracked build's score,
  1080p / 1440p / 1440p ray-traced estimates and VRAM fit, with `DMCA 451` on the builds Take-Two
  has taken down and `installed` on the row that matches a runner you already have. The site has
  no JSON API — every URL answers HTML, `?_rsc=` included — so the launcher reads its two
  tables directly, caches the result for six hours in `portwatch.json` beside `config.json`, and
  hides the panel when the markup moves instead of guessing.

## [0.4.5] - 2026-12-22

### Added
- Mods update themselves. The Mods page compares each installed mod — and the ViceHook script
  hook — with the newest release that still ships an asset it can use, shows the version jump on
  the card (`v1.4.0 → v1.5.0`) and a banner with **Update all**. An entry whose files a runner
  update wiped says **Repair** instead, and updating always installs the hook first when it is
  missing. Each update goes back through the same download → verify → extract → manifest path as
  a fresh install, so backups of overwritten files stay intact.

### Fixed
- Linking save folders no longer reads or merges the machine-wide `%LOCALAPPDATA%\larp` store
  when the launcher runs isolated (`LARP_HOME`): an E2E run used to copy the real player's saves
  into its temporary store, and failed outright while a real runner held the store's session file.


## [0.4.4] - 2026-12-18

### Added
- Caches a fork writes outside its own folder are visible and movable. larp-more-better defaults
  to `%LOCALAPPDATA%\larp-epoch3-frontier\cache-v06` — several gigabytes of shader and asset cache
  that quietly fills the system drive — and Settings → Storage → Shader & pipeline cache now lists
  it with its size and a **Move off C:** button. Moving copies the files beside the runner, checks
  the copy before deleting anything, and leaves a junction, so nothing is recompiled; from then on
  every start pins `LARP_CACHE_DIR` to the runner's own `cache-v06`.

### Fixed
- Directory size scans no longer follow junctions, so a moved cache is not counted twice and a
  link cannot make a scan walk in circles.

## [0.4.3] - 2026-12-17

### Added
- The GitHub API budget is no longer a dead end: an optional token in Settings → Advanced
  (no scopes needed for public repositories) raises it from 60 to 5 000 requests an hour, and
  every read (`/rate_limit`-backed update check, runner release lists, mod stats) goes through
  one gate that caches for ten minutes and revalidates with `ETag`, which GitHub does not
  charge against the limit. A 403 with the quota gone now says how long until it resets and
  keeps showing the last known releases instead of an error.

## [0.4.2] - 2026-12-17

### Added
- The Series S/X switch now changes the game on larp-more-better: its Play runs
  `larp-launcher.exe --play`, which reads the console from `options.ini`, so the launcher
  writes `console = series-s` / `series-x` before every start (`consoleIni` profile flag).
- Hardware recommendations cover every runner and every setting the forks expose:
  `frame_rate`, `stream_budget`, `kept_textures`, `texture_detail`, `upscaler`,
  `frame_generator`, `frame_generation`, `nvapi_cvv`, `keep_graphics_pipelines` and `console`.

### Changed
- Apply writes each key into the ini that runner actually keeps it in (VODKA has no
  `options.ini`, so `frame_rate` lands in its `settings.ini`), and reports keys a package does
  not expose instead of silently dropping them.
- The recommended frame generator follows the card: `dlss` on 40/50-series, `mvfg` on
  20/30-series where the driver refuses DLSS-G, `fsr` on Radeon and Arc.
- The frame-generation panel explains itself per fork instead of telling every runner to
  update: larp-more-better has frame generation built in (MVFG 3x–6x, FSR 2x), VODKA installs
  runtimes from its own launcher, and only an older LarpCity package is told to update.

### Fixed
- README no longer claims Series S is picked inside `larp-launcher.exe`; it documents the
  `options.ini` route and the recommendation placement.

## [0.4.1] - 2026-12-17

### Added
- Frame-generation panel offers **Install frame-gen DLLs**: it checks the seven files DLSS-G
  reads (`dlss\nvngx_dlss*` plus the Streamline `sl.*` set) and copies the missing ones from
  another installed runner that ships them (LarpCity or larp-more-better) — no download — each
  landing in the folder the package already uses (`bin\` or the root, as VODKA keeps them).
- `npm run release <version>` (`scripts/release.mjs`): bumps the version in the three files and
  both lockfiles, runs `cargo test --locked` and the UI build, commits only version files, tags,
  pushes, then waits for the release workflow and checks the published assets. Rehearsal flags
  `--dry-run`, `--no-push`, `--e2e` and `--local-install`.

## [0.4.0] - 2026-12-17

### Added
- larp-more-better as a runner (`release_zip`, universal asset, `larp-launcher.exe --play`,
  `gameDirFile` so its launcher gets `game-dir.txt`).
- Save sharing between every fork: the first installed of
  `larp-nvidia/larp-amd/vodka/larp-more-better` owns `data\7952987A`, the rest are junctioned
  into it. No LarpCity install is required any more, and forks that refuse links get a real
  copy that is healed back to a junction by later builds.
- Release lookup through Gitea/Forgejo mirrors, because the GitHub LarpCity repository is
  DMCA'd; the live home is `git.larpcity.xyz`.

### Changed
- Updates apply in place to adopted installs instead of asking for a reinstall.
- Settings → Advanced → **Link runners to LarpCity** merges and links every installed fork,
  with a backup under `backups\shared-saves-<stamp>`.

### Fixed
- The shader-cache warning appears only where a cache reset is actually expected.
