// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The entities the admin space lists under `subscriber`, `queryable`, `token`, `publisher` and
//! `querier`, each with the nodes it is sourced from, as upstream's dispatcher merges what each
//! of its hats sources (`zenoh/src/net/routing/dispatcher/tables.rs` @
//! `pub(crate) fn sourced_subscribers(&self) -> HashMap<Arc<Resource>, Sources> {`) and its admin
//! space replies them (`zenoh/src/net/runtime/adminspace.rs` @ `fn resources_data<F>(`).
//!
//! Each source lies in a region and each region has a hat, chosen by the region's bound and mode
//! (`zenoh/src/net/routing/gateway.rs` @ `(Bound::South, WhatAmI::Client) => Box::new(hat::broker::Hat::new(region)),`):
//! the session's own declarations are the `Local` region's, whose hat is the broker's; a face's
//! region is the one its peer's role and announced bound place it in. A hat files a source by its
//! own rule: the client hat by the face's role, the broker hat among `clients`, the peer hat among
//! `peers`. The hats are merged in their regions' order, and every entity a south-bound region
//! sources names this node too, in the bucket of the north hat's mode
//! (`zenoh/src/net/routing/dispatcher/tables.rs` @ `fn add_north_source(`). A publisher and a
//! querier are interests a face holds (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
//! `fn sourced_publishers`), which the client hat holds none of and which name no north source.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use wz_admin::adminspace::{AdminDeclaration, AdminEntityKind, AdminSources};
use wz_session_core::extbound::{region_of, Bound, Region};
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

/// What one source declared, by kind: each key once for each declaration, a publisher's and a
/// querier's being the keys of the interests it holds.
#[derive(Debug, Default)]
pub(crate) struct Declared<'a> {
    pub(crate) subscribers: Vec<&'a str>,
    pub(crate) queryables: Vec<&'a str>,
    pub(crate) tokens: Vec<&'a str>,
    pub(crate) publishers: Vec<&'a str>,
    pub(crate) queriers: Vec<&'a str>,
}

/// A face whose peer named itself, and what the peer declared on it.
#[derive(Debug)]
pub(crate) struct FaceDeclared<'a> {
    pub(crate) zid: [u8; 16],
    pub(crate) whatami: WhatAmI,
    pub(crate) remote_bound: Option<Bound>,
    pub(crate) declared: Declared<'a>,
}

/// The hats a node of this engine's roles holds. A router's hat sources from its link-state
/// tables, which no session of this engine keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hat {
    Client,
    Broker,
    Peer,
}

/// The hat of `region` on a node of role `mode`.
fn hat_of(region: Region, mode: WhatAmI) -> Option<Hat> {
    match (region.bound(), region.mode().unwrap_or(mode)) {
        (Bound::North, WhatAmI::Client) => Some(Hat::Client),
        (Bound::South, WhatAmI::Client) => Some(Hat::Broker),
        (_, WhatAmI::Peer) => Some(Hat::Peer),
        (_, WhatAmI::Router) => None,
    }
}

/// The place of `region` among the hats, which are merged in this order
/// (`zenoh/src/net/routing/dispatcher/region.rs` @ `fn region_to_index(region: &Region) -> usize {`).
fn region_index(region: Region) -> usize {
    match region {
        Region::North => 0,
        Region::Local => 1,
        Region::South { id, mode } => {
            let offset = match mode {
                WhatAmI::Router => 0,
                WhatAmI::Peer => 1,
                WhatAmI::Client => 2,
            };
            id.saturating_mul(3)
                .saturating_add(2)
                .saturating_add(offset)
        }
    }
}

/// The bucket of `sources` nodes of role `whatami` are named in.
fn bucket(sources: &mut AdminSources, whatami: WhatAmI) -> &mut Vec<String> {
    match whatami {
        WhatAmI::Router => &mut sources.routers,
        WhatAmI::Peer => &mut sources.peers,
        WhatAmI::Client => &mut sources.clients,
    }
}

/// Each key of `keys` once, in the order of its first sight.
fn distinct<'a>(keys: &[&'a str]) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    for key in keys {
        if !out.contains(key) {
            out.push(key);
        }
    }
    out
}

/// One source of a region: the zid it is named by, its role, whether the dispatcher keeps the
/// interests it asks, and what it declared.
struct Source<'s, 'a> {
    hex: String,
    whatami: WhatAmI,
    keeps_interests: bool,
    declared: &'s Declared<'a>,
}

/// The entities a node of role `mode` and zid `own_hex` lists: what the session declared beyond
/// itself (`own`) and what each face's peer declared (`faces`), ordered by kind then key.
///
/// The session's own subscribers, publishers and queriers are each named once for a key, as
/// upstream's session declares a second one on a key under the first one's declaration
/// (`zenoh/src/api/session.rs` @ `if let Some(twin_sub) = self`), and its queryables and tokens
/// once each, as each is declared. A face's peer is named once for each declaration it made. An
/// interest is kept only from a peer of a north-bound region and from any face of a south-bound
/// one, never from a router (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `pub(crate) fn interest(&self, msg: &mut Interest, send_declare: &mut SendDeclare) {`). A face
/// whose roles place it in no region is no face upstream holds, and is left out.
pub(crate) fn sourced(
    mode: WhatAmI,
    own_hex: &str,
    own: &Declared<'_>,
    faces: &[FaceDeclared<'_>],
) -> Vec<AdminDeclaration> {
    let session = Declared {
        subscribers: distinct(&own.subscribers),
        queryables: own.queryables.clone(),
        tokens: own.tokens.clone(),
        publishers: distinct(&own.publishers),
        queriers: distinct(&own.queriers),
    };
    let mut regions: BTreeMap<usize, (Region, Vec<Source<'_, '_>>)> = BTreeMap::new();
    regions
        .entry(region_index(Region::Local))
        .or_insert_with(|| (Region::Local, Vec::new()))
        .1
        .push(Source {
            hex: String::from(own_hex),
            whatami: WhatAmI::Client,
            keeps_interests: true,
            declared: &session,
        });
    for face in faces {
        let Some(region) = region_of(mode, face.whatami, face.remote_bound) else {
            continue;
        };
        let keeps_interests = face.whatami != WhatAmI::Router
            && (region.bound() == Bound::South || face.whatami == WhatAmI::Peer);
        regions
            .entry(region_index(region))
            .or_insert_with(|| (region, Vec::new()))
            .1
            .push(Source {
                hex: zid_to_zenoh_hex(&face.zid),
                whatami: face.whatami,
                keeps_interests,
                declared: &face.declared,
            });
    }
    let mut merged: BTreeMap<(AdminEntityKind, String), AdminSources> = BTreeMap::new();
    for (region, sources) in regions.values() {
        let Some(hat) = hat_of(*region, mode) else {
            continue;
        };
        let held = hat_sourced(hat, sources);
        for ((kind, key), mut found) in held {
            let north = matches!(
                kind,
                AdminEntityKind::Subscriber | AdminEntityKind::Queryable | AdminEntityKind::Token
            );
            if north && region.bound() == Bound::South {
                bucket(&mut found, mode).push(String::from(own_hex));
            }
            let entry = merged.entry((kind, String::from(key))).or_default();
            entry.routers.append(&mut found.routers);
            entry.peers.append(&mut found.peers);
            entry.clients.append(&mut found.clients);
        }
    }
    merged
        .into_iter()
        .map(|((kind, keyexpr), sources)| AdminDeclaration {
            kind,
            keyexpr,
            sources,
        })
        .collect()
}

/// What one hat sources of `sources`, the sources of its region, by kind and key.
fn hat_sourced<'a>(
    hat: Hat,
    sources: &[Source<'_, 'a>],
) -> BTreeMap<(AdminEntityKind, &'a str), AdminSources> {
    let mut held: BTreeMap<(AdminEntityKind, &str), AdminSources> = BTreeMap::new();
    for source in sources {
        let declared = source.declared;
        let entities = match hat {
            Hat::Client => source.whatami,
            Hat::Broker => WhatAmI::Client,
            Hat::Peer => WhatAmI::Peer,
        };
        for (kind, keys) in [
            (AdminEntityKind::Subscriber, &declared.subscribers),
            (AdminEntityKind::Queryable, &declared.queryables),
            (AdminEntityKind::Token, &declared.tokens),
        ] {
            for key in keys {
                bucket(held.entry((kind, *key)).or_default(), entities).push(source.hex.clone());
            }
        }
        let interests = match hat {
            Hat::Client => None,
            Hat::Broker => Some(WhatAmI::Client),
            Hat::Peer => Some(WhatAmI::Peer),
        };
        let Some(interests) = interests.filter(|_| source.keeps_interests) else {
            continue;
        };
        for (kind, keys) in [
            (AdminEntityKind::Publisher, &declared.publishers),
            (AdminEntityKind::Querier, &declared.queriers),
        ] {
            for key in keys {
                bucket(held.entry((kind, *key)).or_default(), interests).push(source.hex.clone());
            }
        }
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// A zid of one byte, `first`: its hex form is that byte's, as zenoh writes the number its
    /// little-endian bytes make without leading zeros.
    fn zid(first: u8) -> [u8; 16] {
        let mut zid = [0; 16];
        zid[0] = first;
        zid
    }

    fn face<'a>(first: u8, whatami: WhatAmI, declared: Declared<'a>) -> FaceDeclared<'a> {
        FaceDeclared {
            zid: zid(first),
            whatami,
            remote_bound: None,
            declared,
        }
    }

    /// Every kind on one key `prefix/<kind>`.
    fn every_kind(prefix: &'static str) -> Declared<'static> {
        let key = |kind: &str| -> &'static str {
            alloc::boxed::Box::leak(alloc::format!("{prefix}/{kind}").into_boxed_str())
        };
        Declared {
            subscribers: vec![key("subscriber")],
            queryables: vec![key("queryable")],
            tokens: vec![key("token")],
            publishers: vec![key("publisher")],
            queriers: vec![key("querier")],
        }
    }

    fn sources(routers: &[&str], peers: &[&str], clients: &[&str]) -> AdminSources {
        let owned = |zids: &[&str]| zids.iter().map(|zid| String::from(*zid)).collect();
        AdminSources {
            routers: owned(routers),
            peers: owned(peers),
            clients: owned(clients),
        }
    }

    fn listed(got: &[AdminDeclaration], kind: AdminEntityKind, key: &str) -> AdminSources {
        got.iter()
            .find(|decl| decl.kind == kind && decl.keyexpr == key)
            .map(|decl| decl.sources.clone())
            .unwrap_or_else(|| panic!("{key} listed as {kind:?}: {got:?}"))
    }

    /// A peer `a1` with its own session `s`, a peer `a0` and a client `c`: the answer upstream's
    /// own test of its admin space gives a peer
    /// (`zenoh/src/net/tests/regions/adminspace.rs` @ `fn test_sourced_entities_and_interests(mode: WhatAmI) {`).
    /// Turned red by a client's entity that does not name the node, a peer's that does, the
    /// session's filed anywhere but among the clients and the peers, or an interest given a north
    /// source.
    #[test]
    fn a_peer_lists_what_upstreams_peer_lists() {
        let faces = [
            face(0xa0, WhatAmI::Peer, every_kind("g")),
            face(0x0c, WhatAmI::Client, every_kind("c")),
        ];
        let got = sourced(WhatAmI::Peer, "a1", &every_kind("s"), &faces);
        use AdminEntityKind::{Publisher, Querier, Queryable, Subscriber, Token};
        for (kind, name) in [
            (Subscriber, "subscriber"),
            (Queryable, "queryable"),
            (Token, "token"),
        ] {
            let at = |prefix: &str| alloc::format!("{prefix}/{name}");
            assert_eq!(listed(&got, kind, &at("c")), sources(&[], &["a1"], &["c"]));
            assert_eq!(listed(&got, kind, &at("s")), sources(&[], &["a1"], &["a1"]));
            assert_eq!(listed(&got, kind, &at("g")), sources(&[], &["a0"], &[]));
        }
        assert_eq!(
            listed(&got, Publisher, "c/publisher"),
            sources(&[], &[], &["c"])
        );
        assert_eq!(
            listed(&got, Publisher, "s/publisher"),
            sources(&[], &[], &["a1"])
        );
        assert_eq!(
            listed(&got, Querier, "c/querier"),
            sources(&[], &[], &["c"])
        );
        assert_eq!(
            listed(&got, Querier, "s/querier"),
            sources(&[], &[], &["a1"])
        );
        // The peer's interests are kept by the peer hat, among the peers.
        assert_eq!(
            listed(&got, Publisher, "g/publisher"),
            sources(&[], &["a0"], &[])
        );
        assert_eq!(got.len(), 15, "{got:?}");
    }

    /// A client files a face's entity by the face's role and lists no interest of it, and names
    /// itself twice for its own entity, once from its session and once as the north source of the
    /// `Local` region. Turned red by a router's entity filed among the peers, a face's interest
    /// listed, or the north source left out.
    #[test]
    fn a_client_files_by_role_and_names_itself_twice() {
        let faces = [face(0x0f, WhatAmI::Router, every_kind("r"))];
        let got = sourced(WhatAmI::Client, "a1", &every_kind("s"), &faces);
        use AdminEntityKind::{Publisher, Querier, Subscriber};
        assert_eq!(
            listed(&got, Subscriber, "r/subscriber"),
            sources(&["f"], &[], &[])
        );
        assert_eq!(
            listed(&got, Subscriber, "s/subscriber"),
            sources(&[], &[], &["a1", "a1"])
        );
        assert_eq!(
            listed(&got, Publisher, "s/publisher"),
            sources(&[], &[], &["a1"])
        );
        assert!(!got
            .iter()
            .any(|decl| matches!(decl.kind, Publisher | Querier) && decl.keyexpr.starts_with('r')));
    }

    /// The session's twin subscribers and publishers are one declaration and its queryables each
    /// their own; a router's interest is not kept and a face two clients cannot share is no face.
    /// Turned red by a twin named twice, a second queryable named once, a router's interest listed
    /// or a client's face of a client listed.
    #[test]
    fn twins_are_one_declaration_and_refused_sources_are_left_out() {
        let own = Declared {
            subscribers: vec!["k", "k"],
            queryables: vec!["k", "k"],
            publishers: vec!["k", "k"],
            ..Declared::default()
        };
        let router = face(
            0x0f,
            WhatAmI::Router,
            Declared {
                publishers: vec!["r"],
                ..Declared::default()
            },
        );
        let got = sourced(WhatAmI::Peer, "a1", &own, &[router]);
        use AdminEntityKind::{Publisher, Queryable, Subscriber};
        assert_eq!(
            listed(&got, Subscriber, "k"),
            sources(&[], &["a1"], &["a1"])
        );
        assert_eq!(
            listed(&got, Queryable, "k"),
            sources(&[], &["a1"], &["a1", "a1"])
        );
        assert_eq!(listed(&got, Publisher, "k"), sources(&[], &[], &["a1"]));
        assert_eq!(got.len(), 3, "the router's interest is not kept: {got:?}");

        let client = face(0x0c, WhatAmI::Client, every_kind("c"));
        assert!(sourced(WhatAmI::Client, "a1", &Declared::default(), &[client]).is_empty());
    }
}
