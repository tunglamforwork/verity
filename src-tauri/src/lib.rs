mod events;
mod ipc;
mod setup;
mod state;
mod watch;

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
            ipc::agent_session_detect,
            ipc::agent_session_start,
            ipc::agent_session_stop,
            ipc::agent_session_list,
            ipc::change_set_capture,
            ipc::change_set_list,
            ipc::change_set_diff,
            ipc::verification::profile_list,
            ipc::verification::profile_create,
            ipc::verification::profile_update,
            ipc::verification::profile_delete,
            ipc::verification::profile_approve,
            ipc::verification::profile_suggest,
            ipc::verification::verification_start,
            ipc::verification::verification_cancel,
            ipc::verification::verification_get,
            ipc::verification::verification_list,
            ipc::criteria::criterion_checks_list,
            ipc::criteria::criterion_checks_set,
            ipc::criteria::criterion_review,
            ipc::criteria::verification_evaluate,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                watch::stop_all_blocking(app);
            }
        });
}
