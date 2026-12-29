//! Why a broker refused an order, in plain words with what to do next (rule 15 of part 6). Brokers and exchanges write
//! their reasons in their own ways, so this looks for the words that they share. The broker's own text is always shown
//! beside it, because a guess here can be wrong.

/// What a refusal means for the person at the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub words: &'static str,
    pub to_do: &'static str,
}

const MARGIN: Refusal =
    Refusal { words: "Not enough funds or margin", to_do: "Add funds, or make the client's size smaller on Accounts." };
const PRICE: Refusal = Refusal {
    words: "The price is outside the range that the exchange takes",
    to_do: "Look at the price of the contract. Orders go out again when the price is back inside the range.",
};
const LARGE: Refusal = Refusal {
    words: "The quantity is too large for one order",
    to_do: "Set a smaller largest order for the client on Accounts, or ask the broker for its limit.",
};
const LOTS: Refusal = Refusal {
    words: "The quantity is not a whole number of lots for the broker",
    to_do: "Stop LIVE and ask the broker whether orders count lots or units.",
};
const NOT_ALLOWED: Refusal = Refusal {
    words: "The account may not trade this",
    to_do: "Ask the broker to switch the segment or the contract on for this account, or switch it off on Accounts.",
};
const CLOSED: Refusal =
    Refusal { words: "The market is closed", to_do: "Nothing. Correct the client when the market is open again." };
const ONLY_CLOSING: Refusal = Refusal {
    words: "The broker lets this account only close positions",
    to_do: "Ask the broker why. Until then the client gets no new positions.",
};
const ADDRESS: Refusal = Refusal {
    words: "The broker does not take orders from this internet address",
    to_do: "Ask the broker to register the internet address of the main PC.",
};
const OTHER: Refusal =
    Refusal { words: "The broker refused it", to_do: "Read the broker's own words, and ask the broker if in doubt." };

/// Looked for in this order: the first group with a match says what it is.
const KNOWN: [(&[&str], Refusal); 8] = [
    (&["static ip", "ip address", "whitelist", "unregistered ip", "ip not"], ADDRESS),
    (
        &["square off only", "squareoff only", "only square", "square-off only", "exit only", "reduce only"],
        ONLY_CLOSING,
    ),
    (
        &["market closed", "market is closed", "market not open", "outside market", "after market", "session closed"],
        CLOSED,
    ),
    (&["freeze", "max order", "maximum order", "maximum quantity", "max quantity", "single order"], LARGE),
    (&["multiple of", "lot size", "regular lot", "lotsize"], LOTS),
    (&["margin", "insufficient", "funds", "shortfall", "exposure", "limit exceed", "cash available"], MARGIN),
    (&["circuit", "price range", "dpr", "lpp", "price band", "price out", "tick", "price is out"], PRICE),
    (
        &["not allowed", "not permitted", "blocked", "ban", "disabled", "not enabled", "not authori", "restricted"],
        NOT_ALLOWED,
    ),
];

/// Reads the broker's reason.
pub fn read(reason: &str) -> Refusal {
    let reason = reason.to_lowercase();
    let is_there = |known: &str| match known.len() {
        // Short words count only on their own: "ban" is not in "bank".
        0..=4 => reason.split(|letter: char| !letter.is_alphanumeric()).any(|word| word == known),
        _ => reason.contains(known),
    };
    KNOWN.iter().find(|(words, _)| words.iter().any(|known| is_there(known))).map_or(OTHER, |(_, refusal)| *refusal)
}

/// What a client's orders do after a refusal, chosen on the Settings page (rule 14). Exits always go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AfterRefusal {
    #[default]
    GoOn,
    /// The client gets no new positions until a person allows it again.
    StopClient,
    /// Nobody gets new positions until a person allows it again.
    StopAll,
}

impl AfterRefusal {
    pub const ALL: [Self; 3] = [Self::GoOn, Self::StopClient, Self::StopAll];

    pub const fn code(self) -> &'static str {
        match self {
            Self::GoOn => "go_on",
            Self::StopClient => "stop_client",
            Self::StopAll => "stop_all",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|one| one.code() == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_15_reads_what_brokers_and_exchanges_write() {
        for (reason, refusal) in [
            ("RMS:Margin Exceeds, Required:125000.00, Available:5000.00 for entity account", MARGIN),
            ("RMS: Insufficient Funds", MARGIN),
            ("17070 : The Price is out of the LPP range", PRICE),
            ("Order price is out of circuit limit", PRICE),
            ("RMS:Rule: Check freeze quantity", LARGE),
            ("Quantity is not in multiple of lot size", LOTS),
            ("16387: Security is not allowed to trade in this market", NOT_ALLOWED),
            ("Contract is under ban", NOT_ALLOWED),
            ("Market is closed", CLOSED),
            ("RMS:Blocked, square off only allowed", ONLY_CLOSING),
            ("Orders are not taken from an unregistered IP address", ADDRESS),
            ("Some new reason", OTHER),
            ("The bank did not answer", OTHER),
            ("", OTHER),
        ] {
            assert_eq!(read(reason), refusal, "{reason}");
        }
    }

    #[test]
    fn the_codes_of_the_choices_are_read_back() {
        for one in AfterRefusal::ALL {
            assert_eq!(AfterRefusal::parse(one.code()), Some(one));
        }
        assert_eq!(AfterRefusal::parse("other"), None);
    }
}
