//! The desktop window (Tauri 2): one copy only, starts the engine, shows the pages, keeps running near the clock when
//! the window is closed, and stops in order on Quit. The name of the app comes from the brand file (decision 0009).

mod brand;
mod commands;
mod start_with_windows;
mod state;
mod tray;
mod view;

use engine::VersionInfo;
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::brand::Brand;
use crate::commands::{backup, files, office, this_pc, users};
use crate::state::{Folders, Shared};

/// The window's first size, as in the approved pictures; it cannot shrink below 1024 × 640.
const WINDOW_SIZE: (f64, f64) = (1366.0, 768.0);
const MIN_WINDOW_SIZE: (f64, f64) = (1024.0, 640.0);

/// The Start menu entry "Reset … admin password" of the setup starts the app with this argument.
const RESET_ARGUMENT: &str = "--reset-admin-password";

fn version() -> VersionInfo {
    VersionInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        commit: env!("APP_COMMIT").to_owned(),
        built_at: env!("APP_BUILT_AT").to_owned(),
        environment: if cfg!(debug_assertions) { "dev" } else { "prod" },
    }
}

fn asks_reset(mut args: impl Iterator<Item = String>) -> bool {
    args.any(|arg| arg == RESET_ARGUMENT)
}

/// A second start shows the running copy's window and ends, before it touches anything (rule 11).
fn on_second_start(app: &tauri::AppHandle, args: Vec<String>) {
    tracing::info!(event = "app.second_start", "Started again: the running window comes to the front");
    if asks_reset(args.into_iter()) {
        app.state::<Shared>().ask_reset(true);
        state::announce(app);
    }
    tray::show_window(app);
}

pub fn run() {
    let brand = Brand::load();
    let app = tauri::Builder::default()
        // Must be the first plugin, so a second copy ends before anything else starts.
        .plugin(tauri_plugin_single_instance::init(|app, args, _folder| on_second_start(app, args)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            commands::call,
            commands::app_state,
            commands::retry_startup,
            commands::used,
            commands::about,
            commands::open_log_folder,
            commands::quit,
            users::create_first_admin,
            users::log_in,
            users::log_out,
            users::admins_to_reset,
            users::reset_admin_password,
            users::cancel_reset,
            files::save_file,
            files::check_client_list,
            files::report_open,
            files::master_choose_folder,
            this_pc::this_pc,
            this_pc::start_with_windows,
            backup::backup_restore,
            backup::new_pc_choose_backup,
            backup::new_pc_look,
            backup::new_pc_restore,
            office::office_connect,
            office::office_change_address,
            office::office_try_now,
            office::office_forget,
        ])
        .setup(move |app| {
            let handle = app.handle();
            let folders = Folders {
                data_dir: state::data_dir(handle),
                home: app.path().home_dir().ok(),
                postgres: state::bundled_postgres(handle),
            };
            app.manage(Shared::new(folders, version(), asks_reset(std::env::args().skip(1))));
            app.manage(tray::build(handle, &brand.product));
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title(&brand.product)
                .inner_size(WINDOW_SIZE.0, WINDOW_SIZE.1)
                .min_inner_size(MIN_WINDOW_SIZE.0, MIN_WINDOW_SIZE.1)
                .build()?;
            state::start(handle);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the desktop window could not be built");
    app.run(|handle, event| match event {
        RunEvent::ExitRequested { api, .. } => state::on_exit_requested(handle, &api),
        RunEvent::WindowEvent { label, event: WindowEvent::CloseRequested { api, .. }, .. } if label == "main" => {
            tray::on_close_requested(handle, &api);
        }
        _ => {}
    });
}
