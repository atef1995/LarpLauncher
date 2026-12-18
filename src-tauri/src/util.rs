use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use sha2::{Digest, Sha256};

/// Removes ANSI escape sequences and carriage returns from a log line.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(n) = chars.next() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\r' || c == '\x07' {
            continue;
        }
        out.push(c);
    }
    out
}

/// Writes a file by writing a sibling temp file first, so a crash mid-write
/// can never leave a truncated config behind.
pub fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    // Windows replace can fail with a sharing violation while antivirus or an
    // indexer has the file open. Retry, then fall back to copying over the
    // existing file — never delete the old file, or a failed write loses it.
    let mut last: Option<std::io::Error> = None;
    for attempt in 0..5u64 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last = Some(error);
                std::thread::sleep(std::time::Duration::from_millis(40 * (attempt + 1)));
            }
        }
    }
    match fs::copy(&tmp, path) {
        Ok(_) => {
            let _ = fs::remove_file(&tmp);
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(last.unwrap_or(error))
        }
    }
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 256];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Extracts a zip safely (no path traversal) into `dest`.
pub fn extract_zip(zip_path: &Path, dest: &Path) -> Result<u64, String> {
    let file = fs::File::open(zip_path).map_err(|e| format!("open zip: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("read zip: {e}"))?;
    fs::create_dir_all(dest).map_err(|e| format!("create {}: {e}", dest.display()))?;

    let mut written: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("zip entry {i}: {e}"))?;
        let Some(rel) = entry.enclosed_name() else {
            continue; // unsafe path: skip
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut f = fs::File::create(&out).map_err(|e| format!("create {}: {e}", out.display()))?;
        std::io::copy(&mut entry, &mut f).map_err(|e| format!("extract {}: {e}", out.display()))?;
        written += entry.size();
    }
    Ok(written)
}

/// Many releases wrap everything in one top-level folder (larp ships `Larp\`).
/// This lifts that folder's children up so the profile's exe paths are stable.
pub fn lift_single_root(dir: &Path) -> Result<(), String> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    if entries.len() != 1 {
        return Ok(());
    }
    let only = &entries[0];
    if !only.is_dir() {
        return Ok(());
    }
    let staging = dir.join("__lift__");
    fs::rename(only, &staging).map_err(|e| format!("lift: {e}"))?;
    for entry in fs::read_dir(&staging).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = dir.join(entry.file_name());
        let _ = fs::remove_dir_all(&target);
        let _ = fs::remove_file(&target);
        fs::rename(entry.path(), &target).map_err(|e| format!("lift {}: {e}", target.display()))?;
    }
    fs::remove_dir(&staging).map_err(|e| e.to_string())?;
    Ok(())
}

/// Moves a directory, falling back to copy+delete across volumes.
pub fn move_dir(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            copy_dir(from, to)?;
            fs::remove_dir_all(from).map_err(|e| format!("remove {}: {e}", from.display()))?;
            Ok(())
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| format!("copy {}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// Splits a Windows command line into arguments, honouring double quotes.
pub fn split_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut has_token = false;
    for c in input.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                has_token = true;
            }
            ' ' | '\t' if !quoted => {
                if has_token {
                    out.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            _ => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        out.push(cur);
    }
    out
}

pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut idx = 0;
    while size >= 1024.0 && idx < UNITS.len() - 1 {
        size /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{size:.1} {}", UNITS[idx])
    }
}

/// Files and bytes under a folder. This is the hot path behind the Storage and
/// Advanced panes, so the walk has to come back: it never descends into a
/// junction or symlink, because the shared cache/data folders are junctions and
/// a link pointing back into the tree would otherwise recurse forever.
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
            // Symlinks and junctions: never follow them (a junction to a cache
            // on another drive would be counted, or worse, looped).
            if file_type.is_symlink() || is_reparse(&entry.path()) {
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

/// True for a junction or symlink: `metadata()` follows those, so ask the link.
pub fn is_reparse(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    fs::symlink_metadata(path)
        .map(|meta| meta.file_attributes() & 0x400 != 0)
        .unwrap_or(false)
}

pub fn dir_size(path: &Path) -> u64 {
    dir_scan(path).bytes
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Canonical Windows paths come back as `\\?\C:\...`; strip the extended
/// prefix so DriveInfo and the UI show a normal path.
pub fn clean_windows_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Sets `key = value` in an INI file while keeping comments, order and line endings.
/// Returns the new content and whether an existing key was replaced.
pub fn set_ini_value(content: &str, key: &str, value: &str) -> (String, bool) {
    let mut out = String::new();
    let mut replaced = false;
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let is_comment = trimmed.starts_with('#') || trimmed.starts_with(';');
        if !is_comment {
            if let Some(eq) = trimmed.find('=') {
                let existing = trimmed[..eq].trim();
                if existing.eq_ignore_ascii_case(key) {
                    let newline = if line.ends_with("\r\n") {
                        "\r\n"
                    } else if line.ends_with('\n') {
                        "\n"
                    } else {
                        ""
                    };
                    out.push_str(&format!("{existing} = {value}{newline}"));
                    replaced = true;
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    if !replaced {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str("\r\n");
        }
        out.push_str(&format!("{key} = {value}\r\n"));
    }
    (out, replaced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_scan_counts_files_and_does_not_follow_junctions() {
        let root = std::env::temp_dir().join(format!("ll-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/one.bin"), vec![0u8; 10]).unwrap();
        std::fs::write(root.join("a/b/two.bin"), vec![0u8; 5]).unwrap();

        assert_eq!(dir_size(&root), 15);

        // A junction pointing back into the tree must not be walked again: the
        // shared cache/data folders are junctions, and a loop like this one
        // would keep a naive walker (and the whole window) busy forever.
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

    #[test]
    fn splits_quoted_arguments() {
        assert_eq!(
            split_args(r#"run "C:\Games\My Game\game.exe" --execute"#),
            vec!["run", r"C:\Games\My Game\game.exe", "--execute"]
        );
        assert_eq!(split_args("   "), Vec::<String>::new());
        assert_eq!(split_args("--a  --b"), vec!["--a", "--b"]);
    }

    #[test]
    fn strips_ansi_and_carriage_returns() {
        assert_eq!(strip_ansi("\u{1b}[31mred\u{1b}[0m\r"), "red");
        assert_eq!(strip_ansi("plain text"), "plain text");
    }

    #[test]
    fn lifts_a_single_top_level_folder() {
        let root = std::env::temp_dir().join(format!("ll-lift-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let inner = root.join("Larp").join("bin");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("larp.exe"), b"x").unwrap();

        lift_single_root(&root).unwrap();

        assert!(root.join("bin").join("larp.exe").exists());
        assert!(!root.join("Larp").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sets_ini_values_without_touching_comments() {
        let source = "; a comment\r\nframe_rate = 60\r\nstream_budget = default\r\n";
        let (out, replaced) = set_ini_value(source, "stream_budget", "2500");
        assert!(replaced);
        assert!(out.contains("; a comment"));
        assert!(out.contains("stream_budget = 2500\r\n"));
        assert!(out.contains("frame_rate = 60\r\n"));

        let (out2, replaced2) = set_ini_value("frame_rate = 60\n", "stream_budget", "2000");
        assert!(!replaced2);
        assert!(out2.contains("stream_budget = 2000"));
    }

    #[test]
    fn atomic_write_replaces_existing_content() {
        let dir = std::env::temp_dir().join(format!("ll-atomic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.json");

        atomic_write(&file, b"first").unwrap();
        atomic_write(&file, b"second").unwrap();

        assert_eq!(fs::read_to_string(&file).unwrap(), "second");
        assert!(!file.with_extension("tmp").exists(), "temp file must not linger");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strips_extended_path_prefixes() {
        assert_eq!(
            clean_windows_path(Path::new(r"\\?\C:\Games\X")),
            PathBuf::from(r"C:\Games\X")
        );
        assert_eq!(
            clean_windows_path(Path::new(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\server\share")
        );
        assert_eq!(
            clean_windows_path(Path::new(r"C:\Games\X")),
            PathBuf::from(r"C:\Games\X")
        );
    }
}

