//! What the engine tells the window as it happens. Events carry no names, values or records: a window that is not
//! logged in hears them too, so each one only says what to read again, through the commands that check the right.

use serde::Serialize;
use tokio::sync::broadcast;

use crate::access::{EndReason, SessionId};
use crate::health::Health;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EngineEvent {
    /// The database stopped answering or answers again.
    Health { health: Health },
    /// An action was saved.
    ActionsChanged,
    /// A user was added or changed.
    UsersChanged,
    /// Trades of the master were read, or the state of its files changed.
    MasterChanged,
    /// A log in or a client changed, or funds were read.
    AccountsChanged,
    /// The price connection or the contract list changed.
    MarketDataChanged,
    /// A limit was changed or reached, or the results of the clients moved.
    RiskChanged,
    /// New prices; at most once a second.
    PricesChanged,
    /// Mirroring was switched, or clients got orders and other positions.
    MirroringChanged,
    /// A problem was put on the list or is done.
    ProblemsChanged,
    /// The shell shows a message of Windows and plays the sound. The words are not for the window.
    Alert {
        #[serde(skip)]
        words: String,
        shows_message: bool,
        plays_sound: bool,
    },
    /// The settings of the daily work, a report, a backup or the app's own files changed.
    DailyChanged,
    /// An office PC was added, connected or removed, or somebody logged in there.
    OfficeChanged,
    /// A session ended by itself or through an admin. The shell compares the id with its own and never passes it on.
    SessionEnded {
        #[serde(skip)]
        session: SessionId,
        /// The office PC it was at; None for the main PC.
        #[serde(skip)]
        at: Option<i64>,
        reason: EndReason,
    },
}

impl EngineEvent {
    /// For a window that missed some: it reads every page again.
    pub const EVERY_CHANGE: [Self; 10] = [
        Self::ActionsChanged,
        Self::UsersChanged,
        Self::MasterChanged,
        Self::AccountsChanged,
        Self::MarketDataChanged,
        Self::MirroringChanged,
        Self::ProblemsChanged,
        Self::RiskChanged,
        Self::DailyChanged,
        Self::OfficeChanged,
    ];
}

/// Fans engine events out to every listener. A slow listener loses the oldest events rather than holding up the
/// engine; it then reads everything again.
#[derive(Debug, Clone)]
pub struct EventBus {
    sender: broadcast::Sender<EngineEvent>,
}

impl EventBus {
    const CAPACITY: usize = 256;

    pub fn new() -> Self {
        Self { sender: broadcast::channel(Self::CAPACITY).0 }
    }

    pub fn publish(&self, event: EngineEvent) {
        // No listener yet (the window is not open) is fine: it reads everything when it opens.
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.sender.subscribe()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}
