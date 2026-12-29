//! What is known of the way to the broker: the log in the account is read through, and whether its list is answered
//! (rules 15 and 16).

use domain::master_account::is_silent;
use jiff::Timestamp;

use crate::accounts::Out;
use crate::accounts::for_master::{ForMaster, Session};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::master) struct Link {
    /// The name of the log in.
    pub log_in: String,
    pub is_open: bool,
    /// Why the log in stays out until a person logs it in.
    pub out: Option<Out>,
    /// When the last read was due. It is sent when the turn of this account comes.
    pub asked_at: Option<Timestamp>,
    pub answered_at: Option<Timestamp>,
    /// The first request after the last answer.
    waits_since: Option<Timestamp>,
    /// What went wrong with the last request.
    problem: Option<String>,
    /// Since when the record says that the broker does not answer.
    lost_since: Option<Timestamp>,
    /// What the page was told last.
    told: Option<Seen>,
}

/// A change that goes to the record of actions, once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::master) enum Turned {
    Lost { since: Timestamp, problem: String },
    Back { since: Timestamp },
}

/// What a person sees of it. The page is told only when this changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    is_open: bool,
    out: Option<Out>,
    is_silent: bool,
    has_answered: bool,
}

impl Link {
    pub fn look(&mut self, found: &ForMaster, is_wanted: bool, now: Timestamp) {
        self.log_in.clone_from(&found.name);
        self.is_open = matches!(found.session, Session::Open(_));
        self.out = None;
        match &found.session {
            Session::Open(_) => {}
            // The app logs in by itself, so this lasts a moment only or something is wrong.
            Session::NotOpen(trouble) => {
                self.waits_since.get_or_insert(now);
                let words = trouble.as_ref().map_or("The log in is not open.", |trouble| &trouble.words);
                self.problem = Some(words.to_owned());
            }
            // Nothing is asked then, so nothing is missed: the log in says itself what is wrong.
            Session::Out(out) => {
                self.out = Some(out.clone());
                self.waits_since = None;
            }
        }
        // What was wrong at night is no silence of the day.
        if !is_wanted {
            self.waits_since = None;
        }
    }

    /// Another account or log in: nothing was asked yet.
    pub fn starts_again(&mut self) {
        let lost_since = self.lost_since;
        *self = Self { lost_since, ..Self::default() };
    }

    /// A read is due and waits for its turn.
    pub fn asks(&mut self, now: Timestamp) {
        self.asked_at = Some(now);
    }

    /// The request goes out now. One of the night can still wait for its answer when the PC wakes up in the morning.
    pub fn asked(&mut self, is_wanted: bool, now: Timestamp) {
        if is_wanted {
            self.waits_since.get_or_insert(now);
        }
    }

    pub fn answered(&mut self, now: Timestamp) {
        self.answered_at = Some(now);
        self.waits_since = None;
        self.problem = None;
    }

    /// It has answered, but the list is somewhere else. Only where that comes again after a refusal is it no answer.
    pub fn answered_without_a_list(&mut self) {
        if self.problem.is_none() {
            self.waits_since = None;
        }
    }

    pub fn not_answered(&mut self, words: String) {
        self.problem = Some(words);
    }

    /// Since when the broker has been silent for too long, and why. Only when its list is wanted: at night brokers work
    /// on their servers.
    pub fn silent(&self, is_wanted: bool, now: Timestamp) -> Option<(Timestamp, String)> {
        if !is_wanted || !is_silent(self.waits_since, now) {
            return None;
        }
        let since = self.waits_since?;
        let problem = self.problem.clone().unwrap_or_else(|| "The server has not answered yet.".to_owned());
        Some((since, problem))
    }

    /// Whether the page must be told, and what the record must say.
    pub fn turned(&mut self, is_wanted: bool, now: Timestamp) -> (bool, Option<Turned>) {
        let silent = self.silent(is_wanted, now);
        let seen = Seen {
            is_open: self.is_open,
            out: self.out.clone(),
            is_silent: silent.is_some(),
            has_answered: self.answered_at.is_some(),
        };
        let is_news = self.told.as_ref() != Some(&seen);
        self.told = Some(seen);
        let turned = match (silent, self.lost_since) {
            (Some((since, problem)), None) => {
                self.lost_since = Some(since);
                Some(Turned::Lost { since, problem })
            }
            // Not after a log out or at the end of the day, only when it has answered.
            (None, Some(since)) if self.answered_at.is_some_and(|answered| answered > since) => {
                self.lost_since = None;
                Some(Turned::Back { since })
            }
            _ => None,
        };
        (is_news, turned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Trouble;

    #[test]
    fn rule_15_the_wait_for_the_turn_among_the_accounts_of_a_log_in_is_no_silence() {
        let mut link = Link::default();
        link.asks(at(0));
        assert_eq!(link.silent(true, at(9)), None, "nine others are read first");
        link.asked(true, at(9));
        assert_eq!(link.silent(true, at(13)), None);
        assert_eq!(link.silent(true, at(14)).map(|(since, _)| since), Some(at(9)));
        link.asks(at(15));
        link.asked(true, at(16));
        assert_eq!(link.silent(true, at(16)).map(|(since, _)| since), Some(at(9)), "it is still the same silence");
        link.answered(at(17));
        assert_eq!(link.silent(true, at(30)), None);
    }

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_798_430_000 + second).unwrap()
    }

    fn found(session: Session) -> ForMaster {
        ForMaster { name: "Office dealer".into(), session }
    }

    #[test]
    fn rule_15_a_log_in_that_stays_closed_while_the_list_is_wanted_is_a_silence() {
        let mut link = Link::default();
        link.look(&found(Session::NotOpen(None)), true, at(0));
        assert_eq!(link.turned(true, at(4)).1, None, "the app logs in by itself");
        link.look(&found(Session::NotOpen(None)), true, at(5));
        let problem = "The log in is not open.".to_owned();
        assert_eq!(link.turned(true, at(5)).1, Some(Turned::Lost { since: at(0), problem }));
    }

    #[test]
    fn rule_15_trouble_of_the_night_is_no_silence_of_the_morning() {
        let trouble = Trouble { since: at(-9000), words: "Nothing answers at this address.".into() };
        let mut link = Link::default();
        link.look(&found(Session::NotOpen(Some(trouble.clone()))), false, at(-9001));
        link.asked(false, at(-9000));
        assert_eq!(link.silent(true, at(0)), None, "the PC slept meanwhile");
        link.look(&found(Session::NotOpen(Some(trouble))), true, at(0));
        assert_eq!(link.silent(true, at(4)), None);
        assert_eq!(link.silent(true, at(5)), Some((at(0), "Nothing answers at this address.".to_owned())));
    }

    #[test]
    fn rule_15_a_list_that_the_broker_keeps_at_another_path_is_no_silence_but_one_it_gives_nowhere_is() {
        let mut link = Link::default();
        link.asked(true, at(0));
        link.answered_without_a_list();
        assert_eq!(link.silent(true, at(6)), None, "the next request can wait for its turn");
        link.asked(true, at(7));
        link.not_answered("not available".into());
        link.asked(true, at(8));
        link.answered_without_a_list();
        assert_eq!(link.silent(true, at(12)).map(|(since, _)| since), Some(at(7)));
    }
}
