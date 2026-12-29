//! An office PC and its main PC (part 10): connecting with a code, another address, and being a PC of its own again.
//! Nobody is logged in for these, as for the first admin of a new PC: whoever sits here has the folder anyway.

use engine::office::link;
use engine::platform::startup;
use engine::problem::Problem;
use serde::Deserialize;
use tauri::{AppHandle, State};

use crate::state::{self, Shared, Works, problem};

#[derive(Deserialize)]
pub struct ConnectForm {
    address: String,
    code: String,
}

/// Makes this PC an office PC with the code of the main PC, or connects it again with a new one. The app starts again
/// then, as an office PC. When it fails, everything stays as it was.
#[tauri::command]
pub async fn office_connect(app: AppHandle, shared: State<'_, Shared>, form: ConnectForm) -> Result<(), Problem> {
    match shared.works()? {
        // Rule 32: only a PC without users.
        Works::Main(engine) if !engine.users().first_admin_needed().await? => {
            let words = "This PC has users of its own, so it cannot become an office PC.";
            return Err(problem(409, "desktop.has_users", words));
        }
        Works::Office(link) if link.view().is_in_use() => return Err(log_out_first()),
        _ => {}
    }
    let options = shared.options()?;
    link::connect(options, &startup::settings(options)?, &form.address, &form.code).await?;
    state::restart(&app).await;
    Ok(())
}

/// Rule 28.
#[tauri::command]
pub async fn office_change_address(shared: State<'_, Shared>, address: String) -> Result<(), Problem> {
    shared.link()?.change_address(&address).await
}

#[tauri::command]
pub fn office_try_now(shared: State<'_, Shared>) -> Result<(), Problem> {
    shared.link()?.try_now();
    Ok(())
}

/// Rule 32: this PC forgets the main PC and starts as a new one, with a database of its own.
#[tauri::command]
pub async fn office_forget(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    if shared.link()?.view().is_in_use() {
        return Err(log_out_first());
    }
    let options = shared.options()?;
    link::forget(options, &startup::settings(options)?).await?;
    state::restart(&app).await;
    Ok(())
}

/// Only while the pages are shown, because the log out is there. Without them the start of the app logs the person out.
fn log_out_first() -> Problem {
    problem(409, "desktop.logged_in", "Log out first.")
}
