//! The icon near the clock: closing the window keeps the app running there. Quit asks first, in the window. The first
//! close shows a message of Windows that says where the app went.

use std::sync::atomic::{AtomicBool, Ordering};

use engine::mirroring::Run;
use engine::platform::config::Mode;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, CloseRequestApi, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::commands::open_logs;
use crate::state::Shared;

/// Asks the window to show its Quit dialog.
pub const ASK_QUIT_EVENT: &str = "ask-quit";

const OPEN: &str = "tray.open";
const LOGS: &str = "tray.logs";
const QUIT: &str = "tray.quit";

/// Managed state: whether the icon exists, and whether the first close to it has been told.
pub struct Tray {
    icon: Option<TrayIcon>,
    /// The line of the menu that says whether mirroring runs.
    mirroring: Option<MenuItem<tauri::Wry>>,
    product: String,
    told: AtomicBool,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tray").field("shown", &self.icon.is_some()).field("told", &self.told).finish_non_exhaustive()
    }
}

/// Without an icon the app still runs; closing the window then asks to quit.
pub fn build(app: &AppHandle, product: &str) -> Tray {
    let (icon, mirroring) = build_icon(app, product)
        .inspect_err(|e| tracing::warn!(event = "tray.unavailable", error = %e, "No icon near the clock"))
        .ok()
        .unzip();
    Tray { icon, mirroring, product: product.to_owned(), told: AtomicBool::new(false) }
}

fn build_icon(app: &AppHandle, product: &str) -> tauri::Result<(TrayIcon, MenuItem<tauri::Wry>)> {
    let mirroring = MenuItem::new(app, mirroring_words(Run::Stopped), false, None::<&str>)?;
    let title = format!("{product}, TEST");
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::new(app, &title, false, None::<&str>)?,
            &mirroring,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, OPEN, format!("Open {product}"), true, None::<&str>)?,
            &MenuItem::with_id(app, LOGS, "Open log folder", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, QUIT, format!("Quit {product}"), true, None::<&str>)?,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip(&title)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(image) = app.default_window_icon() {
        builder = builder.icon(image.clone());
    }
    Ok((builder.build(app)?, mirroring))
}

fn mirroring_words(run: Run) -> &'static str {
    match run {
        Run::Stopped => "Mirroring is stopped",
        Run::Running => "Mirroring is running",
        Run::Paused => "Mirroring is paused",
    }
}

/// Says in the menu and under the pointer whether mirroring runs.
pub fn show_mirroring(app: &AppHandle, mode: Mode, run: Run) {
    let words = mirroring_words(run);
    show(app, words, &format!("{}. {words}", mode.words()));
}

/// The same place on an office PC that does not hear the main PC.
pub fn show_no_main_pc(app: &AppHandle) {
    let words = "No connection to the main PC";
    show(app, words, words);
}

fn show(app: &AppHandle, words: &str, under_the_pointer: &str) {
    let tray = app.state::<Tray>();
    let (Some(icon), Some(line)) = (&tray.icon, &tray.mirroring) else { return };
    let shown =
        line.set_text(words).and_then(|()| icon.set_tooltip(Some(format!("{}, {under_the_pointer}", tray.product))));
    if let Err(e) = shown {
        tracing::warn!(event = "tray.not_changed", error = %e, "The icon near the clock could not be changed");
    }
}

/// A message of Windows about a problem. Its sound comes with it; a sound without a message is played by the window.
pub fn alert(app: &AppHandle, words: &str, plays_sound: bool) {
    let mut message =
        app.notification().builder().title(words).body("The list of problems says what to do: Logs and actions.");
    if plays_sound {
        message = message.sound("Default");
    }
    if let Err(e) = message.show() {
        tracing::warn!(event = "ui.notification_failed", error = %e, "Could not show a message of Windows");
    }
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        OPEN => show_window(app),
        // A failure is logged there; there is no page to show it on.
        LOGS => drop(open_logs(app)),
        QUIT => ask_quit(app),
        _ => {}
    }
}

/// The window's close button. While nothing runs (start-up failed or is still under way), closing quits.
pub fn on_close_requested(app: &AppHandle, api: &CloseRequestApi) {
    if !app.state::<Shared>().is_running() {
        return;
    }
    api.prevent_close();
    let tray = app.state::<Tray>();
    // Only Windows is sure to show the icon; elsewhere (development) a hidden window could not be reached again.
    if tray.icon.is_none() || !cfg!(windows) {
        ask_quit(app);
        return;
    }
    if let Some(window) = app.get_webview_window("main")
        && let Err(e) = window.hide()
    {
        tracing::warn!(event = "ui.hide_failed", error = %e, "Could not hide the window");
        return;
    }
    tracing::info!(event = "window.to_tray", "The window was closed; the app keeps running near the clock");
    if !tray.told.swap(true, Ordering::Relaxed) {
        let message = app
            .notification()
            .builder()
            .title(format!("{} is still running", tray.product))
            .body("Open it again from the icon near the clock. To stop it, choose Quit there.");
        if let Err(e) = message.show() {
            tracing::warn!(event = "ui.notification_failed", error = %e, "Could not show a message of Windows");
        }
    }
}

/// Shows the main window in front.
pub fn show_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let shown = window.show().and_then(|()| window.unminimize()).and_then(|()| window.set_focus());
    if let Err(e) = shown {
        tracing::warn!(event = "ui.show_failed", error = %e, "Could not show the window");
    }
}

/// The window asks; when nothing runs there is nothing to ask about.
fn ask_quit(app: &AppHandle) {
    if !app.state::<Shared>().is_running() {
        app.exit(0);
        return;
    }
    show_window(app);
    if let Err(e) = app.emit_to("main", ASK_QUIT_EVENT, ()) {
        tracing::warn!(event = "ui.emit_failed", error = %e, "Could not ask the window to show the Quit question");
    }
}
