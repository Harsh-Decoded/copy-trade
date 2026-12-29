//! What an office PC is told as it happens: the frame of the window (who is logged in, the database, TEST or LIVE,
//! whether mirroring runs) and which pages to read again, one JSON line each.

use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use super::wire::{Line, Now};
use super::{Known, Office};
use crate::Engine;
use crate::access::SessionId;
use crate::events::EngineEvent;
use crate::users::Me;

/// Lines that wait for a slow network. When they are full the feed waits, and then sends what is new at that time.
const LINES: usize = 64;

/// Starts to tell `pc` what happens; the lines come out of the receiver until it is dropped, or until the PC is out or
/// opens another one.
pub(super) async fn open(
    office: Office,
    engine: Engine,
    pc: Known,
    address: std::net::Ipv4Addr,
    session: Option<SessionId>,
) -> mpsc::Receiver<Line> {
    let (lines, receiver) = mpsc::channel(LINES);
    let (id, stopped) = office.stream_opened(&pc, address).await;
    tokio::spawn(async move {
        let feed = Feed { office: office.clone(), engine, pc: pc.clone(), lines, told: None };
        tokio::select! {
            () = feed.run(session) => {}
            _ = stopped => {}
        }
        office.stream_closed(&pc, id).await;
    });
    receiver
}

struct Feed {
    office: Office,
    engine: Engine,
    pc: Known,
    lines: mpsc::Sender<Line>,
    /// What the office PC knows.
    told: Option<Now>,
}

/// The office PC does not listen any more.
struct Gone;

impl Feed {
    async fn run(mut self, session: Option<SessionId>) {
        // Before the first line, so nothing that happens meanwhile is missed.
        let mut events = self.engine.subscribe();
        let mut told = self.tell_first(session).await;
        while told.is_ok() {
            let event = tokio::select! {
                () = self.lines.closed() => return,
                event = events.recv() => event,
            };
            told = match event {
                Ok(event) => self.tell(event).await,
                Err(RecvError::Lagged(_)) => self.tell_everything().await,
                Err(RecvError::Closed) => return,
            };
        }
    }

    /// Who is logged in at that PC right now.
    fn session(&self) -> Option<SessionId> {
        self.office.commands().access.sessions_at(self.pc.id).first().copied()
    }

    async fn send(&self, line: Line) -> Result<(), Gone> {
        self.lines.send(line).await.map_err(|_| Gone)
    }

    /// The first line answers for the session that the office PC still has.
    async fn tell_first(&mut self, session: Option<SessionId>) -> Result<(), Gone> {
        let me = match session {
            Some(session) => self.engine.users().me(session).await.map_err(|problem| problem.status == 401),
            None => Err(true),
        };
        // A database that does not answer ends no session.
        let has_ended = me == Err(true);
        self.tell_me(me.ok(), has_ended).await
    }

    async fn tell_now(&mut self) -> Result<(), Gone> {
        let me = match self.session() {
            // When the database does not answer, what is shown there stays.
            Some(session) => self.engine.users().me(session).await.map_or_else(
                |problem| self.told.as_ref().and_then(|now| now.me.clone()).filter(|_| problem.status != 401),
                Some,
            ),
            None => None,
        };
        self.tell_me(me, false).await
    }

    async fn tell_me(&mut self, me: Option<Me>, has_ended: bool) -> Result<(), Gone> {
        let door = self.engine.mirroring().door().await;
        let now = Now { me, health: self.engine.health(), mode: door.mode, run: door.run };
        if self.told.as_ref() != Some(&now) {
            self.told = Some(now.clone());
            self.send(Line::Now { now: Box::new(now), has_ended }).await?;
        }
        Ok(())
    }

    async fn tell(&mut self, event: EngineEvent) -> Result<(), Gone> {
        match &event {
            EngineEvent::SessionEnded { at, reason, .. } => {
                // Another person can have logged in there meanwhile.
                if *at == Some(self.pc.id) && self.session().is_none() {
                    self.send(Line::LoggedOut { reason: *reason }).await?;
                }
                return Ok(());
            }
            EngineEvent::Alert { words, shows_message, plays_sound } => {
                if self.session().is_none() {
                    return Ok(());
                }
                let (words, shows_message, plays_sound) = (words.clone(), *shows_message, *plays_sound);
                self.send(Line::Alert { words, shows_message, plays_sound }).await?;
            }
            EngineEvent::UsersChanged | EngineEvent::MirroringChanged | EngineEvent::Health { .. } => {
                self.tell_now().await?;
            }
            _ => {}
        }
        self.pass_on(&event).await
    }

    async fn tell_everything(&mut self) -> Result<(), Gone> {
        self.tell_now().await?;
        for event in EngineEvent::EVERY_CHANGE {
            self.pass_on(&event).await?;
        }
        Ok(())
    }

    /// For the page: the same words as the page of the main PC gets.
    async fn pass_on(&self, event: &EngineEvent) -> Result<(), Gone> {
        match serde_json::to_value(event) {
            Ok(event) => self.send(Line::Event { event }).await,
            Err(e) => {
                tracing::error!(event = "office.event_lost", error = %e, "An event could not be written for an office PC");
                Ok(())
            }
        }
    }
}
