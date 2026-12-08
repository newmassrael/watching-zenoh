// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A client's lookup: the first node that answers its scouting and that a session can open to, as
//! zenoh's client finds the node it connects to when it states none
//! (`zenoh/src/net/runtime/orchestrator.rs` @
//! `self.connect_first(&sockets, autoconnect, &addr, timeout)`). The survey is the engine's
//! ([`super::survey`]), and so is the judgement of who answered: a Hello that names no locator, or
//! no zid a node has, opens nothing, and each link opened for the node that answered is dialled for
//! its zid ([`crate::CoopConfig::dial_for`], `CoopEngine::attach_face_for`), so a locator another
//! node answers at opens nothing. What opening to a node is, is the caller's: a session opened to
//! the node's locators, where the build holds no face beside the dial role's, or a face attached to
//! it ([`super::scouted`]).

use wz_capi_port::ScoutAsk;
use wz_open_plan::scouting_plan::ScoutingPlan;
use wz_runtime_coop::faces::NodeZid;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::scouting::ReadableAmong;
use wz_session_core::credential_identity::zid_from_wire;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::scouting_host::ScoutedHello;

use super::{survey, AskSockets, DATAGRAM_BYTES};
pub use crate::open_plan::lookup_of;

/// Why a lookup opened to no node: none that answered within `scouting/timeout` could be opened
/// to, which zenoh's open fails on (`bail!("timeout")`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoneFound;

impl core::fmt::Display for NoneFound {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Upstream's words for it.
        f.write_str("timeout")
    }
}

/// The Scouts of a lookup with `scouting`, under `policy`, for `budget_ms`: of the roles its
/// matcher names, naming no asker, as zenoh's client's do.
pub fn ask_of(scouting: &ScoutingPlan, policy: &SessionPolicy, budget_ms: u64) -> ScoutAsk {
    ScoutAsk::under(
        (scouting.group, scouting.port),
        scouting.what(),
        None,
        budget_ms,
        policy,
    )
}

/// The sockets a lookup's Scouts leave by: the interfaces and the hop limit `scouting` states, and
/// the session's `multicast-loopback` policy.
pub fn sockets_of<'a>(scouting: &'a ScoutingPlan, policy: &SessionPolicy) -> AskSockets<'a> {
    AskSockets {
        interface: scouting.interface.as_deref(),
        ttl: scouting.ttl,
        loopback: policy.multicast_loopback(),
    }
}

/// `scouting/timeout` in milliseconds, the budget of the open's lookup.
pub fn budget_ms(scouting: &ScoutingPlan) -> u64 {
    u64::try_from(scouting.timeout.as_millis()).unwrap_or(u64::MAX)
}

/// Survey as `ask` says over the host's sockets `S` and `clock`, and hand each node that answers
/// with a locator to `open_to` with its zid in the sixteen-byte form, until it answers what it
/// opened: that answer, or [`NoneFound`] once the budget has passed.
pub fn first<S, K, T>(
    clock: &K,
    ask: ScoutAsk,
    sockets: AskSockets<'_>,
    mut open_to: impl FnMut(&ScoutedHello, NodeZid) -> Option<T>,
) -> Result<T, NoneFound>
where
    S: MulticastSocket + ReadableAmong,
    K: ClockSource,
{
    let mut buffer = vec![0u8; DATAGRAM_BYTES];
    let mut opened = None;
    survey::<S, K>(clock, ask, sockets, &mut buffer, |hello| {
        opened = opened_to(hello, &mut open_to);
        opened.is_none()
    });
    opened.ok_or(NoneFound)
}

/// What the node `hello` names opens through `open_to`: nothing for a Hello that names no
/// locator, which zenoh passes over too (`if !hello.locators.is_empty() {`), or a zid no node
/// has.
pub(super) fn opened_to<T>(
    hello: &ScoutedHello,
    open_to: &mut impl FnMut(&ScoutedHello, NodeZid) -> Option<T>,
) -> Option<T> {
    if hello.locators.is_empty() {
        return None;
    }
    let node = zid_from_wire(hello.zid.as_slice())?;
    open_to(hello, node)
}

#[cfg(test)]
mod tests {
    use wz_session_core::scouting_host::decode_scouted_hello;

    use super::*;

    /// A peer's Hello of zid `zid` naming `locators`, through the decode the survey reads it with.
    fn hello(zid: &[u8], locators: &[&str]) -> ScoutedHello {
        const S_MID_HELLO: u8 = 0x02;
        const L_FLAG: u8 = 0x20;
        let header = S_MID_HELLO | if locators.is_empty() { 0 } else { L_FLAG };
        let zid_len = u8::try_from(zid.len() - 1).expect("a zid of at most sixteen bytes");
        let mut bytes = vec![header, 0x09, 1 | (zid_len << 4)];
        bytes.extend_from_slice(zid);
        if !locators.is_empty() {
            bytes.push(u8::try_from(locators.len()).expect("a few locators"));
            for locator in locators {
                bytes.push(u8::try_from(locator.len()).expect("a short locator"));
                bytes.extend_from_slice(locator.as_bytes());
            }
        }
        decode_scouted_hello(&bytes).expect("the test's own Hello decodes")
    }

    /// A node that names a locator is handed over with its zid in the sixteen-byte form, and what
    /// opening to it answers is the lookup's; one that names none is passed over unasked. Turned
    /// red by a Hello with no locator handed over, or a zid handed in its wire form.
    #[test]
    fn a_node_is_handed_over_by_its_zid_where_it_names_a_locator() {
        let mut asked = Vec::new();
        let mut open_to = |hello: &ScoutedHello, node: NodeZid| {
            asked.push(node);
            (hello.locators.len() == 2).then(|| hello.locators[1].clone())
        };
        assert_eq!(opened_to(&hello(&[0x5A; 4], &[]), &mut open_to), None);
        assert_eq!(
            opened_to(&hello(&[0x5A; 4], &["tcp/10.0.0.1:7447"]), &mut open_to),
            None,
            "opening to it answered nothing"
        );
        assert_eq!(
            opened_to(
                &hello(&[0x5B; 4], &["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"]),
                &mut open_to
            ),
            Some("tcp/10.0.0.2:7447".to_owned())
        );
        let node = |byte: u8| {
            let mut node = [0u8; 16];
            node[..4].fill(byte);
            node
        };
        assert_eq!(
            asked,
            [node(0x5A), node(0x5B)],
            "the locator-less one unasked"
        );
    }
}
