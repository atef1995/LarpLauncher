# Plan: stop the launcher from freezing ("not responding") when the Settings pages open

## Goal

The installed launcher must never block its window while it measures folders: opening
Settings, clicking the Storage/Advanced tabs, or re-entering Settings must stay interactive,
and the numbers must still show up.

## Evidence gathered so far (reproduced on this machine)

* Installed build: `%LOCALAPPDATA%\Programs\LarpLauncher\Larp Launcher.exe`, 0.2.0.
  Data root `B:\LarpLauncher` (from `%LOCALAPPDATA%\LarpLauncher\location.json`).
* Launching it fresh and sampling the process every 2 s:

  ```
  powershell -NoProfile -Command "
    $p = Start-Process 'C:\Users\atefm\AppData\Local\Programs\LarpLauncher\Larp Launcher.exe' -PassThru
    $prev = $p.CPU
    for ($i=0; $i -lt 40; $i++) { Start-Sleep 2; $p.Refresh()
      '{0}s cpu+{1} responding={2}' -f (($i+1)*2), [math]::Round($p.CPU-$prev,2), $p.Responding
      $prev = $p.CPU }"
  ```

  Observed: `responding=True` up to ~20 s, then `responding=False` for minutes while the main
  thread burned ~100 % of one core. That is Windows' "app is not responding" condition.
* The shader/pipeline cache that the UI measures is big:

  ```
  B:\Games\Grand Theft Auto VI\game\cnf\CNF-Larp-Community\cache
    files=425491 dirs=1031 bytes=24385988341 (22.7 GiB)
  ```

  Walking it takes ~1 s warm; cold (spinning disk, antivirus, first visit) it is several
  seconds to tens of seconds. The walkers are called **twice** per pane (`sections` + total).

## Root causes (all confirmed by reading the code)

1. **The size walks run on the UI thread.** In Tauri v2 a `#[tauri::command]` that is *not*
   `async` is dispatched on the main thread; only `async` commands + `spawn_blocking` move the
   work off it. These commands are sync and walk directories:

   | Command | File | Work |
   |---|---|---|
   | `cache_report_cmd` | `src-tauri/src/shared.rs:593` | `util::dir_size` over the shared cache (22.7 GiB / 425k files) plus once per section |
   | `driver_cache_info` | `src-tauri/src/driver_cache.rs:162` | `util::dir_size` over `%LOCALAPPDATA%\NVIDIA\DXCache` (can be 32 GB) |
   | `scan_installs` | `src-tauri/src/migrate.rs:206` | `is_dir()`/`metadata()` over a list of candidate installs |
   | `inspect_install`, `import_install`, `frame_gen_status` | `migrate.rs`, `frame_gen.rs` | file checks, PowerShell spawn |

   The repo already has the right pattern next door: `runner_disk`, `disk_info`,
   `hardware_info`, `clear_cache` are `async` + `tokio::task::spawn_blocking`
   (`src-tauri/src/commands.rs:540`, `:704`, `:646`, `:660`).

2. **The frontend fires all three heavy commands on every Settings mount and on every tab
   click, with no cache and no in-flight guard.**
   `src/pages/Settings.tsx:64-78` (`useEffect(..., [])`) invokes `sharedSaves()`,
   `driverCacheInfo()`, `cacheReport()`; `src/pages/Settings.tsx:298-311` invokes
   `driverCacheInfo()` + `cacheReport()` again whenever the Storage tab is selected and
   `sharedSaves()` for Advanced. Clicking Home → Settings → Storage re-runs the 22.7 GiB walk
   three times in a row. Because the UI thread is blocked, nothing repaints — the user sees a
   frozen window, not a spinner.

3. **`util::dir_size` follows junctions and has no protection against a link pointing back
   into the tree** (`src-tauri/src/util.rs:211`). `data\7952987A` and `cache` *are* junctions
   in this app (AGENTS.md), so the walk can double-count or, with a self-referencing link,
   never terminate — the 100 %-CPU spin. It also calls `p.is_dir()` (an extra `stat`) per
   entry instead of using the `DirEntry` metadata it already has, roughly doubling syscalls
   on 425k files.

4. **Misleading UI while loading.** `src/pages/Settings.tsx:879` shows "Checking…" but
   `:937` shows "Not created yet — start a game once" when `driverCache` is merely still
   loading. There is no loading state at all.

## Architecture / approach

Make every folder-size measurement asynchronous: async Tauri commands that hop to
`tokio::task::spawn_blocking`, a junction-safe `dir_scan` walker in `util.rs`, and a small
process-wide size cache (`size_cache.rs`) with a 30 s TTL plus explicit invalidation after
anything moves or deletes files. On the frontend, one deduplicated `loadStorageInfo()` in
`useLauncher` feeds Settings, so mounts and tab clicks reuse a warm result instead of
blocking the window; the panes render real loading states.

## Tasks

Work top to bottom, one commit per task group (T1-T2, T3-T4, T5, T6, T7, T8-T10).
Run `cargo test --manifest-path src-tauri/Cargo.toml --locked` after every Rust task.

### T1 (RED) - failing test for a junction-safe walker

Edit `src-tauri/src/util.rs`. Add at the bottom, next to the existing inline tests (if there
is no `#[cfg(test)] mod tests` yet in this file, add one):

```rust
#[cfg(test)]
mod scan_tests {
    use super::*;

    #[test]
    fn dir_scan_counts_files_and_does_not_follow_junctions() {
        let root = std::env::temp_dir().join(format!("ll-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/one.bin"), vec![0u8; 10]).unwrap();
        std::fs::write(root.join("a/b/two.bin"), vec![0u8; 5]).unwrap();

        assert_eq!(dir_size(&root), 15);

        // A junction back into the tree must not be walked a second time.
        let link = root.join("loop");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&root)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false);
        if made {
            assert_eq!(dir_size(&root), 15, "junction target counted twice");
            let _ = std::fs::remove_dir(&link);
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
```

Run:

```bash
cargo test --manifest-path src-tauri/Cargo.toml --locked dir_scan
```

Expected: compile error `cannot find function dir_size` is NOT expected (it exists); the new
test compiles only after T2 adds `dir_scan`. If you add the test before `dir_scan` exists it
fails to compile - that is the RED step. Add the test and the code in one commit if the
compile error is noisy (the assertion above is the real RED: it must fail with
`junction target counted twice` against the current `dir_size`).

### T2 (GREEN) - `DirScan` + junction-safe `dir_scan` in `src-tauri/src/util.rs`

Replace the current `pub fn dir_size` (around line 211) with:

```rust
/// Files and bytes under `path`. This is the hot path behind the Storage and
/// Advanced panes, so the walk must always come back: it never descends into a
/// junction or symlink, because the shared cache/data folders are junctions and
/// a link pointing back into the tree would never end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirScan {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
}

pub fn dir_scan(path: &Path) -> DirScan {
    let mut scan = DirScan::default();
    let mut stack: Vec<PathBuf> = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                scan.dirs += 1;
                stack.push(entry.path());
            } else if let Ok(meta) = entry.metadata() {
                scan.files += 1;
                scan.bytes += meta.len();
            }
        }
    }
    scan
}

pub fn dir_size(path: &Path) -> u64 {
    dir_scan(path).bytes
}
```

`util.rs` already imports `std::fs` and `std::path::{Path, PathBuf}` - no new imports needed.

Run:

```bash
cargo test --manifest-path src-tauri/Cargo.toml --locked dir_scan
```

Expected: `test scan_tests::dir_scan_counts_files_and_does_not_follow_junctions ... ok`.

If it fails with "junction target counted twice", Rust is not reporting the junction as a
symlink through `DirEntry::file_type()` on this toolchain. Then change the guard to the
helper the rest of the codebase already trusts (AGENTS.md):

```rust
fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
}
```

and use `if is_link(&entry.path()) { continue; }` before the `is_dir()` branch.

Commit: `Walk folder sizes without following junctions`.

### T3 (RED) - failing test for the size cache

New file `src-tauri/src/size_cache.rs`:

```rust
//! Remembers folder sizes so re-entering a pane does not re-walk 400k files.

use crate::util::{dir_scan, DirScan};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long a measured size is reused before the folder is walked again.
pub const TTL: Duration = Duration::from_secs(30);

struct Entry {
    scan: DirScan,
    at: Instant,
}

fn store() -> &'static Mutex<HashMap<PathBuf, Entry>> {
    static STORE: OnceLock<Mutex<HashMap<PathBuf, Entry>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

/// Measured size of `path`, re-walked only when `force` is set or the entry is
/// older than [`TTL`].
pub fn scan(path: &Path, force: bool) -> DirScan {
    let key = key(path);
    if !force {
        if let Ok(map) = store().lock() {
            if let Some(entry) = map.get(&key) {
                if entry.at.elapsed() < TTL {
                    return entry.scan;
                }
            }
        }
    }
    let fresh = dir_scan(path);
    if let Ok(mut map) = store().lock() {
        map.insert(key, Entry { scan: fresh, at: Instant::now() });
    }
    fresh
}

/// Drops one folder's measurement.
pub fn invalidate(path: &Path) {
    if let Ok(mut map) = store().lock() {
        map.remove(&key(path));
    }
}

/// Drops every measurement. Call after anything that moves, installs or deletes
/// files, so the panes cannot show a stale total.
pub fn invalidate_all() {
    if let Ok(mut map) = store().lock() {
        map.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-sizecache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reuses_a_measurement_until_it_is_invalidated() {
        let dir = temp("reuse");
        std::fs::write(dir.join("a.bin"), vec![0u8; 100]).unwrap();
        assert_eq!(scan(&dir, false).bytes, 100);

        std::fs::write(dir.join("b.bin"), vec![0u8; 50]).unwrap();
        assert_eq!(scan(&dir, false).bytes, 100, "cached value must be reused");
        assert_eq!(scan(&dir, true).bytes, 150, "force must re-walk");

        invalidate(&dir);
        assert_eq!(scan(&dir, false).bytes, 150);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
```

Register the module in `src-tauri/src/lib.rs` next to `mod shared;`:

```rust
mod size_cache;
```

Run:

```bash
cargo test --manifest-path src-tauri/Cargo.toml --locked sizecache
```

Expected: `test size_cache::tests::reuses_a_measurement_until_it_is_invalidated ... ok`
(RED first only if you create the file without the body - do the file in one go and treat
T3+T4 as one commit).

### T4 - commit the cache module

```bash
cargo test --manifest-path src-tauri/Cargo.toml --locked
git add src-tauri/src/size_cache.rs src-tauri/src/lib.rs
git commit -m "Cache folder sizes behind a short TTL"
```

### T5 (RED->GREEN) - `cache_report_cmd` off the UI thread

`src-tauri/src/shared.rs`:

1. Add imports at the top:

```rust
use tauri::{Manager, State};
```

2. Change the signature and body of the reporter and command (currently `shared.rs:530` and
   `:593`). Replace the two `dir_size` calls inside `cache_report` and make the command async:

```rust
pub fn cache_report(state: &AppState, force: bool) -> CacheReport {
    // ... unchanged up to the sections loop ...
            sections.push(CacheSection {
                name: entry.file_name().to_string_lossy().to_string(),
                bytes: crate::size_cache::scan(&path, force).bytes,
                modified_unix: modified_unix(&path),
            });
    // ...
    CacheReport {
        path: cache.to_string_lossy().to_string(),
        bytes: crate::size_cache::scan(cache, force).bytes,
        // ... rest unchanged ...
    }
}

#[tauri::command]
pub async fn cache_report_cmd(
    app: tauri::AppHandle,
    force: Option<bool>,
) -> Result<CacheReport, String> {
    tokio::task::spawn_blocking(move || {
        let state = app
            .try_state::<AppState>()
            .ok_or_else(|| "launcher state is not ready".to_string())?;
        Ok(cache_report(&state, force.unwrap_or(false)))
    })
    .await
    .map_err(|e| e.to_string())?
}
```

`State` stays imported for the other commands in the file; `AppState` is already imported.

Fix the one other caller (`shared.rs` enables nothing else; `cache_report` is only called by
the command and by tests, so no other call site changes).

Run:

```bash
cargo build --manifest-path src-tauri/Cargo.toml --locked
```

Expected: builds; `cache_report_cmd` now returns a `Result`, which the frontend already
handles through `invoke`.

### T6 - `driver_cache_info` off the UI thread, measuring the real folder

`src-tauri/src/driver_cache.rs`:

```rust
fn info(path: &Path, force: bool) -> DriverCache {
    // ... unchanged up to `real` ...
    DriverCache {
        path: path.to_string_lossy().to_string(),
        // Measure where the files really are: after a move `path` is a junction,
        // and the walker deliberately does not descend into links.
        bytes: crate::size_cache::scan(&real, force).bytes,
        // ... rest unchanged ...
    }
}

#[tauri::command]
pub async fn driver_cache_info(force: Option<bool>) -> Option<DriverCache> {
    tokio::task::spawn_blocking(move || {
        let path = source()?;
        path.exists().then(|| info(&path, force.unwrap_or(false)))
    })
    .await
    .ok()
    .flatten()
}
```

At the end of `move_driver_cache`, after the move succeeds and before returning the report,
add `crate::size_cache::invalidate_all();` (a moved cache invalidates every pane total).

Run:

```bash
cargo build --manifest-path src-tauri/Cargo.toml --locked
```

Expected: builds; no remaining `info(&src)` / `info(&path)` single-argument calls.

### T7 - invalidate cached sizes after mutations

Add `crate::size_cache::invalidate_all();` in:

* `src-tauri/src/commands.rs` `install_runner` (after a successful install),
* `src-tauri/src/commands.rs` `uninstall_runner` (after the folder is gone),
* `src-tauri/src/commands.rs` `clear_cache` (after `remove_dir_all`),
* `src-tauri/src/commands.rs` `move_data_folder` (after the move),
* `src-tauri/src/driver_cache.rs` `move_driver_cache` (from T6).

Run `cargo test --manifest-path src-tauri/Cargo.toml --locked` and commit with
`Measure folder sizes off the main thread`.

### T8 - one deduplicated loader in `src/lib/useLauncher.ts`

Add to the type imports at the top: `CacheReport`, `DriverCache`, `SharedStatus`.

Above `export function useLauncher()` add:

```ts
/// Storage panes read sizes that can take seconds to walk, so they share one
/// fetch with a short freshness window instead of re-walking on every mount.
const STORAGE_TTL_MS = 30_000;

export type StorageInfo = {
  shared: SharedStatus | null;
  driver: DriverCache | null;
  cache: CacheReport | null;
};
```

Inside the hook (next to the other `useState`/`useRef` calls):

```ts
  const [storageLoading, setStorageLoading] = useState(false);
  const storageRef = useRef<StorageInfo>({ shared: null, driver: null, cache: null });
  const storageAt = useRef(0);
  const storageInflight = useRef<Promise<StorageInfo> | null>(null);

  const loadStorageInfo = useCallback(async (force = false): Promise<StorageInfo> => {
    if (storageInflight.current) return storageInflight.current;
    if (!force && Date.now() - storageAt.current < STORAGE_TTL_MS) return storageRef.current;

    setStorageLoading(true);
    const run = (async () => {
      const [shared, driver, cache] = await Promise.all([
        api.sharedSaves().catch(() => null),
        api.driverCacheInfo().catch(() => null),
        api.cacheReport().catch(() => null),
      ]);
      const next: StorageInfo = { shared, driver, cache };
      storageRef.current = next;
      storageAt.current = Date.now();
      return next;
    })();

    storageInflight.current = run;
    try {
      return await run;
    } finally {
      storageInflight.current = null;
      setStorageLoading(false);
    }
  }, []);
```

Add `storageLoading, loadStorageInfo` to the object the hook returns.

Update `src/lib/api.ts`:

```ts
  driverCacheInfo: (force = false) => invoke<DriverCache | null>("driver_cache_info", { force }),
  cacheReport: (force = false) => invoke<CacheReport>("cache_report_cmd", { force }),
```

Validate:

```bash
npx tsc --noEmit
```

Expected: no output.

### T9 - Settings uses the loader, and shows a real loading state

`src/pages/Settings.tsx`:

1. Replace the mount effect at lines 64-78 with:

```tsx
  const loadStorageInfo = launcher.loadStorageInfo;
  useEffect(() => {
    let alive = true;
    void loadStorageInfo().then((info) => {
      if (!alive) return;
      setShared(info.shared);
      setDriverCache(info.driver);
      setCacheReport(info.cache);
    });
    return () => {
      alive = false;
    };
  }, [loadStorageInfo]);
```

2. Replace the tab handler block at lines 298-311 with:

```tsx
          onValueChange={(next) => {
            setTab(next);
            if (next === "advanced") {
              void loadStorageInfo().then((info) => setShared(info.shared));
            }
            if (next === "storage") {
              void loadStorageInfo().then((info) => {
                setDriverCache(info.driver);
                setCacheReport(info.cache);
              });
            }
          }}
```

3. Make the two placeholders tell the truth (`Settings.tsx:879`, `:937`). Add
   `const storageLoading = launcher.storageLoading;` next to the other `const` lines near the
   top of the component, then:

```tsx
              {!cacheReport ? (
                <p className="text-muted-foreground">
                  {storageLoading ? "Calculating…" : "Checking…"}
                </p>
```

```tsx
              {!driverCache ? (
                <p className="text-muted-foreground">
                  {storageLoading
                    ? "Calculating…"
                    : "Not created yet — start a game once, then come back here."}
                </p>
```

4. Optional (only if the user asks for it): a `Recalculate` ghost button in the Storage card
   header calling `void loadStorageInfo(true)`.

Validate:

```bash
npm run build
```

Expected: `✓ built in …` with no TypeScript errors.

Commit frontend as `Load storage panes without blocking the window`.

### T10 - e2e sanity

```bash
npm run e2e:build
npx playwright test -g "shared saves"
```

Expected: the spec passes; the Storage pane still shows the shared path and sizes, i.e. the
async command still answers the same shape.

### T11 - diagnostics for the separate startup spin (do this before declaring victory)

The fresh-start freeze also burned 100 % CPU on one thread for minutes *without* any click,
which none of the above explains. Capture the stack instead of guessing:

1. Build a symbolized binary: `npm run e2e:build` (produces
   `src-tauri/target/debug/larp-launcher.exe` with a `.pdb` **and** the embedded UI).
2. Launch it, wait until it stops answering, then attach **once** (a second attach on the
   same process fails with `Win32 error 0n87`):

   ```bash
   powershell -NoProfile -Command "$p=Get-Process 'larp-launcher'; $p.Id"
   "/c/Program Files (x86)/Windows Kits/10/Debuggers/x64/cdb.exe" -p <PID> -c "!runaway 1; ~*k 20; qd"
   ```

3. Read the stack of the thread with the highest time from `!runaway`. Expected outcomes:
   * frames inside `dir_scan`/`dir_size` -> already fixed by T2/T5/T6; confirm by re-running
     the T12 probe.
   * frames inside `process::launch`/`install`/a `tokio` worker -> open a follow-up task with
     the stack text; do not keep adding fixes blindly.

### T12 - verify on the installed build

```bash
npm run app:build
```

Install the NSIS package from `src-tauri/target/release/bundle/nsis`, then with the app open
click Home -> Settings -> Storage -> Advanced -> Settings -> Storage and sample the process:

```bash
powershell -NoProfile -Command "1..25 | % { (Get-Process 'Larp Launcher').Responding; Start-Sleep -Milliseconds 300 }"
```

Expected: 25 `True` lines (previously the first Storage click produced `False` lines for
seconds). Sizes appear within a second on the second visit because of the TTL cache.

## Tests / validation summary

| Step | Command | Expected |
|---|---|---|
| Rust unit tests | `cargo test --manifest-path src-tauri/Cargo.toml --locked` | all pass, including `dir_scan_counts_files_and_does_not_follow_junctions` and `reuses_a_measurement_until_it_is_invalidated` |
| Types | `npx tsc --noEmit` | no output |
| Frontend build | `npm run build` | `✓ built`, no TS errors |
| e2e | `npm run e2e:build && npx playwright test -g "shared saves"` | pass |
| Responsiveness | the PowerShell sampler in T12 | 25 × `True` |
| Installed behaviour | T12 | numbers show, no "not responding" banner |

## Risks, tradeoffs, open questions

* **Junction-skipping changes numbers.** A fork whose `cache` is a junction to the shared
  cache will no longer count those bytes in its own pane. That is the honest number (the
  shared total is shown once, and the "Shared" badge says so), but it is a visible change; if
  the user wants the old inflated totals, report the link target explicitly instead of
  walking it.
* **30 s staleness.** Sizes can lag real disk state by up to 30 s; the TTL plus
  `invalidate_all()` on install/uninstall/move/clear covers the cases that matter.
* **Sync-command assumption.** If the manual check in T12 still shows `False` on the first
  Storage click, the command is not the only blocker; add `#[tauri::command(async)]` and
  re-measure before changing anything else.
* **Open question:** the unprompted startup spin (T11) may be a second bug (a background
  loop spamming the event loop). Do not close the issue until T10/T11 produce a stack.
* Not in scope (YAGNI): pushing a background "sizes updated" event, incremental scanning, or
  a watcher. Only do that if a pane is still slow with the cache in place.
