# Larp Launcher

A fast, self-healing launcher for larp runners: it installs, verifies, updates and launches
prebuilt release packages (or builds one from source), with the runner's console streamed
straight into the window.

Tauri v2 (Rust core) + React 19 + TypeScript + Tailwind CSS v4.

## Download and install

Grab the installer from the [Releases page](https://github.com/atef1995/LarpLauncher/releases)
(`Larp.Launcher_<version>_x64-setup.exe` — GitHub renders the space in the product name as a
dot) and run it. It installs per user, no admin rights needed, and nothing else has to be
downloaded first.

Windows SmartScreen warns on the first run because the installer is unsigned — click
"More info" → "Run anyway". Requires Windows 10/11 with the WebView2 runtime (already present
on current Windows installs).

The launcher does not ship any game or runner files; point it at your own install (or let it
download one) on first start.

## What works today

- **Release installs** from GitHub: newest matching asset, stable releases preferred over
  pre-releases, retry with backoff, size check, and SHA-256 verification against the
  `sha256:` digest GitHub publishes for each asset.
- **Atomic installs**: the archive is extracted to a sibling staging folder and only then
  swapped in. Your `data/`, `mods/`, `cache/` and config files are carried over; a failed
  swap restores the previous install.
- **Overlay updates**: when a release ships a smaller `-UPDATE.zip`, it is applied over the
  existing folder instead of downloading the full package.
- **Source builds**: `git clone`/`reset --hard` plus the profile's build commands, with the
  build output streamed into the console.
- **Launching**: writes `game-dir.txt` (UTF-8, no BOM) for packages that read it, applies
  recommended env vars plus your overrides, redirects the game's output to a log file and
  tails it into the UI, captures the exit code, and kills the whole process tree on Stop.
- **State that survives restarts**: config and installed-runner records are written
  atomically; stale staging/backup folders are cleaned on startup.
- **Single instance**: a second launch focuses the existing window.
- **Crash diagnosis**: a non-zero exit code is classified (access violation, GPU device
  removed/hung/reset, missing DLL, bad image, fail-fast, and more), enriched with signals
  from the runner's own `logs\play.log` (including the VRAM-budget line), and shown in a
  dialog with likely causes, suggested actions, a log tail and a saved report. A
  deliberate Stop is never reported as a crash.
- **Mods browser**: a shipped index of GitHub-released larp mods, sorted by stars, newest or
  name, with local search. An install extracts over the active runner's folder and records
  every file it adds or replaces (`mods-state.json`), so removing a mod deletes only what it
  brought and restores anything it overwrote. The official ViceHook script hook is installed
  first whenever it is missing, because mods do not load without it. Installed mods (and the
  hook) are compared with their projects' newest usable release: the card shows the version jump,
  a banner offers **Update all**, and an install whose files a runner update wiped is offered as
  **Repair**. Updates reuse the install path, so overwritten originals stay backed up.
- **Update notice**: the launcher checks its own GitHub releases on start and offers the new
  installer in the sidebar when a newer version exists.
- **Hardware detection & recommendations**: GPU, VRAM, driver, CPU, RAM, OS, HAGS and
  page-file size are read at startup; the recommendation follows the package's own
  SETTINGS-GUIDE, and Apply writes `stream_budget` into `options.ini`.

Verified on this machine: a 127 MB install of `larpcity/larp` (download → digest check →
extract → root lift → swap) and the full launch/console/exit-code path.

## Requirements

- Windows 10/11 with the WebView2 runtime (present on current Windows installs).
- Node.js 20+ and Rust (MSVC toolchain) to build.
- Git + Rust only for the "build from source" runner.

## Run

```bash
npm install
npm run app:dev          # dev window with HMR
npm run app:build        # release build + NSIS installer under src-tauri/target/release/bundle
```

Checks:

```bash
npx tsc --noEmit         # types
cargo test --manifest-path src-tauri/Cargo.toml
```

## End-to-end tests

The suite drives the real debug binary as a brand-new user: isolated `LARP_HOME`, fake game
folder and fake installs, no network.

```bash
npm run e2e:build   # vite build + tauri build --debug --no-bundle
npm run e2e         # Playwright, attaches to the app over WebView2 CDP
npx playwright test -g "shared saves"   # single scenario
```

Tests live in `e2e/` (`fixtures/app.ts` launches and cleans up an instance per test). The
suite is **local-only**: on hosted CI runners `msedgewebview2` children outlive the kill and
keep the temp profile locked, so the next launch has no CDP port. CI keeps the Windows build,
type-check and Rust tests. `LARP_HOME` and `LARP_E2E` are test-only switches: the first moves
the launcher's data root, the second disables the single-instance guard.

## Where files live

```
%LOCALAPPDATA%\LarpLauncher\
  config.json            game folder/exe, console + GPU profile, env overrides
  state.json             installed tag per runner
  runners\<id>\          installed runners (or source checkouts)
  downloads\             in-flight downloads
  logs\launcher.log      launcher's own log (rotated at 4 MB)
  logs\runner-<id>.log   per-runner console history
  logs\game-<id>.log     the runner's raw stdout/stderr
```

## The runner catalog

Runners are data, not code: `src-tauri/runners.json` is embedded in the binary and parsed
into `RunnerProfile`. Adding a runner is a JSON entry.

```jsonc
{
  "id": "larp-nvidia",
  "name": "LarpCity (NVIDIA)",
  "tagline": "Stable Windows build with the full runtime package",
  "repo": "larpcity/larp",                 // GitHub owner/repo
  "kind": "release_zip",                   // release_zip | release_asset | source
  "assetInclude": "windows-nvidia-FULL|windows-FULL",  // alternatives: a|b, tokens: a,b
  "assetExclude": "amd,linux",
  "updateInclude": "windows-nvidia-UPDATE|windows-UPDATE",
  "stripRoot": true,                       // lift a single top-level folder out of the zip
  "launch": {
    "exe": "series-x.cmd",
    "exeX": "series-x.cmd",
    "exeS": "series-s.cmd",
    "args": "",                            // supports {game_exe}, {game_dir} and {console}
    "gameDirFile": false                   // the package reads game-dir.txt even for an exe entry
  },
  "preserve": ["data", "mods", "cache", "game-dir.txt", "settings.ini", "options.ini"],
  "accent": "cyan",
  "sizeHint": "~133 MB",
  "note": "Writes game-dir.txt for you, so configure.cmd is optional."
}
```

`release_asset` installs a bare file (ReVIctory publishes `victory.exe` with no zip).
`source` clones `gitUrl`, runs `buildCommands`, and uses `builtExe`.

VODKA is a `release_zip` (`vodka-win64.zip`). When the package carries
`vodka-launcher.exe` (it normally does), **Play opens that launcher** instead of starting
`vodka.exe` directly — its own settings, runtime installer and Play button are the supported
path. Packages without it fall back to the command line
(`vodka.exe run "<game_exe>" --execute --console series-s|series-x`), so the Series S/X toggle
still applies. When the install folder carries a portable `data\` or `cache\` beside the
executable, those are passed as `LARP_DATA_DIR` / `LARP_CACHE_DIR` unless you override them.

larp-more-better is also a `release_zip`, but one universal zip per tag
(`larp-more-better-<tag>-universal.zip`, wrapped in a single folder, so `stripRoot`). Its
**Play** runs `larp-launcher.exe --play`: the package's own desktop launcher resolves the
title, verifies the build and applies its pre-flight checks, then starts the game without a
window of its own — the same entry its Steam shortcuts use. That launcher reads the game
folder from `game-dir.txt` even though the entry is an `.exe`, which is what
`"gameDirFile": true` tells the launcher to write. It takes the console preset from
`options.ini` (`console = series-s`), which `"consoleIni": true` makes this launcher write
before every start — the `series-s.cmd` / `series-x.cmd` wrappers force one preset each and
skip the package's checks, so they are not used for Play. `BUILD.txt` carries a `version=`
line and that, not its prose first line, is what the card shows and compares.

The Series S/X toggle in Home therefore changes the game for that fork too, and the hardware
recommendation applies to any installed runner: each key is written into the ini that runner
actually keeps it in — `options.ini` for frame_rate/stream_budget/kept_textures/console, the
title's `data\<title id>\settings.ini` for texture_detail, upscaler, frame_generator,
frame_generation, nvapi_cvv and keep_graphics_pipelines — and a key a package does not expose
(VODKA has no `stream_budget`) is reported instead of silently dropped. The recommended
generator follows the card: `dlss` on 40/50-series, `mvfg` on 20/30-series (the driver refuses
DLSS-G there), `fsr` on Radeon and Arc.

VODKA's zip ships no D3D12/DLSS/SDL3 files: VODKA fetches them on demand. The card's menu has
**Install runtimes**, which runs the shipped `scripts\get-runtimes.ps1` (D3D12, DLSS,
Streamline, MFG, FSR, SDL3) and streams its progress into the console. Until
`D3D12\D3D12Core.dll` exists the launcher refuses to start it, because the title dies with
`D3D12SerializeVersionedRootSignature` / `0x887E0003` without the Agility runtime. The
downloader is wrapped so it still verifies hashes and signatures on Windows images whose
PowerShell lacks `Get-FileHash` / `Get-AuthenticodeSignature`.

## Sharing saves and the shader cache between runners

The forks all store progress under the same Xbox title id (`7952987A`) and the same
Connected Storage layout, so nothing needs converting — only the folders differ. LarpCity's
`bin\launch.ps1` pins `LARP_DATA_DIR` / `LARP_CACHE_DIR` to its own folder, so environment
variables cannot redirect it; VODKA honours them but keeps its data in
`%LOCALAPPDATA%\larp\data` when run directly. larp-more-better reads `data\` beside its
launcher.

Settings → Advanced → **Shared saves & shader cache** fixes that with directory junctions.
One runner **owns** the store and every other installed one links to it; the owner is the
first installed entry of `FAMILY` (`larp-nvidia`, `larp-amd`, `vodka`, `larp-more-better`),
so a PC with only VODKA and larp-more-better shares VODKA's folder — **no LarpCity install is
required**. A machine with a single runner has nothing to link and the card says so.

Before any change, each fork's existing saves are copied to a timestamped folder under the
launcher's data folder (`backups\shared-saves-<stamp>\<id>-data\`). The owner's saves win on
conflict, fork-only saves are merged in, each fork keeps its own `settings.ini`,
`options.ini` and crash logs, and the pipeline cache is linked only where a LarpCity install
holds it (VODKA's `cache\`; larp-more-better's `cache-v06\` is its own format and stays
local).

While the link is on, the launcher enforces one writer at a time: it refuses to start a
second fork (and refuses when `vodka.exe` / `larp.exe` / the title is already running
outside it), and it snapshots the save store before every launch, keeping the last five
copies under `backups\auto-saves-<stamp>\`. Linking is refused while any fork or the game is
running.

The link is a junction, so no administrator rights are needed and both launchers keep
working. To undo it, delete the junctions (`rmdir` on them removes the link, not the saves)
and the backups stay where they are. Pipeline cache entries are build-scoped, so a switch
between forks may still compile a few shaders of its own; saves are fully shared.

## Where the shader caches end up

Three different caches exist and only the first two belong to the launcher:

- **Runner pipeline cache** — `cache\` beside the runner (`%LOCALAPPDATA%\LarpLauncher\runners\<id>\cache`
  by default, or LarpCity's folder when you relocate the data folder, or the shared
  LarpCity cache after linking). VODKA is always started with `LARP_CACHE_DIR` pointing at
  its own `cache\`, which the launcher creates if needed — without it VODKA silently falls
  back to `%LOCALAPPDATA%\larp\cache` on the system drive.
- **VODKA saves** — `LARP_DATA_DIR` points at its `data\`; after linking, `data\7952987A`
  is a junction to LarpCity's saves.
- **NVIDIA driver shader cache** — `%LOCALAPPDATA%\NVIDIA\DXCache`, owned by the graphics
  driver, not by any runner. It stores up to 256 MB blobs and routinely grows to tens of
  GB. Settings → Storage → **NVIDIA shader cache** shows its size and can move it to
  another drive, leaving a junction behind (the cache is regenerable; no saves involved).

Forks can also write a cache *outside* their own folder. larp-more-better does: unless
`LARP_CACHE_DIR` is already set it picks `%LOCALAPPDATA%\larp-epoch3-frontier\cache-v06`
(`frontier/v06.rs:214` upstream), which is where several gigabytes end up on C:. The launcher
now pins `LARP_CACHE_DIR` to the runner's own `cache-v06` on every start, and the
**Shader & pipeline cache** card lists any such stray folder — size, path, owner — with a
**Move off C:** button. The move copies the files beside the runner, verifies the copy before
deleting anything, and leaves a junction, so the fork keeps its cache and nothing is
recompiled on the next start.

Settings → Storage → **Shader & pipeline cache** shows the runner cache every fork writes to,
its total and per-section sizes with the last write time, and per-runner rows that flag any
fork whose cache resolves outside it. Compiled pipeline blobs are keyed per build, so the
first VODKA run compiles its own set even when LarpCity's blobs are present; everything after
that loads from the shared folder.

## Crash diagnosis

When a runner exits with a non-zero code and the user did not press Stop, the launcher
classifies the code and shows a dialog:

| Code | Meaning | Typical advice |
|---|---|---|
| `0xC0000005` | Access violation | overlays/injectors, reinstall, clear cache |
| `0x887A0005` | GPU device removed | VRAM budget, shader heap, DRED, HAGS/page file |
| `0x887A0006` | GPU hang / TDR | shader/pipeline work, clocks, driver |
| `0x887A0007` | GPU device reset | driver/temperature/power |
| `0xC0000409` | Stack buffer overrun (fail-fast) | disable mods, reinstall |
| `0xC0000374` | Heap corruption | disable mods, reinstall |
| `0xC0000135` | Missing DLL | install VC++ runtime, reinstall package |
| `0xC000007B` | Bad image (32/64-bit) | reinstall, remove stray DLLs |
| `0xC0000006` | In-page I/O error | local disk, antivirus exclusions |
| `0xC000001D` | Illegal instruction | CPU/build mismatch |
| `0xE06D7363` | Unhandled C++ exception | read the log's last line |

For `0x887A0005` the dialog reads the runner's last `card's own in use N MB of a budget of
N MB` line and does the arithmetic from SETTINGS-GUIDE §7: at 94 % or more it puts VRAM
first (texture_detail down, then stream_budget by ~300 MB, then resolution); below 90 % it
says memory was not the limit and points at the shader heap, DRED, page file and frame
generation. Clearing the cache is deliberately **not** offered for device removals — the
guide is explicit that it does not help and only costs a pipeline rebuild.

Other log signals add causes/actions: `DXGI_ERROR_DEVICE_REMOVED`, `commit headroom is
low`, `keep_graphics_pipelines`, `0xbad00001` (DLSS-G not supported), `0xbad00004`
(unlocker breaking the upscaler), `frame rate over 100.00ms`, shader compile errors and
access-denied errors. Each report is saved to `logs\crash-<runner>-<timestamp>.txt`.

## Hardware detection and recommendations

`hardware.rs` reads the GPU/driver via WMI (VRAM via `nvidia-smi`, the registry
`HardwareInformation.qwMemorySize`, or `AdapterRAM` as a last resort), plus CPU, RAM, OS
build, HAGS state and page-file maximum. The recommendation follows the package's
SETTINGS-GUIDE:

| VRAM | Console | `stream_budget` |
|---|---|---|
| 16 GB+ | Series X | default |
| 12–15 GB | Series S | default (3977) |
| 8–11 GB | Series S | 2500 |
| 6–7 GB | Series S | 2000 |
| under 6 GB | Series S | 1800 |

**Apply writes every value the recommendation names, not just the budget:**

- `options.ini` — `frame_rate = 60`, `stream_budget` (the tier above, or `default`)
- `data\<title-id>\settings.ini` — `texture_detail` (`1 level down` on cards under
  12 GB, else `default`), `upscaler` (`dlss` for NVIDIA, `fsr` for AMD), `nvapi_cvv = on`
  for NVIDIA cards, `keep_graphics_pipelines` (`on` only when you have 64 GB RAM and
  16 GB+ VRAM, `off` otherwise)

Existing comments and other keys in both files are left untouched; only values that
actually change are reported. A fresh install has no `settings.ini` until the game has
run once — Apply still writes `options.ini` and tells you to launch once and apply again.

The same recommendation is surfaced on **Home** as a banner (headline plus the stream
budget, texture detail and upscaler that will be written) with **Apply** and **Details**
shortcuts. Both Home and Settings call the same `applyRecommendation` in the launcher hook,
so they cannot drift. The banner hides itself once the saved profile (console mode, GPU and
runner) already matches the machine — the proxy for "applied".


Notes flag AMD/Intel, Windows 10's D3D12 Agility requirement, a small page file, HAGS off,
keep_graphics_pipelines below 64 GB RAM, the NVIDIA shader-heap fix for cards ≤ 12 GB, and
DLSS-G on RTX 20/30 needing Streamline.

**Apply** saves the console/GPU/runner profile and writes `stream_budget` into the
installed runner's `options.ini` (comments and line endings preserved). Launch arguments
are not used for this: `series-x.cmd` forwards `%*` to `launch.ps1`, which builds its own
arguments from `options.ini`, so an `--stream-budget` passed by the launcher would be
ignored.

## Relocatable data folder

Everything the launcher owns can live on any drive: `runners/`, `downloads/`, `logs/`,
`config.json` and `state.json`. Settings → Storage → **Move…** picks a folder, probes it,
then moves the lot (rename on the same volume, copy + delete across volumes) with a
progress bar and a full rollback if anything fails. It refuses while a runner is running or
installing, and when the target lacks room for the data plus 1 GB of headroom.

A tiny `location.json` stays in `%LOCALAPPDATA%\LarpLauncher` and points at the chosen
folder, so the next start finds it. Moving back to the default removes the pointer. When
that pointer exists but the folder is missing (unplugged drive), startup falls back to the
AppData location instead of failing. A folder moved by an older build — which only carried
`runners/` and `downloads/` — is completed on the next start: the config, install records
and logs are copied over and the pointer is written.

Before moving, the target drive is checked and warns about:

- **less than 20 GB free** — shader/pipeline caching slows down and the game stutters;
- **network or removable drives** — thousands of small cache writes over a slow link;
- **mechanical media** — slower pipeline cache reads/writes than an SSD;
- **writability** and **enough free space for the move**.

The same warning appears on Home when the current data folder is in a bad state, with a
shortcut to Storage.

## Where a runner installs

Clicking **Install** asks for a destination folder and remembers it for next time
(`installParent` in the config). The folder is turned into `<picked>\<runner-id>`; picking
a folder already named after the runner installs straight into it. The archive and its
extraction scratch space are created beside the chosen folder (`.larp-downloads\`,
`.vodka.staging\`), so a big download never lands on the system drive by surprise.

Updates and reinstalls stay in the folder the runner already uses. Uninstalling deletes a
folder the launcher installed there; an adopted folder from another launcher is only
forgotten, never deleted.

## Reusing an install from another launcher (no reinstall)

If another launcher already installed a larpcity runner, point this launcher at that folder
and it keeps using it **in place** — nothing is copied or moved, and both launchers keep
working. Settings → Storage → **Use an existing install** scans the usual places (your game's
`cnf\*` folders, `%LOCALAPPDATA%\CNF-Larp*`, `%LOCALAPPDATA%\Vodka`, `%USERPROFILE%\Vodka`)
or use **Browse…** to pick the folder yourself (the one containing `series-x.cmd` or
`vodka.exe`).

A folder is recognised by its entry points, not its name:

- `series-x.cmd` / `series-s.cmd` → community build. A folder with `amd` in its name maps to
  the AMD runner, anything else to the NVIDIA runner.
- `vodka.exe` → VODKA (a folder that only kept the GUI maps `vodka-launcher.exe` to VODKA too).
- `victory.exe` → ReVIctory.

The launcher records the folder and its entry point (`source: adopted`), verifies it is
writable (the runner writes its cache and `options.ini` there) and shows the version from
`BUILD.txt`, the size and the file count before you commit. Play runs the folder where it is;
your saves, mods and cache never move. Uninstalling forgets the folder and leaves the files
alone. The launcher's own data folder is untouched by this.

A row is marked **In use** only when that exact folder is the one the launcher runs. If the
runner is installed elsewhere (for example a copy this launcher downloaded to AppData), the row
shows **Use** with a *switch* tag and the dialog names the folder it currently runs from — so
Storage never points at a folder the launcher isn't actually using. Switching leaves the old
copy on disk; delete it if you don't need it.

## Editing a runner's settings before launch

Every installed runner card has a ⋮ menu with **Settings…**. It reads both files that
control a launch:

- `options.ini` — `frame_rate`, `stream_budget`
- `data\<title-id>\settings.ini` — the `[picture]` and `[layer]` sections (language,
  resolution, upscaler, texture detail, frame generation, REFLEX, `nvapi_cvv`,
  `keep_graphics_pipelines`, …)

Each row renders as a dropdown when the file's own `; Values: …` comment lists allowed
values, otherwise as a text field. Saving writes only the keys you changed, keeps every
comment and section intact, and rejects values outside the documented list server-side
(so a bad `stream_budget` can't reach the runner's start script). The `[untested]` block is
hidden on purpose — those keys have no confirmed reader. Until the game has run once there is
no `settings.ini`; the dialog says so and the options.ini rows still work.

## DLSS frame generation (MFG unlocker)

Runners → ⋮ → **DLSS frame generation…** installs the guide's unlocker route without a
terminal. The dialog reports what is in place (`bin\streamline` runtime, `bin\mfg\winmm.dll`,
the two `launch.ps1` hooks, and the current upscaler/generator/multiplier), then:

- **Enable** runs the package's own `enable-dlss-fg.ps1 -LarpRoot <install>` — it downloads
  NVIDIA's Streamline release, copies the seven DLLs into `bin\streamline`, installs the
  unlocker DLL and adds `LARP_MFG_UNLOCKER` / `LARP_FG_BACKEND` to `bin\launch.ps1`. The
  script's output streams into the runner console, and `settings.ini` is then set to
  `upscaler = dlss`, `frame_generator = dlss`, `frame_generation = 2x`.
- **Revert** runs `revert-dlss-fg.ps1` when the package ships it; otherwise the launcher
  comments out the two launcher lines itself and switches `frame_generator = mvfg`.

Eligibility covers every RTX card: on RTX 20/30 the unlocker is what makes DLSS-G work at
all; on RTX 40/50 DLSS-G is native and the unlocker lifts the multiplier above 2x (3x–6x in
the F10 menu). The unlocker DLL is third-party and is not downloaded — the package must
ship `mfg\winmm.dll` beside the script, and the dialog refuses with that reason when it
cannot enable.

## Design notes

- Downloads are streamed to disk; progress is emitted as events, so the UI never blocks.
- The game's stdout/stderr go to a file, not a pipe: a slow reader cannot stall the game,
  and the game survives the launcher closing.
- Every long operation is cancellable, one per runner, and refuses to start while the
  runner is running or busy.
- Rust commands never hold a lock across an `await`; state is snapshotted first.

## Known gaps / next steps

- Launcher self-update (the app does not update itself yet).
- Save/mod folder browsing and a settings editor for `options.ini`/`controls.ini`.
- A per-runner log view is shared with the console; a dedicated history view is future work.
- Discord Rich Presence, gamepad navigation and localisation are not implemented.
- Only Windows is targeted today.

## License

GPL-3.0-only — see [LICENSE](LICENSE). Copyright (c) 2026 Larp Launcher contributors.

You may use, modify and redistribute this launcher, but anything you distribute that
includes it must also be licensed under the GPL-3.0 and make its complete source
available. Forks cannot be turned into closed-source products. The source of this project
lives at <https://github.com/atef1995/LarpLauncher>.

## Releasing

One command does the repetitive part — bump, lockfiles, checks, commit, tag, push, wait for
the workflow, verify the published assets:

```sh
npm run release 0.4.1                 # cut it
npm run release 0.4.1 -- --dry-run    # print every command, change nothing
npm run release 0.4.1 -- --no-push    # rehearse locally (bump, test, commit, tag)
npm run release 0.4.1 -- --e2e        # also run the Playwright suite first
npm run release 0.4.1 -- --local-install   # afterwards rebuild + reinstall the app here
```

`scripts/release.mjs` refuses to go on unless: you are on `master` with a clean tree and
nothing to pull, the version is greater than the current one and the tag does not exist yet,
`gh` is authenticated, only version files are staged, all five version carriers agree
(`package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`,
`src-tauri/tauri.conf.json`), and `cargo test --locked` plus the UI build pass. It then
waits for `release.yml` on the tag and checks the release left draft with the installer, its
`.sig` and `latest.json` (the file the in-app updater reads).

Patch notes come from `CHANGELOG.md`. The script requires a `## [<version>]` section there; if
it is missing it writes one from the commit subjects since the previous tag, so a release never
ships with a placeholder body. The section goes into the release commit, the annotated tag
message, and — once the workflow publishes — the GitHub release body itself via
`gh release edit`, which the script then reads back to confirm. Write that section by hand
when a release deserves prose; the generator is the floor, not the ceiling.

Under the hood `.github/workflows/release.yml` builds the Windows NSIS installer on the `v*`
tag and publishes the release; Actions → *release* → **Run workflow** builds the same
installer without creating a release. Neither the installer nor the updates are code-signed,
so SmartScreen warns on first run of a downloaded copy; signing needs a certificate wired
into `tauri.conf.json → bundle.windows.certificateThumbprint`.

`.github/workflows/ci.yml` runs on every push to `master` and on pull requests: `npm ci`,
`tsc --noEmit && vite build`, and the Rust test suite. CI runs on pushes only — it does not
run on pull requests' branches, so "no checks" on a PR is normal.

