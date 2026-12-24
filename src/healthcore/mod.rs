pub mod db;
pub mod metrics;
pub mod protocol;
pub mod server;
pub mod simulate;

use std::path::PathBuf;

/// OmniView keeps user data in `%LOCALAPPDATA%\OmniView` and switches to a
/// portable folder next to the EXE when `portable.flag` is present.
pub fn data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable.flag").is_file() {
                return dir.join("data");
            }
        }
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("OmniView")
}

/// HealthCore SQLite file: next to the EXE in portable mode, otherwise in the
/// normal OmniView data directory.
pub fn db_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable.flag").is_file() {
                return dir.join("healthcore.db");
            }
        }
    }
    data_dir().join("healthcore.db")
}
