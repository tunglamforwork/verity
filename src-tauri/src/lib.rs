mod ipc;

use tauri::Manager;
use verity_git::GitCli;
use verity_storage::{Database, ProjectRepository, TaskRepository};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt::init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let db_path = app.path().app_data_dir()?.join("verity.db");
            let db = tauri::async_runtime::block_on(Database::open(&db_path))?;
            tracing::info!(path = %db_path.display(), "database ready");
            app.manage(ipc::Projects::new(
                ProjectRepository::new(&db),
                GitCli::new(),
            ));
            app.manage(ipc::Tasks::new(
                TaskRepository::new(&db),
                ProjectRepository::new(&db),
            ));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ipc::project_create,
            ipc::project_list,
            ipc::project_get,
            ipc::task_create,
            ipc::task_list,
            ipc::task_get,
            ipc::task_update,
            ipc::task_start,
            ipc::task_complete,
            ipc::task_archive,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
