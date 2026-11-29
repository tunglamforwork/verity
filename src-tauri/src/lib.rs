mod ipc;
mod setup;
mod state;

#[cfg(test)]
mod contract;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    setup::init_tracing();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| setup::init(app))
        .invoke_handler(tauri::generate_handler![
            ipc::project_create,
            ipc::project_list,
            ipc::project_get,
            ipc::project_pick_folder,
            ipc::task_create,
            ipc::task_list,
            ipc::task_get,
            ipc::task_update,
            ipc::task_start,
            ipc::task_complete,
            ipc::task_archive,
            ipc::worktree_create,
            ipc::worktree_list,
            ipc::worktree_remove,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
