//! The file windows of Windows. They are opened from here, so the page never names a path of its own.

use std::path::{Path, PathBuf};

use engine::problem::Problem;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};
use uuid::Uuid;

/// A kind of file: how the window names it, and its ending.
#[derive(Debug, Clone, Copy)]
pub struct Kind(pub &'static str, pub &'static str);

pub const EXCEL: Kind = Kind("Excel file", "xlsx");
pub const ZIP: Kind = Kind("Zip file", "zip");
pub const BACKUP: Kind = Kind("Backup", "zip");

/// A new one in front of the main window, which waits until it is closed. Without this a click on the page behind would
/// hide it, and the page would seem to hang.
pub fn window(app: &AppHandle) -> FileDialogBuilder<Wry> {
    let window = app.dialog().file();
    match app.get_webview_window("main") {
        Some(main) => window.set_parent(&main),
        None => window,
    }
}

/// Lets the person choose a file. None when the window was closed.
pub async fn choose(app: &AppHandle, kind: Kind) -> Option<PathBuf> {
    let (chosen, answer) = tokio::sync::oneshot::channel();
    window(app).add_filter(kind.0, &[kind.1]).pick_file(move |file| {
        // Nobody waits any more when the app is closing.
        let _ = chosen.send(file);
    });
    path_of(answer.await.ok().flatten())
}

/// Lets the person choose where a file goes. Windows itself asks before an old one is replaced.
pub async fn save_as(app: &AppHandle, kind: Kind, name: String) -> Result<Option<PathBuf>, Problem> {
    let (chosen, answer) = tokio::sync::oneshot::channel();
    window(app).add_filter(kind.0, &[kind.1]).set_file_name(name).save_file(move |file| {
        let _ = chosen.send(file);
    });
    let Some(path) = path_of(answer.await.ok().flatten()) else { return Ok(None) };
    if path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case(kind.1)) {
        return Ok(Some(path));
    }
    let mut full = path.into_os_string();
    full.push(".");
    full.push(kind.1);
    let full = PathBuf::from(full);
    if full.exists() {
        // The person was not asked about this one.
        let words = format!("{} is already there. Choose another name.", full.display());
        return Err(Problem::new(409, "file.already_there", words, Uuid::new_v4()));
    }
    Ok(Some(full))
}

/// The name without its folder, for the message to the person.
pub fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn path_of(file: Option<FilePath>) -> Option<PathBuf> {
    file.and_then(|file| file.into_path().ok())
}
