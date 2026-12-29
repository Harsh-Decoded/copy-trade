//! What the section "Office PCs" of the Settings page shows.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use domain::office::is_office_address;
use domain::users::UserId;
use jiff::Timestamp;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OfficeView {
    pub is_on: bool,
    pub port: u16,
    pub version: i64,
    /// The name of the main PC in the network, when Windows says it.
    pub pc_name: Option<String>,
    /// Its addresses in the office network.
    pub addresses: Vec<String>,
    /// Why nobody gets in although it is switched on.
    pub trouble: Option<String>,
    pub code: Option<OpenCodeView>,
    pub pcs: Vec<PcView>,
    /// Whether the person who asks sits at the main PC, where all this can be changed (rule 4).
    pub is_main_pc: bool,
}

/// The open connection code, without its words: they are shown once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenCodeView {
    /// The new PC it is for.
    pub name: String,
    pub until: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PcView {
    pub id: i64,
    pub name: String,
    pub added_at: Timestamp,
    pub added_by: String,
    pub last_seen_at: Timestamp,
    pub is_connected: bool,
    pub address: Option<String>,
    /// Who is logged in there.
    pub user: Option<UserId>,
    pub is_this_one: bool,
}

/// The name and the addresses of this PC, for somebody who types them on another one.
pub(super) fn this_pc() -> (Option<String>, Vec<String>) {
    let name = std::env::var("COMPUTERNAME").ok().filter(|name| !name.trim().is_empty());
    (name, own_address().map(|address| address.to_string()).into_iter().collect())
}

/// The address that this PC has in the network it uses. Nothing is sent: connecting a UDP socket only asks the routing
/// table, and the address asked for is one that no computer has (RFC 5737).
fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) if is_office_address(address) && !address.is_loopback() => Some(address),
        _ => None,
    }
}
