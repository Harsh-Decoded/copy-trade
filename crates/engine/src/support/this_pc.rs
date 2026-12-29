//! The people and PCs of Windows: they stand in folders, in the app log and in some records, and no setting of the app
//! names them (rule 41).

use std::path::PathBuf;

use super::hidden::StandIn;

/// What Windows calls the person and the PC. Plain values, so that a test can give its own.
#[derive(Debug, Clone, Default)]
pub(crate) struct ThisPc {
    pub windows_user: Option<String>,
    /// The PC and its domain; without a domain Windows gives the PC twice.
    pub names: Vec<String>,
    pub home: Option<PathBuf>,
}

impl ThisPc {
    /// The one place that asks the environment.
    pub fn from_environment() -> Self {
        let value = |name| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
        Self {
            windows_user: value("USERNAME").or_else(|| value("USER")),
            names: ["COMPUTERNAME", "USERDOMAIN"].into_iter().filter_map(value).collect(),
            home: std::env::home_dir(),
        }
    }

    /// The home folder as Windows writes it and as PostgreSQL does, with "/".
    pub fn home_as_written(&self) -> Vec<String> {
        // Without a folder of its own there is no name in it, and "C:\" would be found everywhere.
        let Some(home) = self.home.as_ref().filter(|home| home.file_name().is_some()) else { return Vec::new() };
        let home = home.to_string_lossy();
        let home = home.trim_end_matches(['\\', '/']);
        vec![home.to_owned(), home.replace('\\', "/")]
    }
}

/// The PC of a folder such as "\\OFFICE2\backup".
pub(crate) fn pc_of(folder: &str) -> Option<&str> {
    let path = folder.strip_prefix(r"\\")?;
    Some(&path[..pc_length(path)]).filter(|pc| !pc.is_empty())
}

fn pc_length(path: &str) -> usize {
    path.find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '@'))).unwrap_or(path.len())
}

/// Hides the PC in "\\OFFICE2\backup" and the person in "C:\Users\Asha\Desktop", also those the app does not know, such
/// as in a folder of an earlier setting.
pub(super) fn without_names_in_paths(text: &str) -> String {
    without_people(&without_pcs(text))
}

fn without_pcs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(r"\\") {
        let (before, after) = rest.split_at(at);
        out.push_str(before);
        let path = after.trim_start_matches('\\');
        let pc = if can_begin_a_share(&out) { pc_length(path) } else { 0 };
        out.push_str(&after[..after.len() - path.len()]);
        if path[..pc].chars().any(char::is_alphanumeric) {
            out.push_str(&StandIn::OtherPc.to_string());
        } else {
            out.push_str(&path[..pc]);
        }
        rest = &path[pc..];
    }
    out.push_str(rest);
    out
}

/// Whether two "\" after this text begin the name of a PC. In "C:\\data\\logs", as some messages write a folder, they
/// do not.
fn can_begin_a_share(before: &str) -> bool {
    let mut back = before.chars().rev();
    match back.next() {
        None => true,
        Some(':') => {
            let is_a_drive =
                back.next().is_some_and(char::is_alphabetic) && !back.next().is_some_and(char::is_alphanumeric);
            !is_a_drive
        }
        Some(last) => last.is_whitespace() || "\"'“‘(<[=,;|".contains(last),
    }
}

fn without_people(text: &str) -> String {
    const USERS: &str = "users";
    const SEPARATORS: [char; 2] = ['\\', '/'];
    let small = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let (mut from, mut at) = (0, 0);
    while let Some(found) = small[at..].find(USERS) {
        let users = at + found;
        at = users + USERS.len();
        let drive = small[..users].trim_end_matches(SEPARATORS);
        let after = text[at..].trim_start_matches(SEPARATORS);
        // Only right below a drive or a share: the app's own code has a folder "users" too.
        let is_of_windows = drive.len() < users && drive.ends_with([':', ']', '$']) && after.len() < text.len() - at;
        // A name may hold spaces, so it goes to the next part of the path or to the end of the quotes.
        let name = after.find(['\\', '/', '"', '\'', '”', '’', ':', ',', ';', ')', '\n', '\r']).unwrap_or(after.len());
        if is_of_windows && name > 0 && !after.starts_with('[') {
            let name_at = text.len() - after.len();
            out.push_str(&text[from..name_at]);
            out.push_str(&StandIn::WindowsUser.to_string());
            from = name_at + name;
            at = from;
        }
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pc_of_a_share_is_hidden_also_as_a_message_writes_the_folder() {
        for (text, shown) in [
            (r"\\OFFICE2\backup is away", r"\\[other PC]\backup is away"),
            (r"the folder \\192.0.2.7\trades, \\nas-1\x", r"the folder \\[other PC]\trades, \\[other PC]\x"),
            (r#"open "\\\\OFFICE2\\backup\\a.zip""#, r#"open "\\\\[other PC]\\backup\\a.zip""#),
            (r"folder:\\OFFICE2\backup", r"folder:\\[other PC]\backup"),
            (r"D:\trades\28 and D:\\trades\\28", r"D:\trades\28 and D:\\trades\\28"),
            (r"\\[this PC]\\backup and \\.\pipe", r"\\[this PC]\\backup and \\.\pipe"),
        ] {
            assert_eq!(without_names_in_paths(text), shown);
        }
    }

    #[test]
    fn the_person_in_a_folder_of_windows_is_hidden_but_code_of_the_app_stays() {
        for (text, shown) in [
            (r"C:\Users\Rakesh Jain\Desktop\trades", r"C:\Users\[Windows user]\Desktop\trades"),
            (r#""C:\\Users\\Rakesh Jain\\trades""#, r#""C:\\Users\\[Windows user]\\trades""#),
            ("C:/users/RAKESH~1/x and D:\\Users\\R", "C:/users/[Windows user]/x and D:\\Users\\[Windows user]"),
            (r"\\OFFICE2\Users\Rakesh\x", r"\\[other PC]\Users\[Windows user]\x"),
            (r"C:\Users\[Windows user]\x", r"C:\Users\[Windows user]\x"),
            (r"src\users\admin.rs:42 of 3 users", r"src\users\admin.rs:42 of 3 users"),
        ] {
            assert_eq!(without_names_in_paths(text), shown);
        }
    }

    #[test]
    fn only_a_share_names_a_pc() {
        assert_eq!(pc_of(r"\\OFFICE2\backup"), Some("OFFICE2"));
        assert_eq!(pc_of(r"D:\backup"), None);
        assert_eq!(pc_of(r"\\?\D:\backup"), None);
    }

    #[test]
    fn a_home_folder_is_known_with_both_slashes() {
        let pc = |home: &str| ThisPc { home: Some(home.into()), ..ThisPc::default() };
        assert_eq!(pc(r"C:\Users\Asha Mehta").home_as_written(), [r"C:\Users\Asha Mehta", "C:/Users/Asha Mehta"]);
        assert_eq!(pc("/").home_as_written(), Vec::<String>::new());
    }
}
