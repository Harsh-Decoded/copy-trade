//! The record of every action (brief of part 1, rule 10): the person, the time, the result and the values before and
//! after. A change and its record are saved in the same transaction, so there is never one without the other; rows
//! are only ever added (the database refuses anything else). [`read`] reads them for the pages.

pub mod read;

use domain::rights::AccessRight;
use domain::users::UserId;
use jiff::Timestamp;
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::access::{Pc, Person};

/// Where the action was done, unless a person did it at another office PC.
pub const MAIN_PC: &str = "main PC";

/// What was done. The code is stored; the words are for the screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionCode {
    Started,
    Stopped,
    FirstAdmin,
    LogIn,
    LogOut,
    OwnPassword,
    OwnPasswordChanged,
    Colours,
    UserAdded,
    UserChanged,
    UserPassword,
    UserLoggedOut,
    UserUnlocked,
    UserSwitchedOff,
    UserSwitchedOn,
    UserDeleted,
    AdminPasswordReset,
    MasterSourceAdded,
    MasterSourceChanged,
    MasterSourceOn,
    MasterSourceOff,
    MasterTestRead,
    MasterChanged,
    MasterLineSeen,
    MasterFileDecided,
    MasterFileWrittenAgain,
    MasterFolderLost,
    MasterFolderBack,
    MasterAdded,
    MasterRenamed,
    MasterDeleted,
    MasterAccountAdded,
    MasterAccountChanged,
    MasterAccountTested,
    MasterAccountCompared,
    MasterAccountLost,
    MasterAccountBack,
    MasterEarlierDifferent,
    MasterTradeMissing,
    MasterPositionDecided,
    MasterWentOn,
    MasterComparedAgain,
    XtsLogInAdded,
    XtsLogInChanged,
    XtsLogInDeleted,
    XtsLogInTested,
    XtsLoggedIn,
    XtsLoggedOut,
    XtsKeyTaken,
    ClientAdded,
    ClientChanged,
    ClientOn,
    ClientOff,
    ClientDeleted,
    ClientTested,
    MarketDataTested,
    MarketDataChanged,
    MarketDataLoggedIn,
    MarketDataLoggedOut,
    MarketDataStopped,
    ContractsLoaded,
    MirroringStarted,
    MirroringPaused,
    MirroringResumed,
    MirroringStopped,
    MirrorRulesChanged,
    MirrorRulesSeen,
    ProblemDone,
    LimitsChanged,
    AtLimitChanged,
    LimitReached,
    LimitNear,
    LimitNotWatched,
    LimitWatchedAgain,
    ClientAllowed,
    MasterTakenOver,
    PositionCorrected,
    PositionClosed,
    PositionForgotten,
    ClosedAtLimit,
    ModeSwitched,
    KillSwitchOn,
    KillSwitchOff,
    OrderCancelled,
    OrdersCancelled,
    NewPositionsStopped,
    EndOfDayChanged,
    OldFilesDeleted,
    StartWithWindowsOn,
    StartWithWindowsOff,
    SecondFolderChanged,
    SecondFolderLost,
    SecondFolderBack,
    BackupMade,
    BackupRestored,
    ReportMade,
    Downloaded,
    ClientListSaved,
    ClientListLoaded,
    ProblemFileSaved,
    OfficePcsOn,
    OfficePcsOff,
    OfficePortChanged,
    OfficeCodeMade,
    OfficePcConnected,
    OfficePcRemoved,
}

impl ActionCode {
    pub const ALL: [ActionCode; 106] = [
        ActionCode::Started,
        ActionCode::Stopped,
        ActionCode::FirstAdmin,
        ActionCode::LogIn,
        ActionCode::LogOut,
        ActionCode::OwnPassword,
        ActionCode::OwnPasswordChanged,
        ActionCode::Colours,
        ActionCode::UserAdded,
        ActionCode::UserChanged,
        ActionCode::UserPassword,
        ActionCode::UserLoggedOut,
        ActionCode::UserUnlocked,
        ActionCode::UserSwitchedOff,
        ActionCode::UserSwitchedOn,
        ActionCode::UserDeleted,
        ActionCode::AdminPasswordReset,
        ActionCode::MasterSourceAdded,
        ActionCode::MasterSourceChanged,
        ActionCode::MasterSourceOn,
        ActionCode::MasterSourceOff,
        ActionCode::MasterTestRead,
        ActionCode::MasterChanged,
        ActionCode::MasterLineSeen,
        ActionCode::MasterFileDecided,
        ActionCode::MasterFileWrittenAgain,
        ActionCode::MasterFolderLost,
        ActionCode::MasterFolderBack,
        ActionCode::MasterAdded,
        ActionCode::MasterRenamed,
        ActionCode::MasterDeleted,
        ActionCode::MasterAccountAdded,
        ActionCode::MasterAccountChanged,
        ActionCode::MasterAccountTested,
        ActionCode::MasterAccountCompared,
        ActionCode::MasterAccountLost,
        ActionCode::MasterAccountBack,
        ActionCode::MasterEarlierDifferent,
        ActionCode::MasterTradeMissing,
        ActionCode::MasterPositionDecided,
        ActionCode::MasterWentOn,
        ActionCode::MasterComparedAgain,
        ActionCode::XtsLogInAdded,
        ActionCode::XtsLogInChanged,
        ActionCode::XtsLogInDeleted,
        ActionCode::XtsLogInTested,
        ActionCode::XtsLoggedIn,
        ActionCode::XtsLoggedOut,
        ActionCode::XtsKeyTaken,
        ActionCode::ClientAdded,
        ActionCode::ClientChanged,
        ActionCode::ClientOn,
        ActionCode::ClientOff,
        ActionCode::ClientDeleted,
        ActionCode::ClientTested,
        ActionCode::MarketDataTested,
        ActionCode::MarketDataChanged,
        ActionCode::MarketDataLoggedIn,
        ActionCode::MarketDataLoggedOut,
        ActionCode::MarketDataStopped,
        ActionCode::ContractsLoaded,
        ActionCode::MirroringStarted,
        ActionCode::MirroringPaused,
        ActionCode::MirroringResumed,
        ActionCode::MirroringStopped,
        ActionCode::MirrorRulesChanged,
        ActionCode::MirrorRulesSeen,
        ActionCode::ProblemDone,
        ActionCode::LimitsChanged,
        ActionCode::AtLimitChanged,
        ActionCode::LimitReached,
        ActionCode::LimitNear,
        ActionCode::LimitNotWatched,
        ActionCode::LimitWatchedAgain,
        ActionCode::ClientAllowed,
        ActionCode::MasterTakenOver,
        ActionCode::PositionCorrected,
        ActionCode::PositionClosed,
        ActionCode::PositionForgotten,
        ActionCode::ClosedAtLimit,
        ActionCode::ModeSwitched,
        ActionCode::KillSwitchOn,
        ActionCode::KillSwitchOff,
        ActionCode::OrderCancelled,
        ActionCode::OrdersCancelled,
        ActionCode::NewPositionsStopped,
        ActionCode::EndOfDayChanged,
        ActionCode::OldFilesDeleted,
        ActionCode::StartWithWindowsOn,
        ActionCode::StartWithWindowsOff,
        ActionCode::SecondFolderChanged,
        ActionCode::SecondFolderLost,
        ActionCode::SecondFolderBack,
        ActionCode::BackupMade,
        ActionCode::BackupRestored,
        ActionCode::ReportMade,
        ActionCode::Downloaded,
        ActionCode::ClientListSaved,
        ActionCode::ClientListLoaded,
        ActionCode::ProblemFileSaved,
        ActionCode::OfficePcsOn,
        ActionCode::OfficePcsOff,
        ActionCode::OfficePortChanged,
        ActionCode::OfficeCodeMade,
        ActionCode::OfficePcConnected,
        ActionCode::OfficePcRemoved,
    ];

    /// The stored code, and the words when it was done and when it was refused.
    const fn entry(self) -> (&'static str, &'static str, &'static str) {
        match self {
            ActionCode::Started => ("app_started", "Started", "Start refused"),
            ActionCode::Stopped => ("app_stopped", "Stopped", "Stop refused"),
            ActionCode::FirstAdmin => ("first_admin", "Created the first admin", "First admin refused"),
            ActionCode::LogIn => ("log_in", "Logged in", "Log in refused"),
            ActionCode::LogOut => ("log_out", "Logged out", "Log out refused"),
            ActionCode::OwnPassword => ("own_password", "Chose an own password", "Own password refused"),
            ActionCode::OwnPasswordChanged => {
                ("own_password_changed", "Changed the own password", "New password refused")
            }
            ActionCode::Colours => ("colours", "Changed the colours", "Colours refused"),
            ActionCode::UserAdded => ("user_added", "Added a user", "New user refused"),
            ActionCode::UserChanged => ("user_changed", "Changed a user", "Change refused"),
            ActionCode::UserPassword => ("user_password", "Set a new password", "New password refused"),
            ActionCode::UserLoggedOut => ("user_logged_out", "Logged out a user", "Log out now refused"),
            ActionCode::UserUnlocked => ("user_unlocked", "Unlocked a user", "Unlock refused"),
            ActionCode::UserSwitchedOff => ("user_switched_off", "Switched off a user", "Switch off refused"),
            ActionCode::UserSwitchedOn => ("user_switched_on", "Switched on a user", "Switch on refused"),
            ActionCode::UserDeleted => ("user_deleted", "Deleted a user", "Delete refused"),
            ActionCode::AdminPasswordReset => ("admin_password_reset", "Reset an admin password", "Reset refused"),
            ActionCode::MasterSourceAdded => {
                ("master_source_added", "Set up master files", "Setting up master files refused")
            }
            ActionCode::MasterSourceChanged => {
                ("master_source_changed", "Changed the master files", "Change of the master files refused")
            }
            ActionCode::MasterSourceOn => ("master_source_on", "Switched on master files", "Switch on refused"),
            ActionCode::MasterSourceOff => ("master_source_off", "Switched off master files", "Switch off refused"),
            ActionCode::MasterTestRead => ("master_test_read", "Test read of master files", "Test read refused"),
            ActionCode::MasterChanged => ("master_changed", "Changed the master", "Change of the master refused"),
            ActionCode::MasterLineSeen => ("master_line_seen", "Marked a line as seen", "Mark as seen refused"),
            ActionCode::MasterFileDecided => {
                ("master_file_decided", "Decided about a file written again", "Decision refused")
            }
            ActionCode::MasterFileWrittenAgain => {
                ("master_file_written_again", "A master file was written again", "File refused")
            }
            ActionCode::MasterFolderLost => {
                ("master_folder_lost", "Lost the folder of the master files", "Folder refused")
            }
            ActionCode::MasterFolderBack => {
                ("master_folder_back", "Reached the folder of the master files again", "Folder refused")
            }
            ActionCode::MasterAdded => ("master_added", "Added a master", "New master refused"),
            ActionCode::MasterRenamed => ("master_renamed", "Renamed a master", "New name refused"),
            ActionCode::MasterDeleted => ("master_deleted", "Deleted a master", "Delete refused"),
            ActionCode::MasterAccountAdded => {
                ("master_account_added", "Set up a master account", "Setting up a master account refused")
            }
            ActionCode::MasterAccountChanged => {
                ("master_account_changed", "Changed a master account", "Change of a master account refused")
            }
            ActionCode::MasterAccountTested => {
                ("master_account_tested", "Test read of a master account", "Test read of a master account failed")
            }
            ActionCode::MasterAccountCompared => (
                "master_account_compared",
                "Compared a master account with the files",
                "Comparing with the files failed",
            ),
            ActionCode::MasterAccountLost => {
                ("master_account_lost", "The broker does not answer for a master account", "Reading refused")
            }
            ActionCode::MasterAccountBack => {
                ("master_account_back", "The broker answers again for a master account", "Reading refused")
            }
            ActionCode::MasterEarlierDifferent => {
                ("master_earlier_different", "Earlier positions of the master differ", "Comparison refused")
            }
            ActionCode::MasterTradeMissing => {
                ("master_trade_missing", "A trade of the master is missing at the broker", "Trade refused")
            }
            ActionCode::MasterPositionDecided => {
                ("master_position_decided", "Decided about positions of the master", "Decision refused")
            }
            ActionCode::MasterWentOn => {
                ("master_went_on", "Went on with the app's count of the master", "Going on refused")
            }
            ActionCode::MasterComparedAgain => {
                ("master_compared_again", "Compared the positions of the master again", "Comparing again refused")
            }
            ActionCode::XtsLogInAdded => ("xts_log_in_added", "Added an XTS log in", "New log in refused"),
            ActionCode::XtsLogInChanged => {
                ("xts_log_in_changed", "Changed an XTS log in", "Change of the log in refused")
            }
            ActionCode::XtsLogInDeleted => ("xts_log_in_deleted", "Deleted an XTS log in", "Delete refused"),
            ActionCode::XtsLogInTested => ("xts_log_in_tested", "Tested an XTS log in", "Test of an XTS log in failed"),
            ActionCode::XtsLoggedIn => ("xts_logged_in", "Logged in to XTS", "XTS log in refused"),
            ActionCode::XtsLoggedOut => ("xts_logged_out", "Logged out of XTS", "XTS log out refused"),
            ActionCode::XtsKeyTaken => ("xts_key_taken", "Another program logged in with a key", "Log in refused"),
            ActionCode::ClientAdded => ("client_added", "Added a client", "New client refused"),
            ActionCode::ClientChanged => ("client_changed", "Changed a client", "Change of the client refused"),
            ActionCode::ClientOn => ("client_on", "Switched on a client", "Switch on refused"),
            ActionCode::ClientOff => ("client_off", "Switched off a client", "Switch off refused"),
            ActionCode::ClientDeleted => ("client_deleted", "Deleted a client", "Delete refused"),
            ActionCode::ClientTested => ("client_tested", "Tested a client", "Test of a client failed"),
            ActionCode::MarketDataTested => ("market_data_tested", "Tested Market Data", "Test of Market Data failed"),
            ActionCode::MarketDataChanged => {
                ("market_data_changed", "Changed the Market Data log in", "Change of Market Data refused")
            }
            ActionCode::MarketDataLoggedIn => {
                ("market_data_logged_in", "Logged in to Market Data", "Market Data log in refused")
            }
            ActionCode::MarketDataLoggedOut => {
                ("market_data_logged_out", "Logged out of Market Data", "Market Data log out refused")
            }
            ActionCode::MarketDataStopped => {
                ("market_data_stopped", "Market Data ended too often", "Market Data refused")
            }
            ActionCode::ContractsLoaded => ("contracts_loaded", "Loaded the contract list", "Contract list not loaded"),
            ActionCode::MirroringStarted => ("mirroring_started", "Started mirroring", "Start of mirroring refused"),
            ActionCode::MirroringPaused => ("mirroring_paused", "Paused mirroring", "Pause refused"),
            ActionCode::MirroringResumed => ("mirroring_resumed", "Resumed mirroring", "Resume refused"),
            ActionCode::MirroringStopped => ("mirroring_stopped", "Stopped mirroring", "Stop of mirroring refused"),
            ActionCode::MirrorRulesChanged => {
                ("mirror_rules_changed", "Changed the rules of mirroring", "Change of the rules refused")
            }
            ActionCode::MirrorRulesSeen => {
                ("mirror_rules_seen", "Looked at the rules of mirroring", "Look at the rules refused")
            }
            ActionCode::ProblemDone => ("problem_done", "Marked a problem as done", "Mark as done refused"),
            ActionCode::LimitsChanged => {
                ("limits_changed", "Changed the limits of a client", "Change of limits refused")
            }
            ActionCode::AtLimitChanged => {
                ("at_limit_changed", "Changed what happens at a limit", "Change of what happens at a limit refused")
            }
            ActionCode::LimitReached => ("limit_reached", "A client reached its limit", "Limit refused"),
            ActionCode::LimitNear => ("limit_near", "A client is close to its loss limit", "Limit refused"),
            ActionCode::LimitNotWatched => {
                ("limit_not_watched", "The limits of a client cannot be watched", "Limit refused")
            }
            ActionCode::LimitWatchedAgain => {
                ("limit_watched_again", "The limits of a client are watched again", "Limit refused")
            }
            ActionCode::ClientAllowed => ("client_allowed", "Let a stopped client trade again", "Allow again refused"),
            ActionCode::MasterTakenOver => (
                "master_taken_over",
                "Took over a master's positions from the broker",
                "Taking over a master's positions refused",
            ),
            ActionCode::PositionCorrected => {
                ("position_corrected", "Corrected a position of a client", "Position not corrected")
            }
            ActionCode::PositionClosed => ("position_closed", "Closed a position of a client", "Position not closed"),
            ActionCode::PositionForgotten => {
                ("position_forgotten", "Marked a position as closed outside the app", "Mark as closed refused")
            }
            ActionCode::ClosedAtLimit => {
                ("closed_at_limit", "Closed a position at a limit", "Position at a limit not closed")
            }
            ActionCode::ModeSwitched => ("mode_switched", "Switched between TEST and LIVE", "Switch refused"),
            ActionCode::KillSwitchOn => ("kill_switch_on", "Pressed the kill switch", "Kill switch refused"),
            ActionCode::KillSwitchOff => {
                ("kill_switch_off", "Released the kill switch", "Release of the kill switch refused")
            }
            ActionCode::OrderCancelled => ("order_cancelled", "Cancelled an order", "Cancel refused"),
            ActionCode::OrdersCancelled => ("orders_cancelled", "Cancelled all orders", "Cancel refused"),
            ActionCode::NewPositionsStopped => {
                ("new_positions_stopped", "Stopped new positions after a refused order", "Stop refused")
            }
            ActionCode::EndOfDayChanged => {
                ("end_of_day_changed", "Changed the end-of-day settings", "Change of the end-of-day settings refused")
            }
            ActionCode::OldFilesDeleted => ("old_files_deleted", "Deleted old files", "Old files not deleted"),
            ActionCode::StartWithWindowsOn => {
                ("start_with_windows_on", "Switched on the start with Windows", "Switch on refused")
            }
            ActionCode::StartWithWindowsOff => {
                ("start_with_windows_off", "Switched off the start with Windows", "Switch off refused")
            }
            ActionCode::SecondFolderChanged => {
                ("second_folder_changed", "Changed the second backup folder", "Change of the backup folder refused")
            }
            ActionCode::SecondFolderLost => ("second_folder_lost", "Lost the second backup folder", "Folder refused"),
            ActionCode::SecondFolderBack => {
                ("second_folder_back", "Reached the second backup folder again", "Folder refused")
            }
            ActionCode::BackupMade => ("backup_made", "Made a backup", "Backup not made"),
            ActionCode::BackupRestored => ("backup_restored", "Restored a backup", "Restore refused"),
            ActionCode::ReportMade => ("report_made", "Made the end-of-day report", "Report not made"),
            ActionCode::Downloaded => ("downloaded", "Downloaded an Excel file", "Download refused"),
            ActionCode::ClientListSaved => {
                ("client_list_saved", "Saved the client list", "Saving the client list refused")
            }
            ActionCode::ClientListLoaded => ("client_list_loaded", "Loaded a client list", "Client list refused"),
            ActionCode::ProblemFileSaved => ("problem_file_saved", "Saved a problem file", "Problem file refused"),
            ActionCode::OfficePcsOn => ("office_pcs_on", "Let office PCs in", "Letting office PCs in refused"),
            ActionCode::OfficePcsOff => {
                ("office_pcs_off", "Let office PCs in no more", "Switching office PCs off refused")
            }
            ActionCode::OfficePortChanged => {
                ("office_port_changed", "Changed the port for office PCs", "Change of the port refused")
            }
            ActionCode::OfficeCodeMade => ("office_code_made", "Made a connection code", "Connection code refused"),
            ActionCode::OfficePcConnected => ("office_pc_connected", "An office PC was connected", "Office PC refused"),
            ActionCode::OfficePcRemoved => {
                ("office_pc_removed", "Removed an office PC", "Removing an office PC refused")
            }
        }
    }

    pub const fn as_str(self) -> &'static str {
        self.entry().0
    }

    pub const fn title(self, done: bool) -> &'static str {
        if done { self.entry().1 } else { self.entry().2 }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.as_str() == text)
    }
}

/// Who did it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    /// The app itself.
    System,
    /// Someone who typed a user ID that does not exist. What was typed is not kept: it may be a password typed into
    /// the wrong field.
    Unknown {
        pc: Pc,
    },
    /// The Windows user who reset an admin password on the main PC without logging in.
    WindowsUser(String),
    Person {
        user_id: UserId,
        name: String,
        right: AccessRight,
        pc: Pc,
    },
}

impl Who {
    /// As in the PC column. What nobody did at another PC, the app did on the main PC.
    fn pc(&self) -> &str {
        match self {
            Who::System | Who::WindowsUser(_) => MAIN_PC,
            Who::Unknown { pc } | Who::Person { pc, .. } => pc.name(),
        }
    }
}

impl From<&Person> for Who {
    fn from(person: &Person) -> Self {
        Who::Person {
            user_id: person.user_id.clone(),
            name: person.name.clone(),
            right: person.right,
            pc: person.pc.clone(),
        }
    }
}

/// One action to save.
#[derive(Debug, Clone)]
pub struct Action {
    pub at: Timestamp,
    pub who: Who,
    pub code: ActionCode,
    /// Why it was refused, as a stable word; `None` when it was done.
    pub refused: Option<&'static str>,
    pub subject: Option<String>,
    /// What the Details column shows. Never a password.
    pub details: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub trace_id: Uuid,
}

impl Action {
    pub fn done(at: Timestamp, who: Who, code: ActionCode, details: impl Into<String>, trace_id: Uuid) -> Self {
        Self {
            at,
            who,
            code,
            refused: None,
            subject: None,
            details: details.into(),
            before: None,
            after: None,
            trace_id,
        }
    }

    #[must_use]
    pub fn about(mut self, user_id: &UserId) -> Self {
        self.subject = Some(user_id.as_str().to_owned());
        self
    }

    #[must_use]
    pub fn values(mut self, before: Option<Value>, after: Option<Value>) -> Self {
        self.before = before;
        self.after = after;
        self
    }

    #[must_use]
    pub fn refused(mut self, reason: &'static str) -> Self {
        self.refused = Some(reason);
        self
    }
}

/// Saves an action, with the mode that holds then. Call it in the transaction of the change it is about.
pub async fn save(conn: &mut PgConnection, action: &Action) -> Result<(), sqlx::Error> {
    let (actor, user_id, name, right) = match &action.who {
        Who::System => ("system", None, None, None),
        Who::Unknown { .. } => ("unknown", None, None, None),
        Who::WindowsUser(name) => ("windows_user", None, Some(name.as_str()), None),
        Who::Person { user_id, name, right, .. } => {
            ("person", Some(user_id.as_str()), Some(name.as_str()), Some(right.as_str()))
        }
    };
    sqlx::query(
        "INSERT INTO action_record (at, actor, user_id, actor_name, access_right, pc, action, result, reason, subject, \
                                    details, before, after, mode, trace_id) \
         VALUES ($1, $2::actor_kind, $3, $4, $5::access_right, $6, $7, $8::action_result, $9, $10, $11, $12, $13, \
                 coalesce((SELECT mode FROM mirror_state), 'test'), $14)",
    )
    .bind(jiff_sqlx::Timestamp::from(action.at))
    .bind(actor)
    .bind(user_id)
    .bind(name)
    .bind(right)
    .bind(action.who.pc())
    .bind(action.code.as_str())
    .bind(if action.refused.is_some() { "refused" } else { "done" })
    .bind(action.refused)
    .bind(action.subject.as_deref())
    .bind(&action.details)
    .bind(&action.before)
    .bind(&action.after)
    .bind(action.trace_id)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_its_own_code_that_reads_back() {
        for code in ActionCode::ALL {
            assert_eq!(ActionCode::parse(code.as_str()), Some(code));
        }
    }
}
