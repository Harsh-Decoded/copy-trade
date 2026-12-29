//! The three rights and what each one allows (brief of part 1, "Rights"). Every command of the engine names the
//! [`Permission`] it needs, and this table is the only place that says who has it.

use serde::{Deserialize, Serialize};

/// What a person may do in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessRight {
    /// An admin: also users, clients, limits, the master and all settings.
    Everything,
    /// Start, stop, pause, correct, close, cancel and XTS login. No settings.
    DailyWork,
    /// Sees the pages, presses nothing, can change the own password.
    OnlyLook,
}

impl AccessRight {
    pub const ALL: [AccessRight; 3] = [AccessRight::Everything, AccessRight::DailyWork, AccessRight::OnlyLook];

    /// As stored in the database.
    pub const fn as_str(self) -> &'static str {
        match self {
            AccessRight::Everything => "everything",
            AccessRight::DailyWork => "daily_work",
            AccessRight::OnlyLook => "only_look",
        }
    }

    /// As shown on the screens and in the records.
    pub const fn words(self) -> &'static str {
        match self {
            AccessRight::Everything => "Everything",
            AccessRight::DailyWork => "Daily work",
            AccessRight::OnlyLook => "Only look",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|right| right.as_str() == text)
    }

    pub const fn allows(self, permission: Permission) -> bool {
        match permission {
            Permission::SeePages | Permission::OwnAccount => true,
            Permission::DailyWork => matches!(self, AccessRight::Everything | AccessRight::DailyWork),
            Permission::ChangeSettings | Permission::ManageUsers => matches!(self, AccessRight::Everything),
        }
    }
}

/// What a command needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// See the Dashboard, Logs and actions, and the pages of the later parts.
    SeePages,
    /// Change the own password and colours, log out.
    OwnAccount,
    /// Start, stop, pause, correct, close, cancel and XTS login (later parts).
    DailyWork,
    /// Clients, limits, the master and the settings (later parts).
    ChangeSettings,
    /// See and change the users.
    ManageUsers,
}

impl Permission {
    pub const ALL: [Permission; 5] = [
        Permission::SeePages,
        Permission::OwnAccount,
        Permission::DailyWork,
        Permission::ChangeSettings,
        Permission::ManageUsers,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rights table of the brief, line by line.
    #[test]
    fn the_rights_table() {
        use AccessRight::{DailyWork, Everything, OnlyLook};
        let table = [
            (Permission::SeePages, [true, true, true]),
            (Permission::OwnAccount, [true, true, true]),
            (Permission::DailyWork, [true, true, false]),
            (Permission::ChangeSettings, [true, false, false]),
            (Permission::ManageUsers, [true, false, false]),
        ];
        assert_eq!(table.map(|(permission, _)| permission), Permission::ALL, "every permission has its line");
        for (permission, allowed) in table {
            assert_eq!([Everything, DailyWork, OnlyLook].map(|r| r.allows(permission)), allowed, "{permission:?}");
        }
    }

    #[test]
    fn stored_names_read_back() {
        for right in AccessRight::ALL {
            assert_eq!(AccessRight::parse(right.as_str()), Some(right));
        }
        assert_eq!(AccessRight::parse("Everything"), None);
    }
}
