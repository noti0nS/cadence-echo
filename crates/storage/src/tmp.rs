use domain::AppPaths;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::StorageError;

pub fn create_session_dir(paths: &AppPaths) -> Result<PathBuf, StorageError> {
    std::fs::create_dir_all(&paths.tmp_dir)?;
    let dir = paths.tmp_dir.join(format!("session-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn sweep_stale_sessions(paths: &AppPaths) -> Result<usize, StorageError> {
    if !paths.tmp_dir.exists() {
        return Ok(0);
    }
    let mut removed = 0;
    for entry in std::fs::read_dir(&paths.tmp_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("session-") && entry.path().is_dir() {
            if std::fs::remove_dir_all(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

pub fn remove_session_dir(session_dir: &Path) -> Result<(), StorageError> {
    if session_dir.exists() {
        std::fs::remove_dir_all(session_dir)?;
    }
    Ok(())
}
