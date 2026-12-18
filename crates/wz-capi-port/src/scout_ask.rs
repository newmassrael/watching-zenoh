// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a C ABI asks of a scouting window: the one value its door hands each engine's window.

use core::net::IpAddr;

use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};
use wz_session_core::policy::SessionPolicy;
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
    /// Whether a window whose interface walk found no interface asks on the family wildcard: the
    /// session's `scout-wildcard-ask` policy. Off, as zenoh-pico's scout, such a window asks
    /// nobody; on, as zenoh's, it asks on `[::]`. A build that cannot walk the interfaces asks
    /// on the wildcard whatever this says.
    pub wildcard: bool,
    /// Whether a window that walks the host's interfaces asks only those that are up, running and
    /// can carry multicast: the session's `scout-multicast-interfaces` policy. Off, as zenoh-pico's
    /// scout, it asks every interface that is up, a loopback among them; on, as zenoh's.
    pub multicast_interfaces: bool,
}

impl ScoutAsk {
    /// The window a scout of `what` naming `zid` asks of `group` and `port` for `budget_ms`, under
    /// `policy`: a window that reads the scouting group's own socket beside its ask sockets only
    /// under the session's `scout-group-socket` policy, a datagram it does not take for its
    /// verdict only under its `scout-rx-verdicts` policy, a Hello past an unknown mandatory
    /// extension only under its `scouting-ext-read-past` policy, and a Hello's chain by C33's rules
    /// only under its `ext-body-rules` policy, on the family wildcard with no interface to ask
    /// on only under its `scout-wildcard-ask` policy, and on the interfaces that carry multicast
    /// alone only under its `scout-multicast-interfaces` policy, each of which zenoh-pico's scout
    /// leaves off. zenoh-pico's scout takes the ask this makes on every engine, so its windows read one
    /// way.
    pub fn under(
        (group, port): (IpAddr, u16),
        what: u8,
        zid: Option<SessionZid>,
        budget_ms: u64,
        policy: &SessionPolicy,
    ) -> Self {
        Self {
            group,
            port,
            what,
            zid,
            budget_ms,
            on_group: policy.scout_group_socket(),
            rx_verdicts: policy.scout_rx_verdicts(),
            chains: ScoutingExtRule::under(policy),
            chain_rules: ChainRules::under(policy),
            wildcard: policy.scout_wildcard_ask(),
            multicast_interfaces: policy.scout_multicast_interfaces(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scout under the policies a session states nothing of asks as zenoh-pico's scout: no
    /// group socket, no verdicts, a Hello refused at an unknown mandatory extension and its chain
    /// judged by zenoh-pico's rules; and it asks of the group, for the roles, as the asker and for
    /// the budget it is handed. Turned red by an ask that reads the build rather than the policy
    /// (`ScoutAsk::under`).
    #[test]
    fn a_scout_under_the_default_policies_asks_as_zenoh_picos_scout() {
        let group = IpAddr::from([224, 0, 0, 224]);
        let ask = ScoutAsk::under((group, 7446), 0x03, None, 250, &SessionPolicy::defaults());
        assert_eq!(
            (ask.group, ask.port, ask.what, ask.budget_ms),
            (group, 7446, 0x03, 250)
        );
        assert!(ask.zid.is_none());
        assert!(!ask.on_group);
        assert!(!ask.rx_verdicts);
        assert_eq!(ask.chains, ScoutingExtRule::Refuse);
        assert!(!ask.chain_rules.adds_body_rules());
        assert_eq!(ask.wildcard, SessionPolicy::defaults().scout_wildcard_ask());
        assert_eq!(
            ask.multicast_interfaces,
            SessionPolicy::defaults().scout_multicast_interfaces()
        );
    }
}
