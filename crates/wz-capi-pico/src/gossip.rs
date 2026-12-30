// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a session of this ABI gossips (`gossip`): the policy the open hands the cooperative engine,
//! which runs it (`wz-capi-coop`'s `gossip`).
//!
//! zenoh-pico has no gossip, so its config has no key for it. The keys are those of zenoh's own
//! document, `scouting/gossip`, read from the document `zext_config_apply_document` is handed
//! (`crate::config_policy`), so the document a zenoh-c program opens with gossips alike on both
//! ABIs. Three of them are mode tables: a value for every role or a `{ router, peer, client }`
//! table, the row of the session's own role (`Z_CONFIG_MODE_KEY`) read at the open, as zenoh
//! reads the row of its mode. A key the document does not state, or states only for another
//! role, takes zenoh's shipped value ([`GossipPolicy::resolve`]); a build without the document
//! door opens every peer under the shipped policy. A client does not gossip.

use wz_router_core::gossip::{
    AutoConnectStrategies, GossipPolicy, GossipTargetNamesClient, StatedGossipKeys, WhatAmIMatcher,
};
use wz_session_core::WhatAmI;

/// A value of a mode table of the document: the row of each role, `None` where the document
/// gives that role none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ByMode<T> {
    router: Option<T>,
    peer: Option<T>,
    client: Option<T>,
}

impl<T> Default for ByMode<T> {
    fn default() -> Self {
        Self {
            router: None,
            peer: None,
            client: None,
        }
    }
}

impl<T: Copy> ByMode<T> {
    /// One value for every role, as a key that is no table states it.
    #[cfg(any(test, feature = "config-document"))]
    pub(crate) const fn every(value: T) -> Self {
        Self {
            router: Some(value),
            peer: Some(value),
            client: Some(value),
        }
    }

    /// The rows stated here, and those of `held` for each that is not.
    #[cfg(feature = "config-document")]
    fn else_held(self, held: Self) -> Self {
        Self {
            router: self.router.or(held.router),
            peer: self.peer.or(held.peer),
            client: self.client.or(held.client),
        }
    }

    /// The row of `mode`.
    #[cfg(any(test, feature = "config-document"))]
    pub(crate) fn row_mut(&mut self, mode: WhatAmI) -> &mut Option<T> {
        match mode {
            WhatAmI::Router => &mut self.router,
            WhatAmI::Peer => &mut self.peer,
            WhatAmI::Client => &mut self.client,
        }
    }

    /// The value the table gives a session of role `mode`.
    pub(crate) fn of(&self, mode: WhatAmI) -> Option<T> {
        match mode {
            WhatAmI::Router => self.router,
            WhatAmI::Peer => self.peer,
            WhatAmI::Client => self.client,
        }
    }
}

/// The keys of `scouting/gossip` a document states, each as the document wrote it: `Default`
/// is a document that states none of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DocumentGossip {
    /// `scouting/gossip/enabled`.
    pub(crate) enabled: Option<bool>,
    /// `scouting/gossip/multihop`.
    pub(crate) multihop: Option<bool>,
    /// `scouting/gossip/target`.
    pub(crate) target: ByMode<WhatAmIMatcher>,
    /// `scouting/gossip/autoconnect`.
    pub(crate) autoconnect: ByMode<WhatAmIMatcher>,
    /// `scouting/gossip/autoconnect_strategy`.
    pub(crate) autoconnect_strategy: ByMode<AutoConnectStrategies>,
}

/// The keys as an open table holds them (`crate::open_table`), a row for each and each role: the
/// key's number, the role it is stated for by its bit on the wire (0 for a key of no role), and the
/// value: 1 or 0 for a flag, the roles' bits for a list of roles, and for a tie-break 1 for `always`, 2
/// for `greater-zid` and 0 for one of each target's own, whose three follow it, 0 for one not stated.
#[cfg(feature = "open-table")]
mod table {
    use wz_router_core::gossip::AutoConnectStrategy;

    use super::{AutoConnectStrategies, ByMode, DocumentGossip, WhatAmI, WhatAmIMatcher};
    use crate::open_table::frame::{absent, Row};
    use crate::result::ZResult;

    const ENABLED: u32 = 1;
    const MULTIHOP: u32 = 2;
    const TARGET: u32 = 3;
    const AUTOCONNECT: u32 = 4;
    const STRATEGY: u32 = 5;

    const ROLES: [WhatAmI; 3] = [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client];

    /// The roles `bits` name, `None` for a bit of no role.
    fn roles_of(bits: u32) -> Option<WhatAmIMatcher> {
        let mut roles = WhatAmIMatcher::empty();
        let mut left = bits;
        for role in ROLES {
            let bit = u32::from(role.to_api());
            if left & bit != 0 {
                roles = match role {
                    WhatAmI::Router => roles.router(),
                    WhatAmI::Peer => roles.peer(),
                    WhatAmI::Client => roles.client(),
                };
                left &= !bit;
            }
        }
        (left == 0).then_some(roles)
    }

    /// The tie-break numbered `number`: `Some(None)` for 0, which states none.
    fn strategy_of(number: u32) -> Option<Option<AutoConnectStrategy>> {
        match number {
            0 => Some(None),
            1 => Some(Some(AutoConnectStrategy::Always)),
            2 => Some(Some(AutoConnectStrategy::GreaterZid)),
            _ => None,
        }
    }

    impl DocumentGossip {
        /// What `row` states.
        pub(crate) fn state_row(&mut self, row: &Row<'_>) -> Result<(), ZResult> {
            let (key, role, value) = (row.word(0), row.word(1), row.word(2));
            let refused = || {
                absent(format_args!(
                    "the gossip key {key} as {value} of role {role}"
                ))
            };
            let mode = ROLES
                .into_iter()
                .find(|mode| u32::from(mode.to_api()) == role);
            let flag = Some(value == 1).filter(|_| value <= 1 && role == 0);
            match (key, mode) {
                (ENABLED, None) => self.enabled = Some(flag.ok_or_else(refused)?),
                (MULTIHOP, None) => self.multihop = Some(flag.ok_or_else(refused)?),
                (TARGET, Some(mode)) => {
                    *self.target.row_mut(mode) = Some(roles_of(value).ok_or_else(refused)?);
                }
                (AUTOCONNECT, Some(mode)) => {
                    *self.autoconnect.row_mut(mode) = Some(roles_of(value).ok_or_else(refused)?);
                }
                (STRATEGY, Some(mode)) => {
                    let of = |at: usize| strategy_of(row.word(at)).ok_or_else(refused);
                    let stated = match of(2)? {
                        Some(every) => AutoConnectStrategies::Unique(every),
                        None => AutoConnectStrategies::PerTarget {
                            to_router: of(3)?,
                            to_peer: of(4)?,
                            to_client: of(5)?,
                        },
                    };
                    *self.autoconnect_strategy.row_mut(mode) = Some(stated);
                }
                _ => return Err(refused()),
            }
            Ok(())
        }

        /// A row for each key and role stated, each a number for each of its fields.
        #[cfg(feature = "open-table-tool")]
        pub(crate) fn each_row(&self, mut write: impl FnMut([u32; 6])) {
            // Destructured whole, so a key added is refused here until a table holds it.
            let Self {
                enabled,
                multihop,
                target,
                autoconnect,
                autoconnect_strategy,
            } = self;
            for (key, stated) in [(ENABLED, enabled), (MULTIHOP, multihop)] {
                if let Some(stated) = *stated {
                    write([key, 0, u32::from(stated), 0, 0, 0]);
                }
            }
            let mut lists = |key: u32, rows: &ByMode<WhatAmIMatcher>| {
                for mode in ROLES {
                    if let Some(roles) = rows.of(mode) {
                        let bits = ROLES
                            .into_iter()
                            .filter(|role| roles.matches(*role))
                            .fold(0, |bits, role| bits | u32::from(role.to_api()));
                        write([key, u32::from(mode.to_api()), bits, 0, 0, 0]);
                    }
                }
            };
            lists(TARGET, target);
            lists(AUTOCONNECT, autoconnect);
            let number = |stated: Option<AutoConnectStrategy>| match stated {
                None => 0,
                Some(AutoConnectStrategy::Always) => 1,
                Some(AutoConnectStrategy::GreaterZid) => 2,
            };
            for mode in ROLES {
                let [every, router, peer, client] = match autoconnect_strategy.of(mode) {
                    None => continue,
                    Some(AutoConnectStrategies::Unique(every)) => [number(Some(every)), 0, 0, 0],
                    Some(AutoConnectStrategies::PerTarget {
                        to_router,
                        to_peer,
                        to_client,
                    }) => [0, number(to_router), number(to_peer), number(to_client)],
                };
                write([
                    STRATEGY,
                    u32::from(mode.to_api()),
                    every,
                    router,
                    peer,
                    client,
                ]);
            }
        }
    }
}

impl DocumentGossip {
    /// The keys stated here, and those of `held` for each that is not, a key of a role apart from
    /// the others': a document over the one the config was handed before it.
    #[cfg(feature = "config-document")]
    pub(crate) fn else_held(self, held: Self) -> Self {
        Self {
            enabled: self.enabled.or(held.enabled),
            multihop: self.multihop.or(held.multihop),
            target: self.target.else_held(held.target),
            autoconnect: self.autoconnect.else_held(held.autoconnect),
            autoconnect_strategy: self
                .autoconnect_strategy
                .else_held(held.autoconnect_strategy),
        }
    }

    /// The keys the document states for a session of role `mode`.
    pub(crate) fn keys_for(&self, mode: WhatAmI) -> StatedGossipKeys {
        StatedGossipKeys {
            enabled: self.enabled,
            target: self.target.of(mode),
            autoconnect: self.autoconnect.of(mode),
            autoconnect_strategy: self.autoconnect_strategy.of(mode),
            multihop: self.multihop,
        }
    }
}

/// How a session of role `mode` opened under `document` gossips: `None` for a client, whose
/// keys are not read, and for a document that turns gossip off. A target that names `client` is
/// refused, as zenoh refuses to open such a session.
pub(crate) fn policy_at_open(
    document: &DocumentGossip,
    mode: WhatAmI,
) -> Result<Option<GossipPolicy>, GossipTargetNamesClient> {
    if mode == WhatAmI::Client {
        return Ok(None);
    }
    GossipPolicy::resolve(&document.keys_for(mode), mode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_router_core::gossip::AutoConnectStrategy;

    const ROUTER_PEER: WhatAmIMatcher = WhatAmIMatcher::empty().router().peer();

    #[test]
    fn a_document_that_states_nothing_opens_a_peer_under_the_shipped_policy() {
        assert_eq!(
            policy_at_open(&DocumentGossip::default(), WhatAmI::Peer),
            Ok(Some(GossipPolicy::shipped(WhatAmI::Peer)))
        );
    }

    #[test]
    fn a_client_does_not_gossip_whatever_the_document_states() {
        let document = DocumentGossip {
            enabled: Some(true),
            target: ByMode::every(WhatAmIMatcher::empty().client()),
            ..DocumentGossip::default()
        };
        assert_eq!(policy_at_open(&document, WhatAmI::Client), Ok(None));
    }

    #[test]
    fn a_document_that_turns_gossip_off_opens_a_peer_that_does_not_gossip() {
        let document = DocumentGossip {
            enabled: Some(false),
            ..DocumentGossip::default()
        };
        assert_eq!(policy_at_open(&document, WhatAmI::Peer), Ok(None));
    }

    #[test]
    fn a_target_that_names_client_is_refused_for_the_role_it_is_given_to() {
        let mut document = DocumentGossip::default();
        *document.target.row_mut(WhatAmI::Peer) = Some(ROUTER_PEER.client());
        assert_eq!(
            policy_at_open(&document, WhatAmI::Peer),
            Err(GossipTargetNamesClient)
        );
        // The router's row is not the peer's: a peer whose row is silent opens as shipped.
        let mut router_only = DocumentGossip::default();
        *router_only.target.row_mut(WhatAmI::Router) = Some(ROUTER_PEER.client());
        assert_eq!(
            policy_at_open(&router_only, WhatAmI::Peer),
            Ok(Some(GossipPolicy::shipped(WhatAmI::Peer)))
        );
    }

    #[test]
    fn each_key_the_document_states_for_the_role_replaces_its_shipped_value() {
        let mut document = DocumentGossip {
            multihop: Some(true),
            target: ByMode::every(WhatAmIMatcher::empty().peer()),
            ..DocumentGossip::default()
        };
        *document.autoconnect.row_mut(WhatAmI::Peer) = Some(WhatAmIMatcher::empty());
        *document.autoconnect_strategy.row_mut(WhatAmI::Peer) = Some(
            AutoConnectStrategies::Unique(AutoConnectStrategy::GreaterZid),
        );
        assert_eq!(
            policy_at_open(&document, WhatAmI::Peer),
            Ok(Some(GossipPolicy {
                target: WhatAmIMatcher::empty().peer(),
                autoconnect: WhatAmIMatcher::empty(),
                strategies: AutoConnectStrategies::Unique(AutoConnectStrategy::GreaterZid),
                multihop: true,
            }))
        );
        assert_eq!(
            document.keys_for(WhatAmI::Router),
            StatedGossipKeys {
                multihop: Some(true),
                target: Some(WhatAmIMatcher::empty().peer()),
                ..StatedGossipKeys::default()
            }
        );
    }
}
