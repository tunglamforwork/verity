//! Startup: logging, the data directory, and the database.

use std::error::Error;
use std::path::{Path, PathBuf};

use tauri::{App, Manager};

use crate::state::Services;
use crate::watch;

const APP_DIR_NAME: &str = "Verity";
const DB_FILES: [&str; 3] = ["verity.db", "verity.db-wal", "verity.db-shm"];

/// Log to stderr. File logging with rotation arrives in Phase 6.
pub fn init_tracing() {
    // `try_init` so a second call (for example in tests) is harmless.
    let _ = tracing_subscriber::fmt().try_init();
}

/// `%LOCALAPPDATA%\Verity` on Windows, or `VERITY_DATA_DIR` when set (for
/// trying a branch or testing without touching your own data).
///
/// Local, not roaming: a live SQLite database must not be synced between
/// machines.
pub fn data_dir(app: &App) -> Result<PathBuf, tauri::Error> {
    if let Some(dir) = std::env::var_os(DATA_DIR_VAR).filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(app.path().local_data_dir()?.join(APP_DIR_NAME))
}

const DATA_DIR_VAR: &str = "VERITY_DATA_DIR";

fn uses_default_data_dir() -> bool {
    std::env::var_os(DATA_DIR_VAR).is_none_or(|d| d.is_empty())
}

/// Tauri `setup` hook: create the data directory, open the database, run
/// migrations and register the services. Failing here aborts startup with a
/// clear error rather than leaving a window that cannot work.
pub fn init(app: &mut App) -> Result<(), Box<dyn Error>> {
    let dir = data_dir(app)?;
    std::fs::create_dir_all(&dir)?;
    tracing::info!(data_dir = %dir.display(), "starting Verity");

    // Early builds kept the database in Tauri's default (roaming) app-data
    // directory. Carry it over rather than silently starting empty (never
    // into a folder named by `VERITY_DATA_DIR`).
    if uses_default_data_dir()
        && let Ok(legacy) = app.path().app_data_dir()
    {
        adopt_legacy_database(&legacy, &dir)?;
    }

    let events = std::sync::Arc::new(crate::events::TauriVerificationEvents::new(
        app.handle().clone(),
    ));
    let services = tauri::async_runtime::block_on(Services::open(&dir, events))?;
    services.manage(app);

    // Runs a previous session left queued or running can never finish
    // (their processes ended with it): record that before the UI asks.
    let recovered =
        tauri::async_runtime::block_on(app.state::<crate::ipc::Verifications>().recover());
    match recovered {
        Ok(0) => {}
        Ok(n) => tracing::warn!(runs = n, "marked interrupted verification runs as failed"),
        Err(err) => tracing::error!(%err, "could not recover interrupted verification runs"),
    }
    app.manage(watch::registry());

    // Watchers start in the background; a slow or failing one must not hold
    // up the window.
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move { watch::watch_all(&handle).await });

    // Notice agent processes that exit, for the life of the app.
    tauri::async_runtime::spawn(crate::ipc::reconcile_sessions(app.handle().clone()));
    Ok(())
}

/// Move a database from `legacy` into `dir`, but only when `dir` has none.
fn adopt_legacy_database(legacy: &Path, dir: &Path) -> std::io::Result<()> {
    if dir.join(DB_FILES[0]).exists() || !legacy.join(DB_FILES[0]).exists() {
        return Ok(());
    }
    for name in DB_FILES {
        let from = legacy.join(name);
        if from.exists() {
            std::fs::rename(&from, dir.join(name))?;
        }
    }
    tracing::info!(from = %legacy.display(), to = %dir.display(), "moved existing database");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str, body: &str) {
        std::fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn moves_all_database_files_when_the_new_location_is_empty() {
        let root = tempfile::tempdir().unwrap();
        let (legacy, dir) = (root.path().join("old"), root.path().join("new"));
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        touch(&legacy, "verity.db", "db");
        touch(&legacy, "verity.db-wal", "wal");

        adopt_legacy_database(&legacy, &dir).unwrap();

        assert_eq!(
            std::fs::read_to_string(dir.join("verity.db")).unwrap(),
            "db"
        );
        assert!(dir.join("verity.db-wal").exists());
        assert!(!legacy.join("verity.db").exists());
    }

    #[test]
    fn never_overwrites_an_existing_database() {
        let root = tempfile::tempdir().unwrap();
        let (legacy, dir) = (root.path().join("old"), root.path().join("new"));
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        touch(&legacy, "verity.db", "old");
        touch(&dir, "verity.db", "current");

        adopt_legacy_database(&legacy, &dir).unwrap();

        assert_eq!(
            std::fs::read_to_string(dir.join("verity.db")).unwrap(),
            "current"
        );
        assert!(legacy.join("verity.db").exists());
    }

    #[test]
    fn does_nothing_without_a_legacy_database() {
        let root = tempfile::tempdir().unwrap();
        let (legacy, dir) = (root.path().join("old"), root.path().join("new"));
        std::fs::create_dir_all(&dir).unwrap();

        adopt_legacy_database(&legacy, &dir).unwrap();

        assert!(!dir.join("verity.db").exists());
    }
}
