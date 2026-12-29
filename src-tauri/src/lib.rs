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
use crate::commands::{
    accounts, backup, daily, guide, market_data, master, master_account, mirroring, positions, reports, risk, users,
};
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
            commands::app_state,
            commands::retry_startup,
            commands::used,
            commands::about,
            commands::dashboard,
            commands::actions,
            commands::app_log,
            commands::open_log_folder,
            commands::quit,
            users::create_first_admin,
            users::log_in,
            users::log_out,
            users::change_own_password,
            users::set_colours,
            users::users,
            users::add_user,
            users::change_user,
            users::admins_to_reset,
            users::reset_admin_password,
            users::cancel_reset,
            master::master_overview,
            master::master_positions,
            master::master_trades,
            master::master_lines,
            master::master_try_now,
            master::master_mark_seen,
            master::master_decide,
            master::master_choose_folder,
            master::master_look_at,
            master::master_test_read,
            master::master_test_read_saved,
            master::master_test_read_change,
            master::master_save,
            master::master_switch,
            master::master_change,
            master::master_save_name,
            master::master_delete,
            master_account::master_account_codes,
            master_account::master_account_test_read,
            master_account::master_account_test_read_saved,
            master_account::master_account_save,
            master_account::master_account_compare_files,
            master_account::master_account_decide,
            master_account::master_account_go_on,
            master_account::master_account_compare_again,
            accounts::accounts_overview,
            accounts::accounts_log_in,
            accounts::accounts_log_out,
            accounts::accounts_log_in_all,
            accounts::accounts_log_out_all,
            accounts::accounts_test_log_in,
            accounts::accounts_cancel_test,
            accounts::accounts_save_log_in,
            accounts::accounts_delete_log_in,
            accounts::accounts_test_client,
            accounts::accounts_save_client,
            accounts::accounts_switch_client,
            accounts::accounts_delete_client,
            accounts::accounts_save_list,
            accounts::accounts_check_list,
            accounts::accounts_cancel_list,
            accounts::accounts_load_list,
            market_data::market_data_overview,
            market_data::market_data_instruments,
            market_data::market_data_log_in,
            market_data::market_data_log_out,
            market_data::market_data_load_lists,
            market_data::market_data_test,
            market_data::market_data_cancel_test,
            market_data::market_data_save,
            mirroring::mirroring_now,
            mirroring::mirroring_dashboard,
            mirroring::mirroring_orders,
            mirroring::mirroring_path,
            mirroring::mirroring_start_check,
            mirroring::mirroring_start,
            mirroring::mirroring_pause,
            mirroring::mirroring_resume,
            mirroring::mirroring_stop,
            mirroring::mirroring_switch_mode,
            mirroring::mirroring_kill,
            mirroring::mirroring_release,
            mirroring::mirroring_on_their_way,
            mirroring::mirroring_cancel,
            mirroring::mirroring_cancel_all,
            mirroring::mirroring_allow_again,
            mirroring::mirroring_rules,
            mirroring::mirroring_save_rules,
            mirroring::mirroring_try_alert,
            mirroring::problems_list,
            mirroring::problems_mark_done,
            positions::positions_overview,
            positions::positions_differences,
            positions::positions_read_again,
            positions::positions_preview,
            positions::positions_send,
            positions::positions_forget,
            positions::positions_take_over,
            risk::risk_overview,
            risk::risk_save_limits,
            risk::risk_save_at_limit,
            risk::risk_allow_again,
            daily::end_of_day,
            daily::end_of_day_save,
            daily::this_pc,
            daily::start_with_windows,
            daily::problem_file_save,
            reports::reports,
            reports::report_make,
            reports::report_open,
            reports::download_look,
            reports::download_save,
            guide::guide,
            guide::guide_rules_seen,
            backup::backups,
            backup::back_up_now,
            backup::second_folder_save,
            backup::second_folder_try,
            backup::backup_restore,
            backup::new_pc_choose_backup,
            backup::new_pc_look,
            backup::new_pc_restore,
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
