//! Log in, the own menu, the Users page and the reset of an admin password.

use domain::rights::AccessRight;
use engine::platform::config::Secret;
use engine::problem::Problem;
use engine::users::admin::{AdminToReset, NewUser, Seen, UserView};
use engine::users::{Colours, FirstAdmin};
use serde::Deserialize;
use tauri::{AppHandle, State};

use super::heard;
use crate::state::{self, Shared};

/// Who gave the new password, for the record of a reset.
fn windows_user() -> String {
    let name = |variable| std::env::var(variable).ok().filter(|name| !name.trim().is_empty());
    name("USERNAME").or_else(|| name("USER")).unwrap_or_else(|| "unknown".to_owned())
}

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
    let engine = shared.engine()?;
    let logged_in = engine.users().log_in(&form.user_id, &Secret::new(form.password)).await?;
    if let Ok((_, before)) = shared.logged_in() {
        engine.users().log_out(before).await;
    }
    shared.opened(logged_in);
    state::announce(&app);
    Ok(())
}

#[tauri::command]
pub async fn log_out(app: AppHandle, shared: State<'_, Shared>) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    engine.users().log_out(session).await;
    shared.closed(session, None);
    state::announce(&app);
    Ok(())
}

#[derive(Deserialize)]
pub struct PasswordForm {
    password_now: String,
    new_password: String,
}

#[tauri::command]
pub async fn change_own_password(app: AppHandle, shared: State<'_, Shared>, form: PasswordForm) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    let (now, new) = (Secret::new(form.password_now), Secret::new(form.new_password));
    let me = heard(&app, &shared, session, engine.users().change_own_password(session, &now, &new).await)?;
    shared.changed(me);
    state::announce(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_colours(app: AppHandle, shared: State<'_, Shared>, colours: Colours) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    let me = heard(&app, &shared, session, engine.users().set_colours(session, colours).await)?;
    shared.changed(me);
    state::announce(&app);
    Ok(())
}

#[tauri::command]
pub async fn users(app: AppHandle, shared: State<'_, Shared>) -> Result<Vec<UserView>, Problem> {
    let (engine, session) = shared.logged_in()?;
    heard(&app, &shared, session, engine.users().list(session).await)
}

#[derive(Deserialize)]
pub struct NewUserForm {
    user_id: String,
    name: String,
    right: AccessRight,
    password: String,
}

#[tauri::command]
pub async fn add_user(app: AppHandle, shared: State<'_, Shared>, form: NewUserForm) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    let NewUserForm { user_id, name, right, password } = form;
    let new = NewUser { user_id, name, right, password: Secret::new(password) };
    heard(&app, &shared, session, engine.users().add(session, new).await)
}

/// What an admin does with one user.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UserChange {
    Values { name: String, right: AccessRight },
    Password { password: String },
    LogOut,
    Unlock,
    SwitchOff,
    SwitchOn,
    Delete,
}

#[tauri::command]
pub async fn change_user(
    app: AppHandle,
    shared: State<'_, Shared>,
    seen: Seen,
    change: UserChange,
) -> Result<(), Problem> {
    let (engine, session) = shared.logged_in()?;
    let users = engine.users();
    let answer = match change {
        UserChange::Values { name, right } => users.change(session, &seen, &name, right).await,
        UserChange::Password { password } => users.set_password(session, &seen, &Secret::new(password)).await,
        UserChange::LogOut => users.log_out_user(session, &seen).await,
        UserChange::Unlock => users.unlock(session, &seen).await,
        UserChange::SwitchOff => users.switch_off(session, &seen).await,
        UserChange::SwitchOn => users.switch_on(session, &seen).await,
        UserChange::Delete => users.delete(session, &seen).await,
    };
    heard(&app, &shared, session, answer)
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
