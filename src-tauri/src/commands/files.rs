//! The file windows of Windows, and the files that a person saves, opens or loads there. They are opened from here, so
//! the page never names a path of its own. On an office PC the files are on that PC (part 10, rule 30).

use std::path::{Path, PathBuf};
use std::time::Duration;

use engine::calls::files::Wanted;
use engine::platform::config::Mode;
use engine::platform::{disk, folders};
use engine::problem::Problem;
use jiff::civil::Date;
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use super::heard;
use crate::state::{Person, Shared};

/// A kind of file: how the window names it, and its ending.
#[derive(Debug, Clone, Copy)]
pub struct Kind(pub &'static str, pub &'static str);

const EXCEL: Kind = Kind("Excel file", "xlsx");
const ZIP: Kind = Kind("Zip file", "zip");
pub const BACKUP: Kind = Kind("Backup", "zip");

/// A new one in front of the main window, which waits until it is closed. Without this a click on the page behind would
/// hide it, and the page would seem to hang.
fn window(app: &AppHandle) -> FileDialogBuilder<Wry> {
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
async fn save_as(app: &AppHandle, kind: Kind, name: String) -> Result<Option<PathBuf>, Problem> {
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
fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn path_of(file: Option<FilePath>) -> Option<PathBuf> {
    file.and_then(|file| file.into_path().ok())
}

/// How long the disk may take for a file of this PC, which may be a folder on another one.
const FILE_TIME: Duration = Duration::from_secs(120);

/// Makes a file and saves it where the person says. Gives the name of the file, or None when the window was closed.
#[tauri::command]
pub async fn save_file(app: AppHandle, shared: State<'_, Shared>, wanted: Wanted) -> Result<Option<String>, Problem> {
    let person = shared.person()?;
    let kind = if wanted.ending() == ZIP.1 { ZIP } else { EXCEL };
    // Wrong fields are marked before the file window opens.
    let name = match &person {
        Person::AtMainPc(engine, session) => heard(&app, &shared, *session, engine.file_name(*session, &wanted).await)?,
        Person::AtOfficePc(link) => link.file_name(&wanted).await?,
    };
    let Some(path) = save_as(&app, kind, name).await? else { return Ok(None) };
    match &person {
        Person::AtMainPc(engine, session) => {
            heard(&app, &shared, *session, engine.make_file(*session, &wanted, &path).await)?;
        }
        Person::AtOfficePc(link) => {
            let made = link.file(&wanted).await?;
            let to = path.clone();
            folders::work(FILE_TIME, move || disk::put(&made, &to)).await.map_err(|e| not_done(&e, "saved"))?;
        }
    }
    Ok(Some(name_of(&path)))
}

fn not_done(e: &std::io::Error, done: &str) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::warn!(event = "ui.file_failed", trace_id = %trace_id.simple(), error = %e, "A file could not be {done}");
    let words = format!("The file could not be {done}: {}.", folders::problem_words(e));
    Problem::new(500, "desktop.file_failed", words, trace_id)
}

/// Lets the person choose a client list and says what it would do. JSON for the page: null when the window was closed.
#[tauri::command]
pub async fn check_client_list(app: AppHandle, shared: State<'_, Shared>) -> Result<Response, Problem> {
    let person = shared.person()?;
    let Some(path) = choose(&app, EXCEL).await else { return Ok(Response::new("null".to_owned())) };
    let checked = match &person {
        Person::AtMainPc(engine, session) => {
            let checked = heard(&app, &shared, *session, engine.accounts().check_list(*session, &path).await)?;
            serde_json::to_string(&checked).map_err(|e| not_done(&e.into(), "read"))?
        }
        Person::AtOfficePc(link) => link.check_list(&path).await?,
    };
    Ok(Response::new(checked))
}

/// Opens the Excel file of a report with the program that Windows has for it.
#[tauri::command]
pub async fn report_open(app: AppHandle, shared: State<'_, Shared>, day: Date, mode: Mode) -> Result<(), Problem> {
    let path = match shared.person()? {
        Person::AtMainPc(engine, session) => {
            heard(&app, &shared, session, engine.daily().report_file(session, day, mode).await)?
        }
        Person::AtOfficePc(link) => link.copy_to_open(&Wanted::Report { day, mode }).await?,
    };
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::warn!(event = "ui.open_failed", trace_id = %trace_id.simple(), path = %path.display(), error = %e, "Could not open a report");
        let words = format!("Windows could not open {}: {e}. Is Excel on this PC?", path.display());
        Problem::new(500, "desktop.open_failed", words, trace_id)
    })
}

/// The folder window of Windows. None when the person closed it. It only names a folder; reading it asks the engine.
/// Main PC only: the folders of the settings are its folders.
#[tauri::command]
pub async fn master_choose_folder(
    app: AppHandle,
    shared: State<'_, Shared>,
    now: String,
) -> Result<Option<String>, Problem> {
    shared.logged_in()?;
    let mut window = window(&app);
    // An address on another PC is not looked at first: a PC that is off would hold the window up.
    if !now.starts_with(r"\\") && Path::new(&now).is_dir() {
        window = window.set_directory(&now);
    }
    let (chosen, answer) = tokio::sync::oneshot::channel();
    window.pick_folder(move |folder| {
        // Nobody waits any more when the page was closed.
        let _ = chosen.send(folder);
    });
    Ok(answer.await.ok().flatten().map(|folder| folder.to_string()))
}
