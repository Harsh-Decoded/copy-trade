//! The one gate in front of every command (brief of part 1, "Rights"): who is logged in, and whether the right allows
//! it. The window holds no right of its own; it asks here. Sessions live in memory only, so a restart logs everyone
//! out (rule 7). Part 10 reaches the same sessions and the same gate from other PCs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::rights::{AccessRight, Permission};
use domain::users::{IDLE_TIME, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::actions::MAIN_PC;
use crate::clock::Clock;
use crate::events::{EngineEvent, EventBus};
use crate::problem::Problem;

/// Names one logged-in session. Whoever holds it acts as that person, so it is never logged or shown.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(Uuid);

impl SessionId {
    /// Only for the encrypted connection to the office PC that opened it (part 10).
    pub(crate) fn as_text(self) -> String {
        self.0.simple().to_string()
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        Uuid::try_parse(text).ok().map(Self)
    }
}

impl std::fmt::Debug for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionId([redacted])")
    }
}

/// The PC a person sits at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pc {
    /// The one where the app mirrors.
    Main,
    /// One that an admin let in (brief of part 10).
    Office { pc_id: i64, name: String },
}

impl Pc {
    /// As in the PC column of the records.
    pub fn name(&self) -> &str {
        match self {
            Pc::Main => MAIN_PC,
            Pc::Office { name, .. } => name,
        }
    }

    /// In a sentence of the records: "On the main PC", "On Dealing desk 2".
    pub(crate) fn on(&self) -> String {
        match self {
            Pc::Main => format!("On the {MAIN_PC}"),
            Pc::Office { name, .. } => format!("On {name}"),
        }
    }

    pub(crate) fn office_pc(&self) -> Option<i64> {
        match self {
            Pc::Main => None,
            Pc::Office { pc_id, .. } => Some(*pc_id),
        }
    }
}

/// The person behind a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub user_id: UserId,
    pub name: String,
    pub right: AccessRight,
    /// The password came from an admin: nothing but choosing an own one (or logging out) is allowed.
    pub must_change: bool,
    /// Every action of the session is saved with it (part 10, rules 15 and 16).
    pub pc: Pc,
}

/// Why a session ended without the person pressing Log out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    /// 12 hours without use.
    Idle,
    /// An admin gave a new right or password, switched the user off, deleted it or pressed Log out now.
    ByAdmin,
    /// The person changed the own password somewhere else.
    PasswordChanged,
    /// The office PC was not heard for 10 minutes (part 10, rule 18).
    Away,
    /// The office PC was removed, or office PCs are not let in any more (part 10, rules 1 and 12).
    PcOut,
}

#[derive(Debug)]
struct Session {
    person: Person,
    last_use: Duration,
}

/// The logged-in sessions. Cheap to clone; clones share them.
#[derive(Debug, Clone)]
pub struct Access {
    sessions: Arc<Mutex<HashMap<SessionId, Session>>>,
    clock: Arc<dyn Clock>,
    bus: EventBus,
}

impl Access {
    pub fn new(clock: Arc<dyn Clock>, bus: EventBus) -> Self {
        Self { sessions: Arc::default(), clock, bus }
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<SessionId, Session>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn open(&self, person: Person) -> SessionId {
        let id = SessionId(Uuid::new_v4());
        self.sessions().insert(id, Session { person, last_use: self.clock.running_for() });
        id
    }

    /// The person of a session that has not ended.
    pub fn person(&self, session: SessionId) -> Result<Person, Problem> {
        self.end_idle();
        self.sessions()
            .get(&session)
            .map(|open| open.person.clone())
            .ok_or_else(|| Problem::new(401, "session.ended", "You are logged out. Log in again.", Uuid::new_v4()))
    }

    /// The person, when the right allows `permission`.
    pub fn allow(&self, session: SessionId, permission: Permission) -> Result<Person, Problem> {
        let person = self.person(session)?;
        if person.must_change && permission != Permission::OwnAccount {
            return Err(Problem::new(403, "session.must_change", "Choose an own password first.", Uuid::new_v4()));
        }
        if !person.right.allows(permission) {
            let words = format!("Your right “{}” does not allow this. Ask an admin.", person.right.words());
            return Err(Problem::new(403, "access.not_allowed", words, Uuid::new_v4()));
        }
        Ok(person)
    }

    /// The person used the app, so the 12 hours start again.
    pub fn used(&self, session: SessionId) {
        self.end_idle();
        if let Some(open) = self.sessions().get_mut(&session) {
            open.last_use = self.clock.running_for();
        }
    }

    pub(crate) fn change(&self, session: SessionId, change: impl FnOnce(&mut Person)) {
        if let Some(open) = self.sessions().get_mut(&session) {
            change(&mut open.person);
        }
    }

    /// A new name shows at once and logs nobody out.
    pub(crate) fn rename(&self, user_id: &UserId, name: &str) {
        for open in self.sessions().values_mut().filter(|open| open.person.user_id == *user_id) {
            name.clone_into(&mut open.person.name);
        }
    }

    /// Log out, pressed by the person.
    pub(crate) fn close(&self, session: SessionId) -> Option<Person> {
        self.sessions().remove(&session).map(|open| open.person)
    }

    /// Ends every session of a user but `keep`, and tells the windows. Returns how many ended.
    pub(crate) fn end_all(&self, user_id: &UserId, keep: Option<SessionId>, reason: EndReason) -> usize {
        self.end_where(reason, |id, open| open.person.user_id == *user_id && Some(id) != keep)
    }

    /// Ends the session of an office PC. Returns whether there was one.
    pub(crate) fn end_at(&self, pc_id: i64, reason: EndReason) -> bool {
        self.end_where(reason, |_, open| open.person.pc.office_pc() == Some(pc_id)) > 0
    }

    /// The sessions of an office PC: one, except for the moment in which another person logs in there.
    pub(crate) fn sessions_at(&self, pc_id: i64) -> Vec<SessionId> {
        let sessions = self.sessions();
        let at = sessions.iter().filter(|(_, open)| open.person.pc.office_pc() == Some(pc_id));
        at.map(|(id, _)| *id).collect()
    }

    /// The user IDs that are logged in at office PCs, by PC.
    pub(crate) fn at_office_pcs(&self) -> HashMap<i64, UserId> {
        let sessions = self.sessions();
        let at = sessions.values().filter_map(|open| Some((open.person.pc.office_pc()?, open.person.user_id.clone())));
        at.collect()
    }

    /// Rule 7: ends the sessions that were not used for 12 hours.
    pub fn end_idle(&self) -> usize {
        let now = self.clock.running_for();
        let idle = Duration::try_from(IDLE_TIME).unwrap_or(Duration::MAX);
        self.end_where(EndReason::Idle, |_, open| now.saturating_sub(open.last_use) >= idle)
    }

    fn end_where(&self, reason: EndReason, ends: impl Fn(SessionId, &Session) -> bool) -> usize {
        let ended: Vec<(SessionId, Person)> =
            self.sessions().extract_if(|id, open| ends(*id, open)).map(|(id, open)| (id, open.person)).collect();
        for (session, person) in &ended {
            tracing::info!(event = "session.ended", user = %person.user_id, reason = ?reason, "Session ended");
            let at = person.pc.office_pc();
            self.bus.publish(EngineEvent::SessionEnded { session: *session, at, reason });
        }
        ended.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;

    fn access() -> (Access, Arc<ManualClock>, EventBus) {
        let clock = Arc::new(ManualClock::new("2026-12-28T05:00:00Z".parse().unwrap()));
        let bus = EventBus::new();
        (Access::new(clock.clone(), bus.clone()), clock, bus)
    }

    fn person(right: AccessRight) -> Person {
        Person { user_id: UserId::parse("asha").unwrap(), name: "Asha".into(), right, must_change: false, pc: Pc::Main }
    }

    #[test]
    fn the_gate_follows_the_rights_table() {
        let (access, _, _) = access();
        for right in AccessRight::ALL {
            let session = access.open(person(right));
            for permission in Permission::ALL {
                let answer = access.allow(session, permission);
                assert_eq!(answer.is_ok(), right.allows(permission), "{right:?} {permission:?}");
                if let Err(problem) = answer {
                    assert_eq!((problem.status, problem.code.as_str()), (403, "access.not_allowed"));
                }
            }
        }
    }

    #[test]
    fn a_first_password_opens_only_the_own_account() {
        let (access, _, _) = access();
        let session = access.open(Person { must_change: true, ..person(AccessRight::Everything) });
        assert!(access.allow(session, Permission::OwnAccount).is_ok());
        assert_eq!(access.allow(session, Permission::SeePages).unwrap_err().code, "session.must_change");
        assert_eq!(access.allow(session, Permission::ManageUsers).unwrap_err().code, "session.must_change");
    }

    #[test]
    fn rule_7_a_session_ends_after_12_hours_without_use_whatever_the_pc_clock_says() {
        let (access, clock, bus) = access();
        let mut events = bus.subscribe();
        let session = access.open(person(AccessRight::OnlyLook));
        clock.advance(Duration::from_hours(11));
        access.used(session);
        clock.advance(Duration::from_hours(12) - Duration::from_secs(1));
        clock.set_time_of_day("2030-01-01T00:00:00Z".parse().unwrap());
        assert!(access.person(session).is_ok(), "a PC clock set forward ends nothing");
        clock.advance(Duration::from_secs(1));
        assert_eq!(access.person(session).unwrap_err().code, "session.ended");
        access.used(session);
        assert!(access.person(session).is_err(), "use does not bring it back");
        assert_eq!(
            events.try_recv().unwrap(),
            EngineEvent::SessionEnded { session, at: None, reason: EndReason::Idle }
        );
    }

    #[test]
    fn ending_a_users_sessions_can_keep_the_one_in_use() {
        let (access, _, _) = access();
        let (here, there) = (access.open(person(AccessRight::OnlyLook)), access.open(person(AccessRight::OnlyLook)));
        let asha = UserId::parse("asha").unwrap();
        assert_eq!(access.end_all(&asha, Some(here), EndReason::PasswordChanged), 1);
        assert!(access.person(here).is_ok() && access.person(there).is_err());
        assert!(!format!("{here:?}").contains(&here.0.to_string()), "debug output never shows a session");
    }
}
