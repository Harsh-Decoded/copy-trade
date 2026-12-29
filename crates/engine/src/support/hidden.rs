//! What must not leave this PC in a problem file (rule 41). Names, codes and server addresses are written as something
//! else, such as "Client 3"; keys and passwords are only searched for, because they must not be there at all.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddrV4};

use url::Url;

use super::this_pc::{ThisPc, without_names_in_paths};
use crate::platform::config::Secret;

/// What is written in the place of a name, a code or an address. The numbers are those of the app log, such as
/// `client_id`, so a number means the same client in every file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StandIn {
    Client(i64),
    LogIn(i64),
    Master(i64),
    MarketDataUser,
    /// A code that a dealer's key may trade for and that is no client here.
    OtherCode(usize),
    /// Somebody or something that was here before, or was only tried.
    Earlier(usize),
    Server,
    /// A person who uses the app, by the user ID: it is in the file anyway, and only the name must not be.
    User(String),
    WindowsUser,
    ThisPc,
    OtherPc,
    /// One that an admin let in (part 10); its number is that of the app log.
    OfficePc(i64),
    /// The folder of the Windows user, whose name is in it.
    Home,
}

/// How the stand-ins begin. The search of the finished file passes over them.
const STAND_INS: [&str; 11] = [
    "Client ",
    "Log in ",
    "Master ",
    "Market Data user",
    "Other code ",
    "Earlier name ",
    "[server]",
    "[Windows user]",
    "[this PC]",
    "[other PC]",
    "Office PC ",
];

/// Words that the app writes itself. As the name of a person or a PC they tell nobody who it is.
const WORDS_OF_THE_APP: [&str; 9] =
    ["admin", "administrator", "client", "dealer", "master", "system", "test", "unknown", "user"];

impl fmt::Display for StandIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StandIn::Client(id) => write!(f, "Client {id}"),
            StandIn::LogIn(id) => write!(f, "Log in {id}"),
            StandIn::Master(id) => write!(f, "Master {id}"),
            StandIn::MarketDataUser => f.write_str("Market Data user"),
            StandIn::OtherCode(no) => write!(f, "Other code {no}"),
            StandIn::Earlier(no) => write!(f, "Earlier name {no}"),
            StandIn::Server => f.write_str("[server]"),
            StandIn::User(user_id) => write!(f, "User {user_id}"),
            StandIn::WindowsUser => f.write_str("[Windows user]"),
            StandIn::ThisPc => f.write_str("[this PC]"),
            StandIn::OtherPc => f.write_str("[other PC]"),
            StandIn::OfficePc(id) => write!(f, "Office PC {id}"),
            StandIn::Home => f.write_str("~"),
        }
    }
}

impl StandIn {
    /// The names of people and PCs stand in sentences and paths. Inside a longer word they would be found by chance.
    const fn is_only_a_word(&self) -> bool {
        use StandIn::{Home, OfficePc, OtherPc, ThisPc, User, WindowsUser};
        matches!(self, User(_) | WindowsUser | ThisPc | OtherPc | OfficePc(_) | Home)
    }
}

/// From this length on a name or code is also found inside a longer word. A shorter one would be found by chance in
/// numbers and ids.
const FOUND_ANYWHERE: usize = 6;
/// A shorter key or password does not exist; it would be found everywhere.
const SHORTEST_SECRET: usize = 4;

#[derive(Debug, Clone)]
struct Place {
    stands_for: StandIn,
    /// The finished file is searched for it.
    is_checked: bool,
}

/// Everything the app knows that must not be in the file.
#[derive(Default)]
pub(crate) struct Hidden {
    /// By the text in lower case.
    places: HashMap<Vec<u8>, Place>,
    /// The lengths of these texts, the longest first.
    lengths: Vec<usize>,
    /// The first two bytes of these texts, to pass quickly over everything else.
    beginnings: HashSet<[u8; 2]>,
    secrets: Vec<String>,
    /// The stand-ins of the users, such as "User asha".
    users: Vec<String>,
    other_codes: usize,
    earlier: usize,
}

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hidden").field("places", &self.places.len()).finish_non_exhaustive()
    }
}

impl Hidden {
    /// A name that people gave.
    pub fn name(&mut self, text: &str, stands_for: StandIn) {
        self.add(text, Place { stands_for, is_checked: false });
    }

    /// The code of an account or the user of a key.
    pub fn code(&mut self, text: &str, stands_for: StandIn) {
        self.add(text, Place { stands_for, is_checked: true });
    }

    /// A code that belongs to no client of the app.
    pub fn other_code(&mut self, text: &str) {
        if self.stand_in(text).is_none() {
            self.other_codes += 1;
            self.code(text, StandIn::OtherCode(self.other_codes));
        }
    }

    /// A name and a code from the records of actions. They are often still in use, or one of them is.
    pub fn earlier(&mut self, name: Option<&str>, code: Option<&str>) {
        let name = name.filter(|name| !is_a_word_of_the_app(name));
        if name.is_none() && code.is_none() {
            return;
        }
        let known = code.and_then(|code| self.stand_in(code)).or_else(|| name.and_then(|name| self.stand_in(name)));
        let stands_for = known.unwrap_or_else(|| {
            self.earlier += 1;
            StandIn::Earlier(self.earlier)
        });
        if let Some(code) = code {
            self.code(code, stands_for.clone());
        }
        if let Some(name) = name {
            self.name(name, stands_for);
        }
    }

    /// A server, with or without the rest of its address.
    pub fn server(&mut self, address: &str) {
        let whole = if address.contains("://") { address.to_owned() } else { format!("https://{address}") };
        let url = Url::parse(&whole).ok();
        // The host of an IPv6 address stands in brackets, and a log line may write it without them.
        let host = url.as_ref().and_then(Url::host_str).unwrap_or(address).trim_matches(['[', ']']);
        if !is_this_pc(host) {
            self.code(host, StandIn::Server);
        }
    }

    /// A person who uses the app. Tell the codes first: a user ID that is a code must not come back as a stand-in.
    pub fn user(&mut self, name: &str, user_id: &str) {
        if is_a_word_of_the_app(name) || name.trim().eq_ignore_ascii_case(user_id) {
            return;
        }
        let code = self.place(user_id).filter(|place| place.is_checked).map(|place| place.stands_for.clone());
        let stands_for = code.unwrap_or_else(|| {
            let user = StandIn::User(user_id.to_owned());
            self.users.push(user.to_string());
            user
        });
        self.name(name, stands_for);
    }

    /// The person and the PC that this copy runs for.
    pub fn this_pc(&mut self, pc: &ThisPc) {
        for home in pc.home_as_written() {
            self.code(&home, StandIn::Home);
        }
        for name in &pc.names {
            self.pc(name, StandIn::ThisPc);
            if let Some(user) = &pc.windows_user {
                self.windows_user(&format!("{name}\\{user}"));
            }
        }
        if let Some(user) = &pc.windows_user {
            self.windows_user(user);
        }
    }

    /// A PC that folders are on.
    pub fn other_pc(&mut self, name: &str) {
        if !is_this_pc(name) {
            self.pc(name, StandIn::OtherPc);
        }
    }

    /// The name that an admin gave an office PC.
    pub fn office_pc(&mut self, id: i64, name: &str) {
        self.pc(name, StandIn::OfficePc(id));
    }

    /// A Windows user, such as "dealer1" or "OFFICE\dealer1".
    pub fn windows_user(&mut self, name: &str) {
        let user = match name.rsplit_once('\\') {
            Some((domain, user)) => {
                self.code(name, StandIn::WindowsUser);
                self.pc(domain, StandIn::OtherPc);
                user
            }
            None => name,
        };
        if !is_a_word_of_the_app(user) {
            self.name(user, StandIn::WindowsUser);
        }
    }

    fn pc(&mut self, name: &str, stands_for: StandIn) {
        if !is_a_word_of_the_app(name) {
            self.name(name, stands_for);
        }
    }

    pub fn secret(&mut self, secret: &Secret) {
        let text = secret.expose();
        if text.len() < SHORTEST_SECRET {
            return;
        }
        self.secrets.extend(in_json(text));
        self.secrets.push(text.to_owned());
    }

    fn place(&self, text: &str) -> Option<&Place> {
        self.places.get(text.trim().to_ascii_lowercase().as_bytes())
    }

    fn stand_in(&self, text: &str) -> Option<StandIn> {
        self.place(text).map(|place| place.stands_for.clone())
    }

    /// The first one that names a text keeps it: a client's code stays that client in the list of a dealer's codes.
    fn add(&mut self, text: &str, place: Place) {
        let text = text.trim();
        for form in in_json(text).into_iter().chain([text.to_owned()]) {
            let form = form.to_ascii_lowercase().into_bytes();
            // One letter tells nobody who it is.
            let &[first, second, ..] = form.as_slice() else { continue };
            self.beginnings.insert([first, second]);
            if !self.lengths.contains(&form.len()) {
                self.lengths.push(form.len());
                self.lengths.sort_unstable_by(|a, b| b.cmp(a));
            }
            self.places.entry(form).or_insert_with(|| place.clone());
        }
    }

    /// The name or code that begins at a place of a text in lower case, and its length.
    fn at(&self, text: &str, at: usize) -> Option<(usize, &Place)> {
        let &[first, second, ..] = text.as_bytes().get(at..)? else { return None };
        if !self.beginnings.contains(&[first, second]) || !text.is_char_boundary(at) {
            return None;
        }
        let starts_a_word = can_start_a_word(&text[..at]);
        self.lengths.iter().find_map(|&length| {
            let place = self.places.get(text.get(at..at + length)?.as_bytes())?;
            let is_a_word = starts_a_word && !text[at + length..].starts_with(is_in_a_word);
            let is_found_anywhere = length >= FOUND_ANYWHERE && !place.stands_for.is_only_a_word();
            (is_a_word || is_found_anywhere).then_some((length, place))
        })
    }

    /// The text as it goes into the file.
    pub fn replaced(&self, text: &str) -> String {
        let small = text.to_ascii_lowercase();
        let mut out = String::with_capacity(text.len());
        let (mut from, mut at) = (0, 0);
        while at < small.len() {
            match self.at(&small, at) {
                Some((length, place)) => {
                    out.push_str(&text[from..at]);
                    out.push_str(&place.stands_for.to_string());
                    at += length;
                    from = at;
                }
                None => at += 1,
            }
        }
        out.push_str(&text[from..]);
        without_names_in_paths(&without_ip_addresses(&without_hosts(&out)))
    }

    pub fn has_secret(&self, text: &str) -> bool {
        self.secrets.iter().any(|secret| text.contains(secret))
    }

    /// Whether a finished part of the file still holds a key, a password, a code or a server that the app knows.
    pub fn is_left_in(&self, text: &str) -> bool {
        if self.has_secret(text) {
            return true;
        }
        let small = text.to_ascii_lowercase();
        let mut at = 0;
        while at < small.len() {
            if let Some(length) = self.stand_in_at(text, at) {
                at += length;
            } else if self.at(&small, at).is_some_and(|(_, place)| place.is_checked) {
                return true;
            } else {
                at += 1;
            }
        }
        false
    }

    /// The length of the stand-in that begins at a place of a finished text.
    fn stand_in_at(&self, text: &str, at: usize) -> Option<usize> {
        let rest = text.as_bytes().get(at..)?;
        if rest.starts_with(b"User ")
            && let Some(user) = self.users.iter().find(|user| rest.starts_with(user.as_bytes()))
        {
            return Some(user.len());
        }
        let word = STAND_INS.iter().find(|word| rest.starts_with(word.as_bytes()))?;
        let digits = rest[word.len()..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        Some(word.len() + digits)
    }
}

/// The text as JSON writes it, when that is another one.
fn in_json(text: &str) -> Option<String> {
    let written = serde_json::Value::from(text).to_string();
    let inside = written.strip_prefix('"')?.strip_suffix('"')?;
    (inside != text).then(|| inside.to_owned())
}

/// A letter or a number of any language. "_" stands between words, as in `log_in_TC0101`.
fn is_in_a_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// Whether a word can start after this text. The letter of an escape such as "\t" or "\u0009" is no part of the word
/// that follows it.
fn can_start_a_word(before: &str) -> bool {
    let is_a_letter = matches!(before.as_bytes(), [.., b'\\', b't' | b'n' | b'r' | b'b' | b'f']);
    let is_a_number = before
        .as_bytes()
        .last_chunk::<6>()
        .is_some_and(|last| last.starts_with(b"\\u") && last[2..].iter().all(u8::is_ascii_hexdigit));
    is_a_letter || is_a_number || !before.ends_with(is_in_a_word)
}

fn is_a_word_of_the_app(name: &str) -> bool {
    WORDS_OF_THE_APP.iter().any(|word| name.trim().eq_ignore_ascii_case(word))
}

fn is_this_pc(host: &str) -> bool {
    host.is_empty() || host.ends_with("localhost") || host.parse::<IpAddr>().is_ok_and(is_own)
}

fn is_own(address: IpAddr) -> bool {
    address.is_loopback() || address.is_unspecified()
}

/// Hides the server of every web address, also of one that the app does not know any more.
fn without_hosts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + "://".len());
        out.push_str(before);
        let is_host = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']' | '@' | '%');
        let end = after.find(|c| !is_host(c)).unwrap_or(after.len());
        let (host, after) = after.split_at(end);
        let name = host.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()).map_or(host, |(name, _)| name);
        if is_this_pc(name.trim_matches(['[', ']', ':'])) {
            out.push_str(host);
        } else {
            out.push_str(&StandIn::Server.to_string());
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Hides every address of another computer, such as in "connection to 203.0.113.7:443 refused".
fn without_ip_addresses(text: &str) -> String {
    let is_part = |byte: u8| byte.is_ascii_hexdigit() || matches!(byte, b'.' | b':');
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut from, mut at) = (0, 0);
    while at < bytes.len() {
        if !is_part(bytes[at]) {
            at += 1;
            continue;
        }
        let end = at + bytes[at..].iter().take_while(|&&byte| is_part(byte)).count();
        let is_inside = |c: char| is_in_a_word(c) || c == '_';
        let stands_alone = !text[..at].ends_with(is_inside) && !text[end..].starts_with(is_inside);
        let whole = &text[at..end];
        let address = whole.trim_matches(['.']).trim_end_matches(':');
        if stands_alone && other_computer(address) {
            out.push_str(&text[from..at]);
            out.push_str(&StandIn::Server.to_string());
            from = end;
        }
        at = end;
    }
    out.push_str(&text[from..]);
    out
}

fn other_computer(text: &str) -> bool {
    let v4 = || text.parse::<Ipv4Addr>().ok().or_else(|| text.parse::<SocketAddrV4>().ok().map(|full| *full.ip()));
    // Two words with "::" between them, as code has them, are no address.
    let v6 = || (text.matches(':').count() > 2).then(|| text.parse::<Ipv6Addr>().ok()).flatten();
    v4().map(IpAddr::from).or_else(|| v6().map(IpAddr::from)).is_some_and(|address| !is_own(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hidden() -> Hidden {
        let mut hidden = Hidden::default();
        hidden.name("Kiran Rao", StandIn::Client(3));
        hidden.code("TC0101", StandIn::Client(3));
        hidden.name("Asha", StandIn::Client(4));
        hidden.code("A12", StandIn::Client(4));
        hidden.name("Office dealer", StandIn::LogIn(1));
        hidden.code("DEALTEST", StandIn::LogIn(1));
        hidden.server("https://xts.example.com:3000/interactive");
        hidden.secret(&Secret::new("s3cr\"et-key"));
        hidden
    }

    #[test]
    fn names_and_codes_get_the_number_of_the_client() {
        let hidden = hidden();
        assert_eq!(hidden.replaced("Client of Kiran Rao (TC0101) is on"), "Client of Client 3 (Client 3) is on");
        assert_eq!(hidden.replaced("refused KIRAN RAO, tc0101."), "refused Client 3, Client 3.");
        assert_eq!(hidden.replaced("log in by DEALTEST of Office dealer"), "log in by Log in 1 of Log in 1");
        assert_eq!(hidden.replaced("nothing to hide"), "nothing to hide");
    }

    #[test]
    fn a_short_name_or_code_is_only_a_whole_word() {
        let hidden = hidden();
        assert_eq!(
            hidden.replaced("Asha: A12, id 9A12F, Ashana, ref_A12"),
            "Client 4: Client 4, id 9A12F, Ashana, ref_Client 4"
        );
        assert_eq!(hidden.replaced("éasha ashaé"), "éasha ashaé", "a letter outside ASCII is a letter too");
        assert_eq!(hidden.replaced("“Asha”, ‘A12’…"), "“Client 4”, ‘Client 4’…", "but a quotation mark is none");
    }

    #[test]
    fn a_short_name_after_a_tab_or_a_line_break_is_a_whole_word() {
        let hidden = hidden();
        let said = r"3\t1\tAsha\tA12\nAsha \u0009A12, C:\atA12";
        let shown = r"3\t1\tClient 4\tClient 4\nClient 4 \u0009Client 4, C:\atA12";
        assert!(hidden.is_left_in(said), "the search of the finished file sees it too");
        assert_eq!(hidden.replaced(said), shown);
        assert!(!hidden.is_left_in(shown));
    }

    #[test]
    fn a_long_code_is_found_inside_a_longer_word() {
        assert_eq!(hidden().replaced("orderTC0101NIFTY"), "orderClient 3NIFTY");
    }

    #[test]
    fn a_name_is_found_as_json_writes_it() {
        let mut hidden = Hidden::default();
        hidden.name("Rao \"Sons\"", StandIn::Client(1));
        let line = serde_json::json!({ "name": "Rao \"Sons\"" }).to_string();
        assert_eq!(hidden.replaced(&line), "{\"name\":\"Client 1\"}");
        assert_eq!(hidden.replaced("of Rao \"Sons\""), "of Client 1");
    }

    #[test]
    fn the_address_of_every_server_is_hidden_but_this_pc_stays() {
        let hidden = hidden();
        for (text, shown) in [
            ("no answer from xts.example.com:3000", "no answer from [server]:3000"),
            ("GET https://xts.example.com:3000/interactive/user", "GET https://[server]/interactive/user"),
            ("GET http://older.example.net/x?y", "GET http://[server]/x?y"),
            ("wss://203.0.113.7:9000/feed", "wss://[server]/feed"),
            ("connect to 203.0.113.7:443: refused", "connect to [server] refused"),
            ("connect to 203.0.113.7.", "connect to [server]"),
            ("connect to “203.0.113.7”", "connect to “[server]”"),
            ("connect to [2001:db8::17]:443", "connect to [[server]]:443"),
            ("http://127.0.0.1:18080/x and 127.0.0.1:54440", "http://127.0.0.1:18080/x and 127.0.0.1:54440"),
            ("http://tauri.localhost/index.html", "http://tauri.localhost/index.html"),
            ("engine::accounts at 10:11:12.123, version 0.1.0", "engine::accounts at 10:11:12.123, version 0.1.0"),
        ] {
            assert_eq!(hidden.replaced(text), shown);
        }
    }

    #[test]
    fn a_server_with_a_number_for_an_address_is_hidden_in_full() {
        let mut hidden = Hidden::default();
        hidden.server("http://[2001:db8::17]:3000");
        hidden.server("http://[::1]:3000");
        for (text, shown) in [
            ("connect to [2001:db8::17]:3000 failed", "connect to [[server]]:3000 failed"),
            ("no answer from 2001:db8::17", "no answer from [server]"),
            ("GET http://[2001:db8::17]:3000/x", "GET http://[server]/x"),
            ("connect to [::1]:3000", "connect to [::1]:3000"),
        ] {
            assert_eq!(hidden.replaced(text), shown);
        }
        assert!(hidden.is_left_in("connect to [2001:db8::17]:3000"));
    }

    #[test]
    fn the_name_of_a_user_becomes_the_user_id() {
        let mut hidden = hidden();
        hidden.user("Asha Patel", "asha1");
        hidden.user("Asha Shah", "asha1");
        hidden.user("Ravi", "ravi");
        hidden.user("Admin", "neha");
        hidden.user("Vikram Desk", "dealtest");
        let shown = hidden.replaced("asha1: name “Asha Patel” to “ASHA SHAH”, by Ravi, admin of Admin, Vikram Desk");
        assert_eq!(shown, "asha1: name “User asha1” to “User asha1”, by Ravi, admin of Admin, Log in 1");
        assert_eq!(hidden.replaced("Ashapatel, NotAsha Patel"), "Ashapatel, NotAsha Patel", "only a whole name");
        assert!(!hidden.is_left_in(&shown), "a code as a user ID is not in the stand-in");
    }

    #[test]
    fn a_user_id_that_looks_like_a_code_does_not_stop_the_file() {
        let mut hidden = Hidden::default();
        hidden.user("Asha Patel", "a.12345");
        hidden.code("12345", StandIn::Client(3));
        let shown = hidden.replaced("Asha Patel 12345");
        assert_eq!(shown, "User a.12345 Client 3");
        assert!(!hidden.is_left_in(&shown));
    }

    fn office() -> ThisPc {
        ThisPc {
            windows_user: Some("Ravi Shah".into()),
            names: vec!["DESK-1".into(), "OFFICE".into()],
            home: Some(r"C:\Users\Ravi Shah".into()),
        }
    }

    #[test]
    fn the_windows_user_the_pc_and_the_home_folder_are_hidden() {
        let mut hidden = Hidden::default();
        hidden.this_pc(&office());
        hidden.other_pc("NAS1");
        hidden.windows_user(r"OLDPC\meena");
        for (text, shown) in [
            (r"C:\Users\Ravi Shah\AppData\Roaming\x", r"~\AppData\Roaming\x"),
            (r"C:\\Users\\Ravi Shah\\AppData", r"~\\AppData"),
            ("could not open \"C:/Users/Ravi Shah/AppData/x\"", "could not open \"~/AppData/x\""),
            (r"C:\Users\Ravi Shah2\x", r"C:\Users\[Windows user]\x"),
            (r"For the Windows user OFFICE\ravi shah", "For the Windows user [Windows user]"),
            (r"by the Windows user OLDPC\meena, on a new PC", "by the Windows user [Windows user], on a new PC"),
            (r"Meena on oldpc, desk-1", "[Windows user] on [other PC], [this PC]"),
            (
                r"\\OFFICE2\backup, \\OFFICE\x and NAS1 are away",
                r"\\[other PC]\backup, \\[this PC]\x and [other PC] are away",
            ),
        ] {
            assert_eq!(hidden.replaced(text), shown);
            assert!(!hidden.is_left_in(shown), "{shown}");
        }
        assert!(hidden.is_left_in(r"C:\Users\Ravi Shah\AppData"), "a folder that was not hidden is found");
    }

    #[test]
    fn a_windows_user_with_a_word_of_the_app_does_not_spoil_the_words_of_the_app() {
        let mut hidden = Hidden::default();
        let home = Some(r"C:\Users\Dealer".into());
        hidden.this_pc(&ThisPc { windows_user: Some("Dealer".into()), names: vec!["OFFICE".into()], home });
        assert_eq!(hidden.replaced(r"OFFICE\Dealer, C:\Users\Dealer\x"), r"[Windows user], ~\x");
        assert_eq!(hidden.replaced("the key of a dealer"), "the key of a dealer");
    }

    #[test]
    fn an_earlier_name_gets_the_number_of_the_client_whose_code_it_had() {
        let mut hidden = hidden();
        hidden.earlier(Some("Kiran R"), Some("TC0101"));
        hidden.earlier(Some("Meena"), Some("TC0199"));
        hidden.earlier(Some("Meena"), None);
        hidden.other_code("TC0101");
        hidden.other_code("TC0300");
        let shown = hidden.replaced("Kiran R, Meena, TC0199, TC0101, TC0300");
        assert_eq!(shown, "Client 3, Earlier name 1, Earlier name 1, Client 3, Other code 1");
    }

    #[test]
    fn an_earlier_name_that_is_a_word_of_the_app_does_not_spoil_the_words_of_the_app() {
        let mut hidden = Hidden::default();
        hidden.earlier(Some("Dealer"), None);
        hidden.earlier(Some("Meena"), None);
        assert_eq!(hidden.replaced("Meena has the key of a dealer"), "Earlier name 1 has the key of a dealer");
    }

    #[test]
    fn a_key_is_found_in_the_finished_file_also_as_json_writes_it() {
        let hidden = hidden();
        assert!(hidden.is_left_in("key s3cr\"et-key"));
        assert!(hidden.is_left_in(&serde_json::json!({ "said": "s3cr\"et-key" }).to_string()));
        assert!(!hidden.is_left_in("key s3cr"));
    }

    #[test]
    fn a_code_that_was_not_replaced_is_found_in_the_finished_file() {
        let hidden = hidden();
        assert!(hidden.is_left_in("of tc0101"));
        assert!(hidden.is_left_in("xts.example.com"));
        assert!(!hidden.is_left_in(&hidden.replaced("Kiran Rao TC0101 A12 DEALTEST xts.example.com")));
    }

    #[test]
    fn a_code_that_looks_like_a_stand_in_does_not_stop_the_file() {
        let mut hidden = Hidden::default();
        hidden.code("12", StandIn::Client(12));
        hidden.code("Client 7", StandIn::Client(8));
        let shown = hidden.replaced("12 and client 7");
        assert_eq!(shown, "Client 12 and Client 8");
        assert!(!hidden.is_left_in(&shown));
    }

    #[test]
    fn nothing_shows_what_is_hidden() {
        let shown = format!("{:?}", hidden());
        assert!(!shown.contains("TC0101") && !shown.contains("s3cr"), "{shown}");
    }
}
