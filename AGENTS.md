# AGENTS.md — Larp Launcher

Tauri v2 desktop launcher (Rust core + React 19/Vite/Tailwind v4 UI, Windows-only) that
installs, updates, verifies and launches larp/CNF runners, adopts installs from other
launchers, and diagnoses crashes. The Rust core owns all file/process/network work; the UI
only calls it through `invoke`. GPL-3.0-only.

## Dev environment

- Windows 10/11 x64 with WebView2, Node 20+ (CI uses 22), Rust stable MSVC toolchain.
- `npm install` once. Dev window: `npm run app:dev` (Vite on fixed port 1420 + `tauri dev`).
- `src-tauri/src/state.rs` picks the data root: `%LOCALAPPDATA%\LarpLauncher` by default, or
  the folder named by `location.json` (config.json, state.json, runners, downloads, logs).
  Tests must not touch it — see "Tests".

## Build & test

```bash
npm run build                                  # tsc --noEmit && vite build (exactly what CI runs)
npx tsc --noEmit                               # types only
cargo test --manifest-path src-tauri/Cargo.toml --locked   # CI command
cargo test --manifest-path src-tauri/Cargo.toml            # local, if Cargo.lock changed
npm run app:build                              # NSIS installer in src-tauri/target/release/bundle
```

End-to-end tests (real Tauri window over CDP, isolated `LARP_HOME`):

```bash
npm run e2e:build   # npm run build && tauri build --debug --no-bundle
npm run e2e         # Playwright, e2e/*.spec.ts
npx playwright test -g "shared saves"
```

There is no unit-test runner for the frontend and no lint/format step configured. Don't run blanket
`cargo fmt`; match the existing style (inline `#[cfg(test)] mod tests`, `Result<T, String>`
errors, comments explaining the why).

## Layout

- `src-tauri/src/`: `commands.rs` (all `#[tauri::command]`), `mods.rs` + `mods.json` (mod
  index, per-runner install manifest, ViceHook prerequisite), `update.rs` (its own release
  check), `install.rs` (download/stage/swap),
  `process.rs` (launch/stop), `state.rs` (paths/config/records), `catalog.rs` + `runners.json`
  (runner profiles), `migrate.rs` (foreign installs), `shared.rs` (save/cache junctions),
  `driver_cache.rs` (NVIDIA DXCache), `crash.rs` (diagnosis), `storage.rs` (path moves),
  `benchmark.rs` (portwatchvi.org FPS + leaderboard scrape, 6 h disk cache),
  `util.rs` (atomic write, args, sha256, zip).
- `src/`: `pages/` (Home, Runners, Settings), `components/` (+ shadcn-style `components/ui/`),
  `lib/api.ts` (thin `invoke` wrappers), `lib/types.ts` (mirrors Rust camelCase serde),
  `lib/useLauncher.ts` (all app state/actions).
- Runner data lives on disk, not in git: `runners.json` is embedded with `include_str!` in
  `catalog.rs`; adding a runner is a JSON entry (`id`, `repo`, `kind`, asset matchers,
  `launch.exe/args` with `{game_exe}` `{game_dir}` `{console}`, optional `runtimes`).

## Conventions

- Frontend: function components + hooks; pages receive `launcher: Launcher`
  (`ReturnType<typeof useLauncher>`); imports use the `@/` alias; styling is Tailwind v4
  classes with shadcn tokens, no CSS modules.
- Backend: state via `AppState` (`config: Mutex<Config>`, records, runtime map); errors are
  human-readable `String`s surfaced as toasts; long output goes through
  `state.emit_log` / `launcher_log`, never `println!`.
- Version lives in three files and must match: `package.json`, `src-tauri/Cargo.toml`,
  `src-tauri/tauri.conf.json`.

## Pitfalls

- **Port 1420 is strict.** A stale `larp-launcher.exe` or Vite process keeps it bound; kill
  the app process and the :1420 listener before restarting dev, or `tauri dev` fails.
- **runners.json is embedded at compile time.** After editing it, restart `tauri dev` (the
  watcher does not always rebuild for it).
- **Register every new command** in `src-tauri/src/lib.rs` `generate_handler![]`; otherwise
  Rust warns "function is never used" and the UI's `invoke` rejects at runtime.
- **Tailwind source pins:** `src/styles.css` lists explicit `@source` globs because automatic
  detection fails here. A new top-level folder without a pin produces a UI with no utilities.
- **Pipeline cache keys are build-scoped.** Sharing the folder is not the same as reusing
  blobs: each fork compiles its own set once (`cache_report_cmd` exposes the folder, sizes
  and whether each runner resolves inside it). Never copy or force blobs between builds.
- **portwatchvi.org has no JSON API.** `/api/*`, `/gpu/<slug>.json` and the `?_rsc=` variants
  all answer HTML, so `benchmark.rs` scrapes two server-rendered tables with plain string
  matching (no `regex` dependency). When the markup moves the parsers return `None` and the
  panel hides itself; `cargo test -- --ignored scrapes_the_live_site` is the check to re-run.
- **Junctions are directories.** `data\7952987A` and `cache` may be junctions to another
  install. Use `shared::remove_link`, never `remove_dir_all`, on a linked path — the latter
  deletes the user's saves. Check `symlink_metadata().file_type().is_symlink()`.
- **Windows-only APIs:** `tasklist`, `mklink /J`, `GetDiskFreeSpaceExW`, `CREATE_NO_WINDOW`.
  Don't replace them with cross-platform equivalents that don't exist on MSVC.
- **E2E runs use `LARP_HOME` and `LARP_E2E`.** The first moves the launcher's data root
  (and the Windows-wide `larp` root used by the sharing test), the second disables the
  single-instance guard. Build with `tauri build --debug --no-bundle` — a plain
  `cargo build` binary serves the dev URL and has no embedded UI to drive.
- **Long downloads/installs** run through the cancellation token from `AppState::begin`;
  keep `emit_progress` flowing or the UI looks hung.

## Tests

Add regression tests next to the code (`#[cfg(test)] mod tests`). Use
`std::env::temp_dir().join(format!("ll-<name>-{}", std::process::id()))`, clean up at the end,
and never point them at `%LOCALAPPDATA%` or real game folders.

## Release

`npm run release <version>` cuts a release: it bumps the version in the three files and both
lockfiles, runs `cargo test --locked` + the UI build, commits only version files, tags
`v<version>`, pushes, then waits for `release.yml` and checks the release left draft with the
installer, its `.sig` and `latest.json`. Patch notes are a section in `CHANGELOG.md`; the script
writes one from the commits since the previous tag when it is missing and publishes it as the
release body. `--dry-run`, `--no-push`, `--e2e` and `--local-install` are in
`scripts/release.mjs`.

Push a `v*` tag by hand (or run the workflow manually) and `.github/workflows/release.yml` builds the
NSIS installer and opens a draft release. CI on `main`/`master` runs `npm ci`,
`npm run build`, and `cargo test --locked`.
