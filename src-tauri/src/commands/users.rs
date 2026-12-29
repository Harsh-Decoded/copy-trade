//! The first admin, log in and log out, and the reset of an admin password.

use engine::platform::config::Secret;
use engine::problem::Problem;
use engine::users::FirstAdmin;
use engine::users::admin::AdminToReset;
use serde::Deserialize;
use tauri::{AppHandle, State};

use super::this_pc::windows_user;
use crate::state::{self, Person, Shared, Works};

#[derive(Deserialize)]
pub struct FirstAdminForm {
    user_id: String,
    name: String,
    password: String,
}

#[tauri::command]
pub async fn create_first_admin(
    app: AppHandle,
    shared: State<'_, Shared>,
    form: FirstAdminForm,
) -> Result<(), Problem> {
    let new = FirstAdmin { user_id: form.user_id, name: form.name, password: Secret::new(form.password) };
    let logged_in = shared.engine()?.users().create_first_admin(new).await?;
    shared.opened(logged_in);
    state::announce(&app);
    Ok(())
}

#[derive(Deserialize)]
pub struct LogInForm {
    user_id: String,
    password: String,
}

#[tauri::command]
pub async fn log_in(app: AppHandle, shared: State<'_, Shared>, form: LogInForm) -> Result<(), Problem> {
    let password = Secret::new(form.password);
    match shared.works()? {
        Works::Main(engine) => {
            let logged_in = engine.users().log_in(&form.user_id, &password).await?;
            if let Ok((_, before)) = shared.logged_in() {
                engine.users().log_out(before).await;
            }
            shared.opened(logged_in);
        }
        Works::Office(link) => link.log_in(&form.user_id, &password).await?,
    }
    state::link_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn log_out(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    match shared.person()? {
        Person::AtMainPc(engine, session) => {
            engine.users().log_out(session).await;
            shared.closed(session, None);
        }
        Person::AtOfficePc(link) => link.log_out().await,
    }
    state::link_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn admins_to_reset(shared: State<'_, Shared>) -> Result<Vec<AdminToReset>, Problem> {
    shared.resetting()?.users().admins_to_reset().await
}

#[derive(Deserialize)]
pub struct ResetForm {
    user_id: String,
    password: String,
}

#[tauri::command]
pub async fn reset_admin_password(app: AppHandle, shared: State<'_, Shared>, form: ResetForm) -> Result<(), Problem> {
    let engine = shared.resetting()?;
    engine.users().reset_admin_password(&form.user_id, &Secret::new(form.password), &windows_user()).await?;
    shared.ask_reset(false);
    state::announce(&app);
    Ok(())
}

#[tauri::command]
pub fn cancel_reset(app: AppHandle, shared: State<'_, Shared>) {
    shared.ask_reset(false);
    state::announce(&app);
}
