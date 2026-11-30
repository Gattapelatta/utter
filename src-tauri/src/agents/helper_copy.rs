//! Windows: the copy of `utter-agent` that the agents' hooks run (spec 2026-12-01 §5.1). Its path
//! never changes, the installer never meets a helper at work, and without Utter it still runs
//! and does nothing.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    Unchanged,
    Updated,
}

/// The copy for this user: one for both agents.
pub fn path(home: &Path) -> PathBuf {
    home.join(".utter").join("bin").join("utter-agent.exe")
}

/// Helpers an earlier start replaced while they were at work. A busy one stays till the next start.
fn remove_old(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with("utter-agent.old-") || name.starts_with("utter-agent.new-")) && name.ends_with(".exe") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Puts `fresh` in the place of `dst`. Windows lets a running program be renamed, not overwritten,
/// so the old one steps aside first; if `fresh` cannot take its place, the old one comes back.
fn swap(fresh: &Path, dst: &Path, old: &Path) -> std::io::Result<()> {
    let had = dst.exists();
    if had {
        std::fs::rename(dst, old)?;
    }
    if let Err(e) = std::fs::rename(fresh, dst) {
        if had {
            let _ = std::fs::rename(old, dst);
        }
        return Err(e);
    }
    Ok(())
}

fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Makes the copy at `dst` the same as `src`. On an error the earlier copy stays as it was.
pub fn refresh(src: &Path, dst: &Path) -> Result<CopyOutcome, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("read the new helper: {e}"))?;
    let dir = dst.parent().ok_or("no folder")?;
    remove_old(dir);
    if std::fs::read(dst).is_ok_and(|current| current == bytes) {
        return Ok(CopyOutcome::Unchanged);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("make the folder: {e}"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let mark = format!("{}-{now}", std::process::id());
    let fresh = dir.join(format!("utter-agent.new-{mark}.exe"));
    let old = dir.join(format!("utter-agent.old-{mark}.exe"));
    let done = write_whole(&fresh, &bytes).and_then(|()| swap(&fresh, dst, &old));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("replace the helper: {e}"));
    }
    let _ = std::fs::remove_file(&old);
    Ok(CopyOutcome::Updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// A new helper (`src`) and the place of its copy.
    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let src = home.path().join("installed.exe");
        std::fs::write(&src, "one").unwrap();
        let dst = path(home.path());
        (home, src, dst)
    }

    #[test]
    fn the_copy_lives_in_the_users_folder() {
        assert_eq!(path(Path::new("home")), Path::new("home").join(".utter").join("bin").join("utter-agent.exe"));
    }

    #[test]
    fn refresh_makes_the_copy() {
        let (_home, src, dst) = setup();
        assert_eq!(refresh(&src, &dst), Ok(CopyOutcome::Updated));
        assert_eq!(std::fs::read(&dst).unwrap(), b"one");
        assert_eq!(names(dst.parent().unwrap()), ["utter-agent.exe"]);
    }

    #[test]
    fn refresh_leaves_the_same_copy_alone() {
        let (_home, src, dst) = setup();
        refresh(&src, &dst).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::File::options().write(true).open(&dst).unwrap().set_modified(old).unwrap();
        assert_eq!(refresh(&src, &dst), Ok(CopyOutcome::Unchanged));
        assert_eq!(std::fs::metadata(&dst).unwrap().modified().unwrap(), old);
    }

    #[test]
    fn refresh_replaces_an_older_copy_and_cleans_up() {
        let (_home, src, dst) = setup();
        refresh(&src, &dst).unwrap();
        let dir = dst.parent().unwrap();
        // Left by an earlier start, when the old helper was still at work; and a file not ours.
        std::fs::write(dir.join("utter-agent.old-123.exe"), "zero").unwrap();
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        std::fs::write(&src, "two").unwrap();
        assert_eq!(refresh(&src, &dst), Ok(CopyOutcome::Updated));
        assert_eq!(std::fs::read(&dst).unwrap(), b"two");
        assert_eq!(names(dir), ["notes.txt", "utter-agent.exe"]);
        // Leftovers go even when the copy itself is up to date.
        std::fs::write(dir.join("utter-agent.old-456.exe"), "one").unwrap();
        assert_eq!(refresh(&src, &dst), Ok(CopyOutcome::Unchanged));
        assert_eq!(names(dir), ["notes.txt", "utter-agent.exe"]);
    }

    #[test]
    fn refresh_without_a_new_helper_keeps_the_old_one() {
        let (home, src, dst) = setup();
        refresh(&src, &dst).unwrap();
        assert!(refresh(&home.path().join("missing.exe"), &dst).is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"one");
    }

    #[test]
    fn a_failed_swap_puts_the_old_helper_back() {
        let (_home, src, dst) = setup();
        refresh(&src, &dst).unwrap();
        let dir = dst.parent().unwrap();
        assert!(swap(&dir.join("not-there.exe"), &dst, &dir.join("utter-agent.old-1.exe")).is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"one");
        assert_eq!(names(dir), ["utter-agent.exe"]);
    }
}
