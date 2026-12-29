//! Office PCs (brief of part 10; the rule numbers in this module are its numbers): their names, which addresses are of
//! the office network, and the connection code with which a PC gets in once.

use std::fmt;
use std::net::Ipv4Addr;
use std::time::Duration;

/// Rule 2: where the main PC listens unless an admin chose another port.
pub const USUAL_PORT: u16 = 47810;
/// Rule 9.
pub const CODE_TIME: Duration = Duration::from_secs(10 * 60);
/// Rule 9: a code is void after so many wrong tries.
pub const CODE_TRIES: u32 = 5;
/// Rule 33.
pub const PCS_MOST: usize = 20;
/// Rule 18: how long a PC may be gone before its person is logged out.
pub const AWAY_TIME: Duration = Duration::from_secs(10 * 60);

const NAME_MOST: usize = 40;
/// The longest name of a PC in a network.
const HOST_MOST: usize = 253;

/// Rule 13: the name of an office PC, tidied up.
pub fn check_pc_name(typed: &str) -> Result<String, &'static str> {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(2..=NAME_MOST).contains(&name.chars().count()) || name.chars().any(char::is_control) {
        return Err("Type a name of 2 to 40 characters, such as Dealing desk 2.");
    }
    if ["main pc", "the main pc"].contains(&name.to_lowercase().as_str()) {
        return Err("The main PC is this one. Give the other PC another name.");
    }
    Ok(name)
}

/// Rule 2.
pub fn check_port(typed: &str) -> Result<u16, &'static str> {
    typed.trim().parse().ok().filter(|port| *port >= 1024).ok_or("Type a number from 1024 to 65535.")
}

/// Rule 3: whether an address is of the office network or of this PC itself.
pub fn is_office_address(address: Ipv4Addr) -> bool {
    address.is_private() || address.is_link_local() || address.is_loopback()
}

/// Where an office PC finds the main PC: its name in the network or its IPv4 address, and the port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainPcAddress {
    pub host: String,
    pub port: u16,
}

impl MainPcAddress {
    /// As typed: "MAIN-PC", "192.168.1.10" or, with another port than the usual one, "192.168.1.10:47811".
    pub fn parse(typed: &str) -> Result<Self, &'static str> {
        const WRONG: &str = "Type the name or the address of the main PC, such as MAIN-PC or 192.168.1.10.";
        let typed = typed.trim();
        let (host, port) = match typed.split_once(':') {
            Some((host, port)) => (host, check_port(port).map_err(|_| WRONG)?),
            None => (typed, USUAL_PORT),
        };
        let is_letter = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
        if host.is_empty() || host.len() > HOST_MOST || !host.chars().all(is_letter) {
            return Err(WRONG);
        }
        // Only digits and dots: an address, never a name.
        if host.chars().all(|c| c.is_ascii_digit() || c == '.') {
            let address: Ipv4Addr = host.parse().map_err(|_| WRONG)?;
            if !is_office_address(address) {
                return Err(
                    "This is not an address of an office network. Settings on the main PC shows the right one.",
                );
            }
        }
        Ok(Self { host: host.to_owned(), port })
    }
}

impl fmt::Display for MainPcAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.host)?;
        if self.port == USUAL_PORT { Ok(()) } else { write!(f, ":{}", self.port) }
    }
}

/// The start of the fingerprint of the main PC's certificate, as far as it is in a code: 80 bits, so nobody can make
/// another certificate that starts the same way.
pub type FingerprintStart = [u8; 10];
/// What only the code holds: 40 bits, enough for 5 tries within 10 minutes.
pub type CodeSecret = [u8; 5];

/// Rules 9 and 10: what an admin reads on the main PC and somebody types on the new office PC. The first part proves the
/// main PC to the office PC, the second lets the office PC in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ConnectionCode {
    pub main_pc: FingerprintStart,
    pub secret: CodeSecret,
}

/// Digits and capital letters that nobody mixes up: no I, L, O and U.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LETTERS: usize = 24;
const GROUP: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("This is not a connection code. It has 6 groups of 4 letters and digits.")]
pub struct NotACode;

impl ConnectionCode {
    /// As typed: small letters, spaces and hyphens do not matter, and neither does an O for a zero.
    pub fn parse(typed: &str) -> Result<Self, NotACode> {
        let mut value: u128 = 0;
        let mut letters = 0;
        for letter in typed.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            let letter = match letter.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            let digit = LETTERS.iter().position(|known| char::from(*known) == letter).ok_or(NotACode)?;
            letters += 1;
            if letters > CODE_LETTERS {
                return Err(NotACode);
            }
            value = (value << 5) | digit as u128;
        }
        if letters != CODE_LETTERS {
            return Err(NotACode);
        }
        // 24 letters of 5 bits are the 15 bytes behind the first one.
        let bytes = value.to_be_bytes();
        let (mut main_pc, mut secret) = ([0; 10], [0; 5]);
        main_pc.copy_from_slice(&bytes[1..11]);
        secret.copy_from_slice(&bytes[11..]);
        Ok(Self { main_pc, secret })
    }
}

impl fmt::Display for ConnectionCode {
    /// Such as "7K2M-9QRT-…", 6 groups of 4.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = [0; 16];
        bytes[1..11].copy_from_slice(&self.main_pc);
        bytes[11..].copy_from_slice(&self.secret);
        let value = u128::from_be_bytes(bytes);
        for place in 0..CODE_LETTERS {
            if place > 0 && place % GROUP == 0 {
                f.write_str("-")?;
            }
            let digit = (value >> (5 * (CODE_LETTERS - 1 - place))) & 31;
            write!(f, "{}", char::from(LETTERS[digit as usize]))?;
        }
        Ok(())
    }
}

impl fmt::Debug for ConnectionCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ConnectionCode([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn rule_13_the_name_of_a_pc() {
        assert_eq!(check_pc_name("  Dealing  desk 2 "), Ok("Dealing desk 2".to_owned()));
        assert_eq!(check_pc_name("PC"), Ok("PC".to_owned()));
        assert!(check_pc_name("A").is_err() && check_pc_name(&"x".repeat(41)).is_err() && check_pc_name("").is_err());
        assert!(check_pc_name("Main PC").is_err() && check_pc_name("the main pc").is_err());
    }

    #[test]
    fn rule_2_the_port() {
        assert_eq!(check_port(" 47810 "), Ok(USUAL_PORT));
        assert_eq!(check_port("1024"), Ok(1024));
        assert_eq!(check_port("65535"), Ok(65535));
        for wrong in ["1023", "65536", "", "https", "-1"] {
            assert!(check_port(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn rule_28_the_address_of_the_main_pc() {
        let at = |host: &str, port| Ok(MainPcAddress { host: host.into(), port });
        assert_eq!(MainPcAddress::parse(" MAIN-PC "), at("MAIN-PC", USUAL_PORT));
        assert_eq!(MainPcAddress::parse("192.168.1.10:47811"), at("192.168.1.10", 47811));
        assert_eq!(MainPcAddress::parse("pc_1.office.local"), at("pc_1.office.local", USUAL_PORT));
        for wrong in
            ["", ":47810", "main pc", "https://main-pc", "main-pc/x", "a@b", "192.168.1", "pc:80", "8.8.8.8", "::1"]
        {
            assert!(MainPcAddress::parse(wrong).is_err(), "{wrong}");
        }
        for typed in ["MAIN-PC", "10.0.0.7:47811"] {
            assert_eq!(MainPcAddress::parse(typed).unwrap().to_string(), typed);
        }
    }

    #[test]
    fn rule_3_only_addresses_of_the_office_network() {
        let inside = ["10.0.0.7", "172.16.0.1", "172.31.255.254", "192.168.1.20", "169.254.3.4", "127.0.0.1"];
        let outside =
            ["8.8.8.8", "172.15.0.1", "172.32.0.1", "192.169.0.1", "100.64.0.1", "0.0.0.0", "255.255.255.255"];
        for address in inside {
            assert!(is_office_address(address.parse().unwrap()), "{address}");
        }
        for address in outside {
            assert!(!is_office_address(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn a_code_is_read_however_it_is_typed() {
        let code = ConnectionCode { main_pc: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9], secret: [250, 251, 252, 253, 254] };
        let words = code.to_string();
        assert_eq!((words.len(), words.split('-').count()), (29, 6));
        assert_eq!(ConnectionCode::parse(&words), Ok(code));
        assert_eq!(ConnectionCode::parse(&words.to_lowercase().replace('-', " ")), Ok(code));
        assert_eq!(ConnectionCode::parse(&words.replace('0', "o").replace('1', "l")), Ok(code));
        for wrong in ["", "7K2M", &words[1..], &format!("{words}7"), &words.replace(&words[..1], "U")] {
            assert_eq!(ConnectionCode::parse(wrong), Err(NotACode), "{wrong}");
        }
        assert_eq!(format!("{code:?}"), "ConnectionCode([redacted])");
    }

    proptest! {
        #[test]
        fn every_code_reads_back(main_pc: [u8; 10], secret: [u8; 5]) {
            let code = ConnectionCode { main_pc, secret };
            prop_assert_eq!(ConnectionCode::parse(&code.to_string()), Ok(code));
        }

        #[test]
        fn anything_typed_is_answered(typed: String) {
            let _ = ConnectionCode::parse(&typed);
        }
    }
}
