//! The password rule (brief of part 1, rule 4): at least 8 characters with 3 of these 4: small letter, capital letter,
//! digit, sign; and not the user ID in it.

use crate::users::UserId;

pub const MIN_CHARACTERS: usize = 8;
/// Long enough for any phrase, short enough that hashing one never takes long.
pub const MAX_CHARACTERS: usize = 128;
/// How many of the four kinds a password needs.
const KINDS_NEEDED: usize = 3;

/// Why a password is refused, in the words shown under the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PasswordProblem {
    #[error("Use at least 8 characters.")]
    TooShort,
    #[error("Use at most 128 characters.")]
    TooLong,
    #[error("Use 3 of these: small letter, capital letter, digit, sign.")]
    TooFewKinds,
    #[error("The password may not contain the user ID.")]
    HoldsUserId,
}

/// Checks a new password for `user_id`.
pub fn check_new(password: &str, user_id: &UserId) -> Result<(), PasswordProblem> {
    let characters = password.chars().count();
    if characters < MIN_CHARACTERS {
        return Err(PasswordProblem::TooShort);
    }
    if characters > MAX_CHARACTERS {
        return Err(PasswordProblem::TooLong);
    }
    let has = |kind: fn(char) -> bool| usize::from(password.chars().any(kind));
    let kinds = has(char::is_lowercase)
        + has(char::is_uppercase)
        + has(char::is_numeric)
        + has(|c| !c.is_alphanumeric() && !c.is_control());
    if kinds < KINDS_NEEDED {
        return Err(PasswordProblem::TooFewKinds);
    }
    if password.to_lowercase().contains(user_id.as_str()) {
        return Err(PasswordProblem::HoldsUserId);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(password: &str) -> Result<(), PasswordProblem> {
        check_new(password, &UserId::parse("asha").unwrap())
    }

    #[test]
    fn rule_4_needs_8_characters_and_3_of_the_4_kinds() {
        assert_eq!(check("Abcde1!"), Err(PasswordProblem::TooShort));
        assert_eq!(check("abcdefgh"), Err(PasswordProblem::TooFewKinds));
        assert_eq!(check("abcdefg1"), Err(PasswordProblem::TooFewKinds));
        for good in ["abcdef1!", "Abcdefg1", "Abcdefg!", "ABCDEF1!", "Two words 7"] {
            assert_eq!(check(good), Ok(()), "{good}");
        }
        assert_eq!(check(&"Ab1!".repeat(33)), Err(PasswordProblem::TooLong));
    }

    #[test]
    fn rule_4_may_not_hold_the_user_id_in_any_case() {
        for bad in ["asha1234A!", "My-ASHA-99", "x9Ashax9!"] {
            assert_eq!(check(bad), Err(PasswordProblem::HoldsUserId), "{bad}");
        }
    }

    #[test]
    fn characters_are_counted_not_bytes() {
        assert_eq!(check("Aé1!ñü9"), Err(PasswordProblem::TooShort), "seven characters in ten bytes");
    }
}
