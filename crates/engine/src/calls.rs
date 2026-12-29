//! Every call that a window makes, once, for the main PC and for the office PCs (brief of part 10, rule 21): a name and
//! its arguments as JSON in, the answer as JSON out. The window of the main PC comes here directly, those of the office
//! PCs through [`crate::office`]; both with the session of the person, whose right each service checks.
//!
//! What belongs to one PC (log in, file windows, the start with Windows, a restore) is not in this table: the desktop
//! shell has it. An office PC cannot reach anything that is not here (rule 19).

pub mod files;

use domain::master_file::FileKind;
use domain::rights::AccessRight;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Engine;
use crate::access::SessionId;
use crate::accounts::forms::{ClientDraft, LogInDraft};
use crate::actions::read::ActionsQuery;
use crate::corrections::table::{Ask, Confirmed, What};
use crate::corrections::view::MasterDifferenceView;
use crate::daily::EndOfDayDraft;
use crate::daily::reports::ReportsQuery;
use crate::downloads::DownloadDraft;
use crate::market_data::FeedDraft;
use crate::market_data::view::InstrumentsQuery;
use crate::master::account::{AccountDraft, PositionDecision};
use crate::master::{Decision, MasterChange, SourceDraft};
use crate::masters::MasterName;
use crate::mirroring::RulesDraft;
use crate::mirroring::view::OrdersQuery;
use crate::platform::config::{Mode, Secret};
use crate::platform::logfile::read::LogQuery;
use crate::problem::Problem;
use crate::problems::view::ProblemsQuery;
use crate::risk::LimitsDraft;
use crate::users::admin::{NewUser, Seen};
use crate::users::{Colours, Users};

/// What a person types to change the own password.
#[derive(Deserialize)]
struct PasswordForm {
    password_now: String,
    new_password: String,
}

#[derive(Deserialize)]
struct NewUserForm {
    user_id: String,
    name: String,
    right: AccessRight,
    password: String,
}

/// What an admin does with one user.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum UserChange {
    Values { name: String, right: AccessRight },
    Password { password: String },
    LogOut,
    Unlock,
    SwitchOff,
    SwitchOn,
    Delete,
}

async fn change_user(users: &Users, session: SessionId, seen: &Seen, change: UserChange) -> Result<(), Problem> {
    match change {
        UserChange::Values { name, right } => users.change(session, seen, &name, right).await,
        UserChange::Password { password } => users.set_password(session, seen, &Secret::new(password)).await,
        UserChange::LogOut => users.log_out_user(session, seen).await,
        UserChange::Unlock => users.unlock(session, seen).await,
        UserChange::SwitchOff => users.switch_off(session, seen).await,
        UserChange::SwitchOn => users.switch_on(session, seen).await,
        UserChange::Delete => users.delete(session, seen).await,
    }
}

/// Makes [`NAMES`] and [`call`] of the lines below: `name(arguments) => what the engine does`.
macro_rules! calls {
    (|$engine:ident, $session:ident| $($name:ident($($argument:ident: $kind:ty),*) => $answer:expr;)+) => {
        /// The calls there are.
        pub const NAMES: &[&str] = &[$(stringify!($name)),+];

        /// Makes one call as the person of `session`. `arguments` and the answer are JSON.
        pub async fn call(
            $engine: &Engine,
            $session: SessionId,
            name: &str,
            arguments: &str,
        ) -> Result<String, Problem> {
            match name {
                $(stringify!($name) => {
                    #[derive(Deserialize)]
                    #[serde(rename_all = "camelCase", deny_unknown_fields)]
                    struct Arguments { $($argument: $kind),* }
                    let Arguments { $($argument),* } = read(name, arguments)?;
                    // On the heap, so that the future of this function is not as large as the largest call.
                    written(Box::pin(async move { Ok::<_, Problem>($answer) }).await?)
                })+
                _ => Err(unknown(name)),
            }
        }
    };
}

calls! { |engine, session|
    dashboard() => engine.dashboard(session).await?;
    actions(query: ActionsQuery) => engine.actions(session, &query).await?;
    app_log(query: LogQuery) => engine.app_log(session, query).await?;

    change_own_password(form: PasswordForm) => {
        let (now, new) = (Secret::new(form.password_now), Secret::new(form.new_password));
        engine.users().change_own_password(session, &now, &new).await?
    };
    set_colours(colours: Colours) => engine.users().set_colours(session, colours).await?;
    users() => engine.users().list(session).await?;
    add_user(form: NewUserForm) => {
        let NewUserForm { user_id, name, right, password } = form;
        engine.users().add(session, NewUser { user_id, name, right, password: Secret::new(password) }).await?
    };
    change_user(seen: Seen, change: UserChange) => change_user(engine.users(), session, &seen, change).await?;

    master_overview() => engine.masters().overview(session).await?;
    master_positions(master: i64) => engine.masters().get(master)?.positions(session).await?;
    master_trades(master: i64) => engine.masters().get(master)?.trades(session).await?;
    master_lines(master: i64) => engine.masters().get(master)?.lines(session).await?;
    master_try_now(master: i64, kind: FileKind) => engine.masters().get(master)?.try_now(session, kind)?;
    master_mark_seen(master: i64, id: i64) => engine.masters().get(master)?.mark_seen(session, id).await?;
    master_decide(master: i64, decision: Decision) => engine.masters().get(master)?.decide(session, decision).await?;
    master_look_at(master: i64, kind: FileKind, folder: String) =>
        engine.masters().get(master)?.look_at(session, kind, &folder).await?;
    master_test_read(master: i64, draft: SourceDraft) =>
        engine.masters().get(master)?.test_read(session, &draft).await?;
    master_test_read_saved(master: i64) => engine.masters().get(master)?.test_read_saved(session).await?;
    master_test_read_change(master: i64, change: MasterChange) =>
        engine.masters().get(master)?.test_read_change(session, &change).await?;
    master_save(master: i64, draft: SourceDraft) => engine.masters().get(master)?.save(session, &draft).await?;
    master_switch(master: i64, kind: FileKind, on: bool) =>
        engine.masters().get(master)?.switch(session, kind, on).await?;
    master_change(master: i64, change: MasterChange) =>
        engine.masters().get(master)?.change_master(session, &change).await?;
    // Adds a master, or gives it another name; gives back its number.
    master_save_name(draft: MasterName) => engine.masters().save(session, &draft).await?;
    master_delete(id: i64, version: i64) => engine.masters().delete(session, id, version).await?;

    // The accounts of a log in that can become a master.
    master_account_codes(log_in: i64) => engine.accounts().codes_for_master(session, log_in).await?;
    master_account_test_read(master: i64, draft: AccountDraft) =>
        engine.masters().get(master)?.test_read_account(session, &draft).await?;
    master_account_test_read_saved(master: i64) =>
        engine.masters().get(master)?.test_read_account_saved(session).await?;
    master_account_save(master: i64, draft: AccountDraft) =>
        engine.masters().get(master)?.save_account(session, &draft).await?;
    master_account_compare_files(master: i64, folder: String) =>
        engine.masters().get(master)?.compare_with_files(session, &folder).await?;
    master_account_decide(master: i64, decisions: Vec<PositionDecision>) =>
        engine.masters().get(master)?.decide_positions(session, &decisions).await?;
    master_account_go_on(master: i64) => engine.masters().get(master)?.go_on(session).await?;
    master_account_compare_again(master: i64) =>
        engine.masters().get(master)?.compare_positions_again(session).await?;

    accounts_overview() => engine.accounts().overview(session).await?;
    accounts_log_in(id: i64) => engine.accounts().log_in(session, id).await?;
    accounts_log_out(id: i64) => engine.accounts().log_out(session, id).await?;
    accounts_log_in_all() => engine.accounts().log_in_all(session).await?;
    accounts_log_out_all() => engine.accounts().log_out_all(session).await?;
    accounts_test_log_in(draft: LogInDraft) => engine.accounts().test_log_in(session, &draft).await?;
    accounts_cancel_test(test: Uuid) => engine.accounts().cancel_test(session, test).await?;
    accounts_save_log_in(draft: LogInDraft, test: Option<Uuid>) =>
        engine.accounts().save_log_in(session, &draft, test).await?;
    accounts_delete_log_in(id: i64, version: i64) => engine.accounts().delete_log_in(session, id, version).await?;
    accounts_test_client(draft: ClientDraft) => engine.accounts().test_client(session, &draft).await?;
    accounts_save_client(draft: ClientDraft) => engine.accounts().save_client(session, &draft).await?;
    accounts_switch_client(id: i64, on: bool) => engine.accounts().switch_client(session, id, on).await?;
    accounts_delete_client(id: i64, version: i64) => engine.accounts().delete_client(session, id, version).await?;
    accounts_cancel_list() => engine.accounts().cancel_list(session).await?;
    accounts_load_list(id: Uuid) => engine.accounts().load_list(session, id).await?;

    market_data_overview() => engine.market_data().overview(session).await?;
    market_data_instruments(query: InstrumentsQuery) => engine.market_data().instruments(session, query).await?;
    market_data_log_in() => engine.market_data().log_in(session).await?;
    market_data_log_out() => engine.market_data().log_out(session).await?;
    market_data_load_lists() => engine.market_data().load_lists(session).await?;
    market_data_test(draft: FeedDraft) => engine.market_data().test(session, &draft).await?;
    market_data_cancel_test(test: Uuid) => engine.market_data().cancel_test(session, test).await?;
    market_data_save(draft: FeedDraft, test: Uuid) => engine.market_data().save(session, &draft, test).await?;

    mirroring_now() => engine.mirroring().now(session).await?;
    mirroring_dashboard() => engine.mirroring().dashboard(session).await?;
    mirroring_orders(query: OrdersQuery) => engine.mirroring().orders(session, &query).await?;
    mirroring_path(id: i64) => engine.mirroring().path(session, id).await?;
    mirroring_start_check() => engine.mirroring().start_check(session).await?;
    mirroring_start(seen: Mode) => engine.mirroring().start(session, seen).await?;
    mirroring_pause() => engine.mirroring().pause(session).await?;
    mirroring_resume() => engine.mirroring().resume(session).await?;
    mirroring_stop() => engine.mirroring().stop(session).await?;
    mirroring_switch_mode(to: Mode, typed: String) => engine.mirroring().switch_mode(session, to, &typed).await?;
    mirroring_kill() => engine.mirroring().kill(session).await?;
    mirroring_release() => engine.mirroring().release(session).await?;
    mirroring_on_their_way() => engine.mirroring().on_their_way(session).await?;
    mirroring_cancel(id: i64) => engine.mirroring().cancel(session, id).await?;
    mirroring_cancel_all() => engine.mirroring().cancel_all(session).await?;
    mirroring_allow_again(client_id: Option<i64>) => engine.mirroring().allow_again(session, client_id).await?;
    mirroring_rules() => engine.mirroring().rules(session).await?;
    mirroring_save_rules(draft: RulesDraft) => engine.mirroring().save_rules(session, &draft).await?;
    mirroring_try_alert(shows_message: bool, plays_sound: bool) =>
        engine.mirroring().try_alert(session, shows_message, plays_sound)?;
    problems_list(query: ProblemsQuery) => engine.problems().list(session, query).await?;
    problems_mark_done(id: i64) => engine.problems().mark_done(session, id).await?;

    // The clients of one master; null shows the first one.
    positions_overview(master_id: Option<i64>) => engine.corrections().overview(session, master_id).await?;
    // How many positions of all clients are not what they should be.
    positions_differences() => engine.corrections().differences(session).await?;
    positions_read_again() => engine.corrections().read_again(session)?;
    positions_preview(ask: Ask) => engine.corrections().preview(session, &ask).await?;
    // `mode` is the one that the person saw.
    positions_send(what: What, mode: Mode, lines: Vec<Confirmed>) =>
        engine.corrections().send(session, what, mode, lines).await?;
    // "I closed this myself". `counted` is what the person saw.
    positions_forget(client_id: i64, key: String, counted: i64) =>
        engine.corrections().forget(session, client_id, &key, counted).await?;
    // `rows` are the differences that the person saw.
    positions_take_over(master_id: i64, rows: Vec<MasterDifferenceView>) =>
        engine.corrections().take_over(session, master_id, &rows).await?;

    risk_overview() => engine.risk().overview(session).await?;
    risk_save_limits(draft: LimitsDraft) => engine.risk().save_limits(session, &draft).await?;
    risk_save_at_limit(closes: bool, version: i64) => engine.risk().save_at_limit(session, closes, version).await?;
    // `limit` is the limit for today; null is none for the rest of the day.
    risk_allow_again(id: i64, limit: Option<String>) =>
        engine.risk().allow_again(session, id, limit.as_deref()).await?;

    end_of_day() => engine.daily().end_of_day(session).await?;
    end_of_day_save(draft: EndOfDayDraft) => engine.daily().save_end_of_day(session, &draft).await?;
    reports(query: ReportsQuery) => engine.daily().reports(session, query).await?;
    report_make() => engine.daily().make_report(session).await?;
    download_look(draft: DownloadDraft) => engine.downloads().look(session, &draft).await?;
    guide() => engine.guide().view(session).await?;
    guide_rules_seen() => engine.guide().rules_were_seen(session).await?;
    backups() => engine.daily().backups(session).await?;
    back_up_now() => engine.daily().back_up_now(session).await?;
    second_folder_save(folder: String, version: i64) =>
        engine.daily().save_second_folder(session, &folder, version).await?;
    second_folder_try() => engine.daily().try_second_folder(session).await?;

    // Every person sees the office PCs; the engine changes them at the main PC only.
    office_overview() => engine.office().overview(session).await?;
    office_switch(on: bool) => engine.office().switch(session, on).await?;
    office_save_port(port: String, version: i64) => engine.office().save_port(session, &port, version).await?;
    office_add(name: String) => engine.office().add(session, &name).await?;
    office_cancel_code() => engine.office().cancel_code(session).await?;
    office_remove(id: i64) => engine.office().remove(session, id).await?;
}

/// The arguments of a call. What cannot be read is never shown or logged: it may hold a password or a key.
pub(crate) fn read<'a, T: Deserialize<'a>>(name: &str, arguments: &'a str) -> Result<T, Problem> {
    let arguments = if arguments.trim().is_empty() { "{}" } else { arguments };
    serde_json::from_str(arguments).map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::error!(event = "call.not_understood", trace_id = %trace_id.simple(), call = name, column = e.column(), kind = ?e.classify(), "The arguments of a call were not understood");
        Problem::new(400, "call.not_understood", "The app did not understand its own page. Nothing was changed.", trace_id)
    })
}

fn written<T: Serialize>(answer: T) -> Result<String, Problem> {
    serde_json::to_string(&answer).map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::error!(event = "call.no_answer", trace_id = %trace_id.simple(), error = %e, "An answer could not be written");
        Problem::new(500, "call.no_answer", "The app could not write its answer. Look at the page before you press again.", trace_id)
    })
}

pub(crate) fn unknown(name: &str) -> Problem {
    let trace_id = Uuid::new_v4();
    // The name comes from outside, so only its length says something safe about it.
    tracing::warn!(event = "call.unknown", trace_id = %trace_id.simple(), length = name.len(), "A call that does not exist");
    Problem::new(404, "call.unknown", "This cannot be done from here.", trace_id)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::NAMES;

    /// Rule 21: the pages call nothing that is not in the table, and the table holds nothing that no page calls.
    #[test]
    fn rule_21_the_pages_and_the_table_have_the_same_calls() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/src/lib/engine");
        let mut called = BTreeSet::new();
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|ending| ending == "ts") {
                let text = std::fs::read_to_string(path).unwrap();
                // Such as call<Accounts>('accounts_overview').
                for part in text.split(" call<").skip(1) {
                    let name = part.split_once("('").and_then(|(_, rest)| rest.split_once('\''));
                    called.insert(name.expect("a call names what it calls").0.to_owned());
                }
            }
        }
        let table: BTreeSet<String> = NAMES.iter().map(|name| (*name).to_owned()).collect();
        assert_eq!(called, table);
        assert_eq!(table.len(), NAMES.len(), "each name once");
    }

    /// Rule 19: what stays at the main PC has no name here, so an office PC cannot ask for it.
    #[test]
    fn rule_19_what_stays_at_the_main_pc_is_not_in_the_table() {
        let kept = ["first_admin", "reset", "restore", "start_with", "new_pc", "log_folder", "quit"];
        for name in NAMES {
            assert!(!kept.iter().any(|word| name.contains(word)), "{name}");
        }
    }
}
