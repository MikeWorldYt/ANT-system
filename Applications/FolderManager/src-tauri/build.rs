// Declaring the app commands turns on Tauri's ACL for them, so each window reaches only the commands its capability grants (permissions/window-commands.json).
const COMMANDS: &[&str] = &[
    "get_storage", "load_tree", "list_children", "stream_children", "cancel_listing", "open_node",
    "reveal_node", "refresh", "check_root", "rename_node", "set_node_type", "add_node",
    "add_child", "add_plain_folder", "reorder_plan", "reorder_ids", "move_folder", "preview_invalid",
    "resolve_invalid", "inspect_delete", "delete_node", "skip_version", "set_node_details", "set_node_tags",
    "set_node_output", "set_outcome_default", "create_template", "deliver_output", "restore_output", "set_node_hidden",
    "set_review_automation", "plan_automations", "open_properties_window", "grow_properties_window", "prepare_menu_popup", "menu_popup_screen",
    "place_menu_popup", "hide_menu_popup", "pass_menu_clicks", "focus_main_window", "item_properties", "item_totals",
    "support_nodes", "outcome_defaults", "add_support_node", "remove_support_node", "open_dictionary_window", "read_dictionary",
    "check_dictionary", "save_dictionary", "build_dictionary_ai", "cancel_dictionary_build", "apply_automations", "list_hidden_choices",
    "set_favorite", "set_important", "set_link_hidden", "file_image", "list_downloads", "folder_sizes",
    "system_folders", "open_download", "copy_downloads", "reveal_download", "rename_download", "create_download_folder",
    "paste_into_downloads", "delete_downloads", "drop_into_downloads", "place_in_native", "pin_dictionary_file", "rename_dictionary_entry",
    "check_batch_target", "download_image", "rename_file", "delete_file", "copy_items", "move_files_in",
    "cancel_transfer", "pause_transfer", "fit_transfer_window", "dismiss_transfer_window", "begin_delete", "pdf_page",
    "undo_delete", "count_held_deletions", "erase_held_deletions", "end_delete", "create_file_shortcut_in", "answer_copy",
    "set_user_flag", "get_settings", "set_setting", "pending_settings", "confirm_settings", "open_link",
    "set_window_effect", "check_update", "start_update", "search_nodes", "list_favorites", "list_review",
    "list_worknodes", "set_board", "can_undo_project_sort", "undo_project_sort", "search_disk", "search_files",
    "cancel_search", "suggest_search", "start_debug_log", "stop_debug_log", "log_debug", "open_logs_folder",
    "open_devtools", "reset_settings", "backup_now", "backup_if_due", "list_backups", "restore_backup",
    "backup_schedule", "rename_storage", "revert_storage_rename", "storage_health", "use_latest_backup", "prepare_scan",
    "change_storage_path", "known_storages", "forget_storage", "create_storage", "rename_listed_storage", "move_listed_storage",
    "reveal_storage", "storage_locations", "storage_rename_status", "sync_schedule", "scheduled_task_problems", "list_extensions",
    "set_extension_enabled", "read_extension_entry", "remove_extension", "list_registry", "install_registry_extension", "inspect_extension_repo",
    "install_inspected_extension", "run_intake", "acknowledge_intake", "check_support_upgrade", "apply_support_upgrade", "finish_support_upgrade", "migrate_names_plan", "migrate_names_apply", "migrate_names_can_undo", "migrate_names_undo",
    "check_extra_reviews", "merge_extra_review", "drop_files", "drop_copies", "paste_files", "start_drag_out",
    "create_shortcut_in", "answer_ui_request", "ai_clients", "console_names", "get_custom_commands", "set_custom_commands",
    "run_console_command", "ai_connect", "ai_disconnect", "ai_restart_client", "ai_config_snippet",
    "folder_info",
];

fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))).expect("failed to run tauri-build");
}
