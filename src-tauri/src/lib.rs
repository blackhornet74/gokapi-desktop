mod atomic_file;
mod commands;
mod credentials;
mod error;
mod file_requests;
mod gokapi;
mod state;
mod zip;

use std::sync::atomic::Ordering;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WindowEvent};

use state::AppState;

pub(crate) fn show_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_config_dir()
                .map_err(|error| format!("could not resolve app data directory: {error}"))?;
            app.manage(AppState::new(data_dir));
            commands::schedule_credential_cleanup(app.handle().clone());
            zip::cleanup_stale_temp();

            let open = MenuItem::with_id(app, "open", "Open Gokapi Desktop", true, None::<&str>)?;
            let upload = MenuItem::with_id(app, "upload", "Upload files…", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &upload, &quit])?;

            let mut tray = TrayIconBuilder::with_id("main")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .tooltip("Gokapi Desktop");
            if let Some(icon) = app.default_window_icon().cloned() {
                tray = tray.icon(icon);
            }
            tray.on_menu_event(|app, event| match event.id.as_ref() {
                "open" => show_main(app),
                "upload" => {
                    show_main(app);
                    let _ = app.emit("tray-upload", ());
                }
                "quit" => {
                    app.state::<AppState>()
                        .quitting
                        .store(true, Ordering::SeqCst);
                    app.exit(0);
                }
                _ => {}
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    show_main(tray.app_handle());
                }
            })
            .build(app)?;

            if std::env::args().any(|argument| argument == "--hidden") {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if !state.quitting.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::show_main_window,
            commands::bootstrap,
            commands::save_connection,
            commands::verify_server,
            commands::upload_file,
            commands::cancel_upload,
            commands::delete_remote,
            commands::delete_remote_many,
            commands::sync_history,
            commands::poll_downloads,
            commands::list_file_requests,
            commands::save_file_request,
            commands::delete_file_request,
            commands::open_public_url,
            commands::download_file,
            commands::download_files,
            commands::paste_image,
            commands::paste_text,
            commands::discard_temp,
            commands::prepare_archive,
            commands::open_portal
        ])
        .run(tauri::generate_context!())
        .expect("error while running Gokapi Desktop");
}
