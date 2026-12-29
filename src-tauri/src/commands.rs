//! The commands of the window (ui/src/lib/engine). What a page asks goes through one command, [`call`], to the table of
//! the engine (part 10, rule 21): on the main PC directly, on an office PC over the network. The other commands need the
//! window or this PC itself: log in, the file windows of Windows, a restore, the connection of an office PC. A failure
//! answers with the engine's Problem (RFC 9457).

use engine::access::SessionId;
use engine::calls;
use engine::problem::Problem;
use engine::users::Me;
use tauri::ipc::Response;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::state::{self, Person, Shared, problem};
use crate::view::{AboutView, AppStateView, about_view};

pub mod backup;
pub mod files;
pub mod office;
pub mod this_pc;
pub mod users;

/// The calls that answer with the person, whom the frame of the window shows.
const CHANGE_THE_PERSON: [&str; 2] = ["change_own_password", "set_colours"];

/// Remembers and tells the window that the session ended when the engine says so.
fn heard<T>(app: &AppHandle, shared: &Shared, session: SessionId, answer: Result<T, Problem>) -> Result<T, Problem> {
    if let Err(problem) = &answer
        && problem.status == 401
        && shared.closed(session, None)
    {
        state::announce(app);
    }
    answer
}

/// One call of a page: its name and its arguments as JSON, the answer as JSON.
#[tauri::command]
pub async fn call(
    app: AppHandle,
    shared: State<'_, Shared>,
    name: String,
    arguments: String,
) -> Result<Response, Problem> {
    let person = shared.person()?;
    let answer = match &person {
        Person::AtMainPc(engine, session) => {
            heard(&app, &shared, *session, calls::call(engine, *session, &name, &arguments).await)?
        }
        Person::AtOfficePc(link) => link.call(&name, arguments).await?,
    };
    if CHANGE_THE_PERSON.contains(&name.as_str())
        && let Ok(me) = serde_json::from_str::<Me>(&answer)
    {
        match &person {
            Person::AtMainPc(..) => shared.changed(me),
            Person::AtOfficePc(link) => link.changed(me),
        }
        state::link_changed(&app);
    }
    Ok(Response::new(answer))
}

#[tauri::command]
pub fn app_state(shared: State<'_, Shared>) -> AppStateView {
    shared.view()
}

#[tauri::command]
pub fn retry_startup(app: AppHandle) {
    state::retry(&app);
}

/// The person moved the mouse or pressed a key: the 12 hours of rule 7 start again. The window calls it at most once
/// a minute.
#[tauri::command]
pub async fn used(shared: State<'_, Shared>) -> Result<(), Problem> {
    match shared.person() {
        Ok(Person::AtMainPc(engine, session)) => engine.used(session),
        Ok(Person::AtOfficePc(link)) => link.used().await,
        Err(_) => {}
    }
    Ok(())
}

#[tauri::command]
pub fn about(app: AppHandle, shared: State<'_, Shared>) -> Result<AboutView, Problem> {
    let about = match shared.person()? {
        Person::AtMainPc(engine, session) => heard(&app, &shared, session, engine.about(session))?,
        Person::AtOfficePc(link) => link.about().clone(),
    };
    Ok(about_view(&about, shared.home.as_deref()))
}

#[tauri::command]
pub fn open_log_folder(app: AppHandle) -> Result<(), Problem> {
    open_logs(&app)
}

/// Also from the tray and the check screen, where nobody is logged in: whoever sits at this PC can open the folder in
/// Windows anyway.
pub fn open_logs(app: &AppHandle) -> Result<(), Problem> {
    use tauri::Manager;
    let folder = app
        .state::<Shared>()
        .log_folder()
        .ok_or_else(|| problem(409, "desktop.no_log_folder", "The log folder is not known yet. Wait a moment."))?;
    app.opener().open_path(folder.to_string_lossy(), None::<&str>).map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::warn!(event = "ui.open_failed", trace_id = %trace_id.simple(), folder = %folder.display(), error = %e, "Could not open the log folder");
        Problem::new(500, "desktop.open_failed", format!("Could not open {}: {e}.", folder.display()), trace_id)
    })
}

/// Quit: the exit request stops the engine in order first ([`state::on_exit_requested`]).
#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}
