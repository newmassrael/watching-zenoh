// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a C ABI asks of a scouting window: the one value its door hands each engine's window.

use core::net::IpAddr;

use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};
use wz_session_core::session_zid::SessionZid;

/// One scout as the ABI asks it: the multicast group and port the Scout is sent to, the kinds of
/// node it asks for, the zid it names as the asker (`None` for none), how long the window stays
/// open, whether it reads the scouting group's own socket, whether it reads a datagram it does
/// not take for its verdict, and how it reads a Hello's extension chain.
#[derive(Clone, Copy)]
pub struct ScoutAsk {
    /// The multicast group the Scout is sent to.
    pub group: IpAddr,
    /// The port on that group.
    pub port: u16,
    /// The kinds of node asked for, as the Scout's `what` bits.
    pub what: u8,
    /// The asker the Scout names, `None` for none.
    pub zid: Option<SessionZid>,
    /// How long the window stays open, in milliseconds.
    pub budget_ms: u64,
    /// Whether the window reads a socket joined to the group beside its ask sockets, which hears
    /// a Hello sent to the group rather than to the asker: the session's `scout-group-socket`
    /// policy. Off, as zenoh-pico's scout, it reads its ask sockets alone. A window of one socket
    /// (a host with no interface walk) has no other to read.
    pub on_group: bool,
    /// Whether a datagram the window does not take as a Hello is read for its verdict (our own
    /// Scout looped back, another node's, a Hello with no locator, bytes that do not decode): the
    /// session's `scout-rx-verdicts` policy. Off, as zenoh-pico's scout, it is counted in one
    /// count.
    pub rx_verdicts: bool,
    /// How a Hello's extension chain is read: past an unknown mandatory entry under the session's
    /// `scouting-ext-read-past` policy (`ScoutingExtRule::under`); off, as zenoh-pico's scout,
    /// such a Hello is refused.
    pub chains: ScoutingExtRule,
    /// The rules a Hello's extension chain is judged by: C33's as well under the session's
    /// `ext-body-rules` policy (`ChainRules::under`); off, as zenoh-pico's scout, zenoh-pico's.
    pub chain_rules: ChainRules,
}
