// Library root so the app builds as both a desktop binary and a Tauri library.
#[cfg(test)]
mod acl_tests;
mod app;
mod commands;
mod domain;
mod infra;
#[cfg(test)]
mod ipc_parity_tests;
#[cfg(test)]
mod layer_tests;
mod mcp;
#[cfg(test)]
mod tool_path_tests;
mod platform;
mod services;
#[cfg(test)]
mod test_support;

use app::storage_session::Storage;
use app::window_state;
use commands::settings;

const STORAGE_CHANGED: &str = "storage-changed";
const TRASH_SWEEP: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub fn run() {
    if std::env::args_os().nth(1).is_some_and(|a| a == "--backup") {
        std::process::exit(services::backup::run_headless(std::env::args_os().nth(2)));
    }
    if std::env::args_os().nth(1).is_some_and(|a| a == "--sync") {
        std::process::exit(services::sync::run_headless(std::env::args_os().nth(2)));
    }
    if std::env::args_os().nth(1).is_some_and(|a| a == "--watch") {
        std::process::exit(services::watch::run_headless(std::env::args_os().nth(2)));
    }
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|a| a == services::preview::PDF_FLAG) {
        services::preview::render_pdf_headless(std::env::args_os().nth(2), std::env::args_os().nth(3), std::env::args_os().nth(4));
    }
    if std::env::args_os().nth(1).is_some_and(|a| a == "--mcp") {
        std::process::exit(mcp::run_headless(std::env::args_os().nth(2)));
    }
    let arg = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let cwd = std::env::current_dir().unwrap_or_default();
    let storage = Storage::resolve(cwd.clone());

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(storage)
        .register_uri_scheme_protocol(services::extensions::sandbox_page::SCHEME, |_ctx, _request| services::extensions::sandbox_page::response())
        .register_uri_scheme_protocol(services::preview::media::SCHEME, |ctx, request| {
            use tauri::Manager;
            let app = ctx.app_handle();
            services::preview::media::response(app.state::<Storage>().root().ok().as_deref(), |marker| commands::base_of(app, marker).ok(), &request)
        })
        .setup(move |app| {
            use tauri::Manager;
            // Before this launch adds its storage to the list, so the list still holds only what older versions opened.
            services::settings_trust::seed();
            let remembered = infra::storage::pointer::app_file(app.handle()).ok().and_then(|f| infra::storage::pointer::read(&f));
            let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf));
            let state = app.state::<Storage>();
            state.reset(infra::storage::location::launch_start(arg, remembered, cwd, exe_dir));
            if let Ok(root) = state.root() {
                infra::storage::pointer::remember(app.handle(), &root);
                if let Some(window) = app.get_webview_window("main") {
                    window.set_title(&commands::window_title(&infra::storage::rename::folder_name(&root)))?;
                }
            }
            std::thread::spawn(|| services::preview::thumb_cache::prune(&services::preview::thumb_cache::dir()));
            let held = app.handle().clone();
            // What a closed session left in the trash goes to the Recycle Bin first; after that, each deletion once its two hours are up.
            std::thread::spawn(move || {
                let mut older_than = None;
                let mut reported = std::collections::HashSet::new();
                loop {
                    if let Ok(root) = held.state::<Storage>().root() {
                        // A drive without a Recycle Bin fails the same entry every pass, so only a failure the last pass did not have is logged.
                        let failures: std::collections::HashSet<String> = services::held_trash::flush(&root, older_than, platform::recycle::send_many_to_recycle_bin).into_iter().collect();
                        for failure in failures.difference(&reported) {
                            crate::log_error!("Could not send a held deletion to the Recycle Bin: {failure}");
                        }
                        reported = failures;
                    }
                    older_than = Some(services::held_trash::HOLD);
                    std::thread::sleep(TRASH_SWEEP);
                }
            });
            let handle = app.handle().clone();
            let emitter = app.handle().clone();
            app.manage(services::watch::GuiWatch::start(
                move || handle.state::<Storage>().root().ok(),
                move |event| {
                    use tauri::Emitter;
                    if let Err(e) = emitter.emit(STORAGE_CHANGED, event) {
                        crate::log_error!("Could not send {STORAGE_CHANGED}: {e}");
                    }
                },
            ));
            // Only Downloads is watched: the other native folders are kept out of daily use, so they are read again on a refresh.
            let marker = services::downloads::ROOT;
            match commands::base_of(app.handle(), marker) {
                Ok(dir) => {
                    let emitter = app.handle().clone();
                    services::watch::watch_system_folder(dir, move || {
                        use tauri::Emitter;
                        if let Err(e) = emitter.emit("fm://downloads-changed", marker) {
                            crate::log_error!("Could not send fm://downloads-changed: {e}");
                        }
                    });
                }
                Err(e) => crate::log_error!("No {marker} folder to watch: {e}"),
            }
            match app::ui_bridge::UiBridge::start(app.handle()) {
                Ok(bridge) => {
                    app.manage(bridge);
                }
                Err(e) => crate::log_error!("UI bridge unavailable, so ui_* tools will report the app as closed: {e}"),
            }
            if let Some(window) = app.get_webview_window("main") {
                window_state::restore(&window);
                let saved = window.clone();
                window.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                        window_state::save(&saved);
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_storage,
            commands::load_tree,
            commands::list_children,
            commands::stream_children,
            commands::cancel_listing,
            commands::open_node,
            commands::reveal_node,
            commands::refresh,
            commands::check_root,
            commands::rename_node,
            commands::set_node_type,
            commands::add_node,
            commands::add_child,
            commands::add_plain_folder,
            commands::reorder_plan,
            commands::reorder_ids,
            commands::move_folder,
            commands::preview_invalid,
            commands::resolve_invalid,
            commands::inspect_delete,
            commands::delete_node,
            commands::skip_version,
            commands::set_node_details,
            commands::set_node_tags,
            commands::set_node_output,
            commands::set_outcome_default,
            commands::create_template,
            commands::deliver_output,
            commands::restore_output,
            commands::set_node_hidden,
            commands::set_review_automation,
            commands::plan_automations,
            commands::open_properties_window,
            commands::grow_properties_window,
            commands::prepare_menu_popup,
            commands::menu_popup_screen,
            commands::place_menu_popup,
            commands::hide_menu_popup,
            commands::pass_menu_clicks,
            commands::focus_main_window,
            commands::item_properties,
            commands::item_totals,
            commands::support_nodes,
            commands::outcome_defaults,
            commands::add_support_node,
            commands::remove_support_node,
            commands::open_dictionary_window,
            commands::read_dictionary,
            commands::check_dictionary,
            commands::save_dictionary,
            commands::build_dictionary_ai,
            commands::cancel_dictionary_build,
            commands::apply_automations,
            commands::list_hidden_choices,
            commands::set_favorite,
            commands::set_important,
            commands::set_link_hidden,
            commands::file_image,
            commands::list_downloads,
            commands::folder_sizes,
            commands::system_folders,
            commands::open_download,
            commands::copy_downloads,
            commands::reveal_download,
            commands::rename_download,
            commands::create_download_folder,
            commands::paste_into_downloads,
            commands::delete_downloads,
            commands::drop_into_downloads,
            commands::place_in_native,
            commands::pin_dictionary_file,
            commands::rename_dictionary_entry,
            commands::check_batch_target,
            commands::download_image,
            commands::rename_file,
            commands::delete_file,
            commands::copy_items,
            commands::move_files_in,
            commands::cancel_transfer,
            commands::pause_transfer,
            commands::fit_transfer_window,
            commands::dismiss_transfer_window,
            commands::begin_delete,
            commands::pdf_page,
            commands::undo_delete,
            commands::count_held_deletions,
            commands::erase_held_deletions,
            commands::end_delete,
            commands::create_file_shortcut_in,
            commands::answer_copy,
            commands::set_user_flag,
            settings::get_settings,
            settings::set_setting,
            settings::pending_settings,
            settings::confirm_settings,
            settings::open_link,
            settings::set_window_effect,
            commands::check_update,
            commands::start_update,
            commands::search_nodes,
            commands::list_favorites,
            commands::list_review,
            commands::list_worknodes,
            commands::set_board,
            commands::can_undo_project_sort,
            commands::undo_project_sort,
            commands::search_disk,
            commands::search_files,
            commands::cancel_search,
            commands::suggest_search,
            commands::start_debug_log,
            commands::stop_debug_log,
            commands::log_debug,
            commands::open_logs_folder,
            commands::open_devtools,
            settings::reset_settings,
            commands::backup_now,
            commands::backup_if_due,
            commands::list_backups,
            commands::restore_backup,
            commands::backup_schedule,
            commands::rename_storage,
            commands::revert_storage_rename,
            commands::storage_health,
            commands::use_latest_backup,
            commands::prepare_scan,
            commands::change_storage_path,
            commands::known_storages,
            commands::forget_storage,
            commands::create_storage,
            commands::rename_listed_storage,
            commands::move_listed_storage,
            commands::reveal_storage,
            commands::storage_locations,
            commands::storage_rename_status,
            commands::sync_schedule,
            commands::scheduled_task_problems,
            commands::list_extensions,
            commands::set_extension_enabled,
            commands::read_extension_entry,
            commands::remove_extension,
            commands::list_registry,
            commands::install_registry_extension,
            commands::inspect_extension_repo,
            commands::install_inspected_extension,
            commands::run_intake,
            commands::acknowledge_intake,
            commands::check_support_upgrade,
            commands::apply_support_upgrade,
            commands::finish_support_upgrade,
            commands::migrate_names_plan,
            commands::migrate_names_apply,
            commands::migrate_names_can_undo,
            commands::migrate_names_undo,
            commands::check_extra_reviews,
            commands::merge_extra_review,
            commands::drop_files,
            commands::drop_copies,
            commands::paste_files,
            commands::start_drag_out,
            commands::create_shortcut_in,
            commands::answer_ui_request,
            commands::ai_clients,
            commands::console_names,
            commands::get_custom_commands,
            commands::set_custom_commands,
            commands::run_console_command,
            commands::folder_info,
            commands::ai_connect,
            commands::ai_disconnect,
            commands::ai_restart_client,
            commands::ai_config_snippet,
        ])
        .build(tauri::generate_context!())
        .expect("error while running Folder Manager")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                use tauri::Manager;
                if let Some(watcher) = app.try_state::<services::watch::GuiWatch>() {
                    watcher.shutdown();
                }
                if let Some(bridge) = app.try_state::<app::ui_bridge::UiBridge>() {
                    bridge.stop();
                }
                // Closing the app ends the undo window: everything held goes to the Recycle Bin now.
                if let Ok(root) = app.state::<Storage>().root() {
                    for failure in services::held_trash::flush(&root, None, platform::recycle::send_many_to_recycle_bin) {
                        crate::log_error!("Could not send a held deletion to the Recycle Bin: {failure}");
                    }
                }
            }
        });
}
