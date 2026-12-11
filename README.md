# Larp Launcher

A fast, self-healing launcher for larp runners: it installs, verifies, updates and launches
prebuilt release packages (or builds one from source), with the runner's console streamed
straight into the window.

Tauri v2 (Rust core) + React 19 + TypeScript + Tailwind CSS v4.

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
    "args": ""                             // supports {game_exe} and {game_dir}
  },
  "preserve": ["data", "mods", "cache", "game-dir.txt", "settings.ini", "options.ini"],
  "accent": "cyan",
  "sizeHint": "~133 MB",
  "note": "Writes game-dir.txt for you, so configure.cmd is optional."
}
```

`release_asset` installs a bare file (ReVIctory publishes `victory.exe` with no zip).
`source` clones `gitUrl`, runs `buildCommands`, and uses `builtExe`.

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

Runners, their caches and downloads can live on any drive. Settings → Storage → **Move…**
picks a folder, probes it, then moves `runners/` and `downloads/` (rename on the same
volume, copy + delete across volumes) with a progress bar and a rollback if anything fails.
It refuses while a runner is running or installing, and when the target lacks room for the
data plus 1 GB of headroom. Config and logs stay in `%LOCALAPPDATA%`.

Before moving, the target drive is checked and warns about:

- **less than 20 GB free** — shader/pipeline caching slows down and the game stutters;
- **network or removable drives** — thousands of small cache writes over a slow link;
- **mechanical media** — slower pipeline cache reads/writes than an SSD;
- **writability** and **enough free space for the move**.

The same warning appears on Home when the current data folder is in a bad state, with a
shortcut to Storage.

## Reusing an install from another launcher (no reinstall)

If another launcher already installed a larpcity runner, point this launcher at that folder
and it keeps using it **in place** — nothing is copied or moved, and both launchers keep
working. Settings → Storage → **Use an existing install** scans the usual places (your game's
`cnf\*` folders and `%LOCALAPPDATA%\CNF-Larp*`) or use **Browse…** to pick the folder yourself
(the one containing `series-x.cmd`).

A folder is recognised by its entry points, not its name:

- `series-x.cmd` / `series-s.cmd` → community build. A folder with `amd` in its name maps to
  the AMD runner, anything else to the NVIDIA runner.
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

## Releasing (GitHub Actions)

`.github/workflows/release.yml` builds the Windows NSIS installer and attaches it to a
**draft** GitHub release when a `v*` tag is pushed:

```sh
git tag v0.1.0
git push origin v0.1.0
```

Actions → *release* → **Run workflow** builds the same installer without creating a release
and uploads it as a workflow artifact. Before tagging, keep the version in step in
`package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` (Tauri uses the conf's
version for the bundle) and commit `src-tauri/Cargo.lock`, which the workflow builds with
`--locked`.

`.github/workflows/ci.yml` runs on every push to `main` and on pull requests: `npm ci`,
`tsc --noEmit && vite build`, and the Rust test suite. The release job runs the same checks
before it builds.

The installer is not code-signed, so SmartScreen warns on first run of a downloaded copy;
signing would need a Windows code-signing certificate wired into
`tauri.conf.json → bundle.windows.certificateThumbprint`.

