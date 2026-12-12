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
        map.insert(
            key,
            Entry {
                scan: fresh,
                at: Instant::now(),
            },
        );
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
