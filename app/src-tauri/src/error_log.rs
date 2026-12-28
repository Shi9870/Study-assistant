//! errors.log in the app's data folder: failures that must not stop the app
//! but should be diagnosable later. The file never grows past `MAX_BYTES`:
//! when a line would take it past, only the newest `KEEP_BYTES` (from a
//! line start) are kept. Lines hold no secrets or personal data.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

pub const FILE_NAME: &str = "errors.log";
pub const MAX_BYTES: u64 = 1024 * 1024;
pub const KEEP_BYTES: usize = 512 * 1024;

/// One writer at a time, so two failures cannot trim the file at once.
static WRITING: Mutex<()> = Mutex::new(());

/// Appends `line` to errors.log in `dir`.
pub fn append(dir: &Path, line: &str) -> io::Result<()> {
    append_capped(&dir.join(FILE_NAME), line, MAX_BYTES, KEEP_BYTES)
}

fn append_capped(path: &Path, line: &str, max: u64, keep: usize) -> io::Result<()> {
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size + line.len() as u64 <= max {
        return fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(line.as_bytes());
    }
    let old = fs::read(path).unwrap_or_default();
    let mut kept = newest(&old, keep).to_vec();
    kept.extend_from_slice(line.as_bytes());
    let tail = &kept[kept.len().saturating_sub(max as usize)..];
    // Written beside it and moved over it, so a crash leaves the old file
    // or the new one, never half of one.
    let tmp = path.with_extension("log.tmp");
    fs::write(&tmp, tail)?;
    fs::rename(&tmp, path)
}

/// The last `keep` bytes of `log`, starting after a line break so no line
/// is cut in half (empty if one line alone is longer).
fn newest(log: &[u8], keep: usize) -> &[u8] {
    if log.len() <= keep {
        return log;
    }
    let start = log.len() - keep;
    if start > 0 && log[start - 1] == b'\n' {
        return &log[start..];
    }
    match log[start..].iter().position(|&b| b == b'\n') {
        Some(i) => &log[start + i + 1..],
        None => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sa-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn newest_keeps_whole_lines_from_the_end() {
        assert_eq!(newest(b"aa\nbb\ncc\n", 100), b"aa\nbb\ncc\n");
        assert_eq!(newest(b"aa\nbb\ncc\n", 6), b"bb\ncc\n");
        assert_eq!(newest(b"aa\nbb\ncc\n", 5), b"cc\n");
        assert_eq!(newest(b"aaaaaaaa\n", 4), b"");
    }

    #[test]
    fn appends_until_the_cap_then_keeps_the_newest_lines() {
        let dir = temp_dir("errlog");
        let path = dir.join(FILE_NAME);
        for i in 0..5 {
            append_capped(&path, &format!("line {i}\n"), 40, 20).unwrap();
        }
        // 5 lines of 7 bytes = 35: under the cap, nothing dropped.
        assert_eq!(fs::read(&path).unwrap().len(), 35);
        append_capped(&path, "line 5\n", 40, 20).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, "line 3\nline 4\nline 5\n");
        assert!(!dir.join("errors.log.tmp").exists());
        for i in 6..100 {
            append_capped(&path, &format!("line {i}\n"), 40, 20).unwrap();
            assert!(fs::metadata(&path).unwrap().len() <= 40);
        }
        assert!(fs::read_to_string(&path).unwrap().ends_with("line 99\n"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_longer_than_the_cap_keeps_only_its_end() {
        let dir = temp_dir("errlog-long");
        let path = dir.join(FILE_NAME);
        append_capped(&path, "old\n", 10, 5).unwrap();
        append_capped(&path, &format!("{}\n", "x".repeat(30)), 10, 5).unwrap();
        assert_eq!(fs::read(&path).unwrap().len(), 10);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_real_cap_is_one_megabyte() {
        let dir = temp_dir("errlog-mb");
        let path = dir.join(FILE_NAME);
        fs::write(&path, "x\n".repeat(MAX_BYTES as usize / 2)).unwrap();
        append(&dir, "newest\n").unwrap();
        let size = fs::metadata(&path).unwrap().len();
        assert!(size <= KEEP_BYTES as u64 + 7, "{size}");
        assert!(fs::read_to_string(&path).unwrap().ends_with("x\nnewest\n"));
        let _ = fs::remove_dir_all(&dir);
    }
}
