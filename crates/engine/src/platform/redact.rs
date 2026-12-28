//! Names of values that must never reach a log line (standard 8.4). A safety net behind the rule that no code logs one.

/// What a redacted value is replaced with.
pub const REDACTED: &str = "[redacted]";

/// Parts of a field name that mark its value as sensitive. "token" covers the broker's access and session tokens.
const SENSITIVE_PARTS: [&str; 14] = [
    "secret",
    "password",
    "passwd",
    "token",
    "api_key",
    "apikey",
    "app_key",
    "appkey",
    "authorization",
    "account_number",
    "unique_key",
    "uniquekey",
    "private_key",
    "credentials",
];

/// Field names that are sensitive only as a whole word (a part match would hit ordinary words).
const SENSITIVE_WORDS: [&str; 2] = ["otp", "pin"];

/// Whether a field with this name holds a value that must not be written anywhere.
pub fn is_sensitive_key(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SENSITIVE_PARTS.iter().any(|part| name.contains(part))
        || name.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| SENSITIVE_WORDS.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_secrets_tokens_passwords_and_account_numbers() {
        for name in [
            "secret",
            "Secret",
            "db_password",
            "new_password",
            "passwordHash",
            "access_token",
            "accessToken",
            "api_key",
            "appKey",
            "secretKey",
            "Authorization",
            "account_number",
            "uniqueKey",
            "private_key",
            "credentials",
            "otp",
            "login_pin",
        ] {
            assert!(is_sensitive_key(name), "{name}");
        }
        for name in ["user_id", "right", "by", "footprint", "spinner", "options", "locked_secs", "session"] {
            assert!(!is_sensitive_key(name), "{name}");
        }
    }
}
