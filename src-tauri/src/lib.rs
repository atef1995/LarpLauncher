mod benchmark;
mod catalog;
mod commands;
mod config;
mod crash;
mod frame_gen;
mod hardware;
mod github;
mod install;
mod driver_cache;
mod migrate;
mod mods;
mod shared;
mod process;
mod runner_settings;
mod size_cache;
mod state;
mod storage;
mod update;
mod util;

use tauri::Manager;

pub fn run() {
    let mut builder = tauri::Builder::default();
    // End-to-end tests launch several isolated instances; the single-instance
    // guard would hand the second launch to the first one.
    if std::env::var_os("LARP_E2E").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .setup(|app| {
            let state = state::AppState::init()
                .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            // A crash or power loss mid-install leaves staging folders behind.
            // Removing them on start keeps the runner list honest.
            if let Ok(entries) = std::fs::read_dir(state.runners_dir()) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.ends_with(".staging") || name.contains(".old-") {
                        let _ = std::fs::remove_dir_all(entry.path());
                    }
                }
            }
            state.launcher_log("launcher started");
            app.manage(state);

            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_process::init())?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::save_settings,
            commands::pick_executable,
            commands::pick_folder,
            driver_cache::driver_cache_info,
            driver_cache::move_driver_cache,
            shared::cache_report_cmd,
            shared::adopt_stray_cache,
            shared::shared_saves,
            shared::enable_shared_saves,
            shared::refresh_save_copy,
            commands::install_runner,
            commands::install_runtimes,
            commands::cancel_install,
            commands::launch_runner,
            commands::stop_runner,
            commands::uninstall_runner,
            commands::check_updates,
            update::app_update,
            commands::open_folder,
            commands::read_logs,
            commands::runner_disk,
            commands::hardware_info,
            commands::portwatch_benchmarks,
            commands::apply_recommendation,
            runner_settings::read_runner_settings,
            runner_settings::write_runner_settings,
            frame_gen::frame_gen_status,
            frame_gen::enable_frame_generation,
            frame_gen::install_frame_gen_files,
            frame_gen::disable_frame_generation,
            commands::clear_cache,
            commands::disk_info,
            commands::move_data_folder,
            mods::mods_catalog,
            mods::install_mod,
            mods::mod_updates,
            mods::update_mod,
            mods::update_mods,
            mods::uninstall_mod,
            mods::open_url,
            migrate::scan_installs,
            migrate::inspect_install,
            migrate::import_install,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
