//! Users: the user ID, the name, the state, the lock after wrong tries and the rule that one admin always stays
//! (brief of part 1, rules 2, 3 and 6).

use std::fmt;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::rights::AccessRight;

/// Wrong tries in a row that lock a user ID.
pub const WRONG_TRIES_THAT_LOCK: u32 = 5;
/// How long the lock lasts.
pub const LOCK_TIME: SignedDuration = SignedDuration::from_mins(5);
/// A session ends after this long without use.
pub const IDLE_TIME: SignedDuration = SignedDuration::from_hours(12);
const NAME_MAX: usize = 60;

/// A user ID: 2 to 30 small letters, digits, dots, hyphens or underscores.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct UserId(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Use 2 to 30 small letters, digits, dot, hyphen or underscore.")]
pub struct BadUserId;

impl UserId {
    pub fn parse(text: &str) -> Result<Self, BadUserId> {
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_');
        if (2..=30).contains(&text.len()) && text.chars().all(allowed) {
            Ok(Self(text.to_owned()))
        } else {
            Err(BadUserId)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for UserId {
    type Error = BadUserId;

    fn try_from(text: String) -> Result<Self, BadUserId> {
        Self::parse(&text)
    }
}

impl From<UserId> for String {
    fn from(user_id: UserId) -> Self {
        user_id.0
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Write a name of 1 to 60 characters.")]
pub struct BadName;

/// A person's name as typed, without spaces around it.
pub fn check_name(text: &str) -> Result<String, BadName> {
    let name = text.trim();
    if (1..=NAME_MAX).contains(&name.chars().count()) && !name.chars().any(char::is_control) {
        Ok(name.to_owned())
    } else {
        Err(BadName)
    }
}

/// Whether a user can log in at all. A deleted user is kept, so the records keep the name and the ID is never used
/// again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserState {
    On,
    SwitchedOff,
    Deleted,
}

impl UserState {
    pub const ALL: [UserState; 3] = [UserState::On, UserState::SwitchedOff, UserState::Deleted];

    pub const fn as_str(self) -> &'static str {
        match self {
            UserState::On => "on",
            UserState::SwitchedOff => "switched_off",
            UserState::Deleted => "deleted",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == text)
    }
}

/// The wrong tries of a user ID and its lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tries {
    pub wrong: u32,
    pub locked_until: Option<Timestamp>,
}

impl Tries {
    /// The end of the lock, while it lasts.
    pub fn lock_at(self, now: Timestamp) -> Option<Timestamp> {
        self.locked_until.filter(|until| *until > now)
    }

    /// The tries after one more wrong password. After a lock has passed the count starts again.
    #[must_use]
    pub fn after_wrong(self, now: Timestamp) -> Self {
        let before = if self.locked_until.is_some() { 0 } else { self.wrong };
        let wrong = before + 1;
        let locked_until =
            (wrong >= WRONG_TRIES_THAT_LOCK).then(|| now.checked_add(LOCK_TIME).unwrap_or(Timestamp::MAX));
        Self { wrong, locked_until }
    }

    /// Tries left before the lock.
    pub const fn left(self) -> u32 {
        WRONG_TRIES_THAT_LOCK.saturating_sub(self.wrong)
    }
}

/// Whether a user counts as "an admin who is switched on" (rule 2).
pub const fn is_active_admin(right: AccessRight, state: UserState) -> bool {
    matches!((right, state), (AccessRight::Everything, UserState::On))
}

/// Rule 2: one admin who is switched on always stays. `others` is how many there are besides the changed user.
pub const fn keeps_an_admin(others: i64, was_admin: bool, stays_admin: bool) -> bool {
    !was_admin || stays_admin || others > 0
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn rule_3_a_user_id_has_2_to_30_small_letters_digits_dots_hyphens_or_underscores() {
        for good in ["ab", "asha", "a.b-c_9", "00", &"x".repeat(30)] {
            assert!(UserId::parse(good).is_ok(), "{good}");
        }
        for bad in ["", "a", "Asha", "asha mehta", "अशा", "asha@x", " asha", &"x".repeat(31)] {
            assert_eq!(UserId::parse(bad), Err(BadUserId), "{bad}");
        }
    }

    #[test]
    fn a_name_is_trimmed_and_has_1_to_60_characters() {
        assert_eq!(check_name("  Asha Mehta ").unwrap(), "Asha Mehta");
        assert_eq!(check_name(&"n".repeat(60)).unwrap().len(), 60);
        for bad in ["", "   ", "a\nb", &"n".repeat(61)] {
            assert_eq!(check_name(bad), Err(BadName), "{bad:?}");
        }
    }

    #[test]
    fn rule_6_the_5th_wrong_try_locks_for_5_minutes_and_then_the_count_starts_again() {
        let now: Timestamp = "2026-12-28T05:17:02Z".parse().unwrap();
        let mut tries = Tries::default();
        for left in [4, 3, 2, 1] {
            tries = tries.after_wrong(now);
            assert_eq!((tries.left(), tries.lock_at(now)), (left, None));
        }
        tries = tries.after_wrong(now);
        let until: Timestamp = "2026-12-28T05:22:02Z".parse().unwrap();
        assert_eq!(tries.lock_at(now), Some(until));
        assert_eq!(tries.lock_at("2026-12-28T05:22:01.999Z".parse().unwrap()), Some(until));
        assert_eq!(tries.lock_at(until), None, "open again after 5 minutes");
        assert_eq!(tries.after_wrong(until), Tries { wrong: 1, locked_until: None });
    }

    #[test]
    fn rule_2_the_last_switched_on_admin_cannot_stop_being_one() {
        assert!(!keeps_an_admin(0, true, false));
        assert!(keeps_an_admin(1, true, false), "another admin stays");
        assert!(keeps_an_admin(0, true, true), "a new name changes nothing");
        assert!(keeps_an_admin(0, false, false), "not an admin before");
        assert!(is_active_admin(AccessRight::Everything, UserState::On));
        assert!(!is_active_admin(AccessRight::Everything, UserState::SwitchedOff));
        assert!(!is_active_admin(AccessRight::DailyWork, UserState::On));
    }

    proptest! {
        #[test]
        fn any_accepted_user_id_holds_only_allowed_characters(text in ".{0,40}") {
            if let Ok(id) = UserId::parse(&text) {
                prop_assert!(id.as_str().bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_')));
                prop_assert!((2..=30).contains(&id.as_str().len()));
            }
        }
    }
}
