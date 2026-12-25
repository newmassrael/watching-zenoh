// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The multicast groups a session joins, as an ABI states them to whichever engine runs the
//! session: where each group is, what the session's beacon advertises on it and what the session
//! tells it of its own declarations. Each is the calling ABI's decision (zenoh-pico and zenoh
//! disagree on every one), and each engine reads the same rules from here, so the two engines
//! cannot judge a group differently.

use alloc::string::String;

use wz_session_core::declare_form::{GroupDeclaration, GroupKey};
use wz_session_core::locality::Locality;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::wire_id::{EntityId, ExprId};

use wz_session_core::limits::SessionLimits;
use wz_session_core::link_restriction::LinkSlot;
use wz_session_core::policy::{MulticastLoopback, SessionPolicy, SnResolution};
use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::WhatAmI;

/// Open-debt item 913 — a multicast group a session joins: the endpoint that names it, and
/// what the session advertises on it. The endpoint is held as each stage of an open holds it: the
/// document's own text, a view of it lent to the engine's open, or what the engine read it into.
#[derive(Clone, Copy, Debug)]
pub struct GroupJoin<E = String> {
    /// `udp/<group>:<port>`, with the socket keys of its metadata (`iface`, `ttl`, `join`,
    /// `bind`, `dscp`) read as a router's group locator reads them.
    pub endpoint: E,
    /// What the session's beacon advertises on the group.
    pub profile: GroupProfile,
    /// Whether the calling ABI's upstream reports the session's transports on this group as
    /// shared-memory ones: zenoh's does when the session holds a shared-memory context
    /// (`io/zenoh-transport/src/multicast/transport.rs` @ `self.shm_context.is_some()`), and
    /// zenoh-pico has no shared memory.
    pub is_shm: bool,
    /// What the session tells the group of its own declarations.
    pub declarations: GroupDeclarations,
    /// The link slot the group's face is named by in a set of links
    /// (`wz_session_core::link_restriction`): `LinkSlot::group` of the group's place among the
    /// session's groups. `None` for a group no set of links can name.
    pub slot: Option<LinkSlot>,
    /// The `multicast-loopback` value this group's sockets take in place of the session's;
    /// `None` takes the session's. The ABI admits only a value the build's domain holds.
    pub loopback: Option<MulticastLoopback>,
}

impl<E> GroupJoin<E> {
    /// This join with its endpoint as `read` answers it.
    pub fn with_endpoint<'a, F>(&'a self, read: impl FnOnce(&'a E) -> F) -> GroupJoin<F> {
        GroupJoin {
            endpoint: read(&self.endpoint),
            profile: self.profile,
            is_shm: self.is_shm,
            declarations: self.declarations,
            slot: self.slot,
            loopback: self.loopback,
        }
    }
}

/// Open-debt item 913 — what a session tells a group it joined of its own declarations, as the
/// calling ABI's upstream does. A build without `group-dialects` names [`Self::Entities`] alone, so
/// a value held there takes no byte and each rule below is decided when the build is compiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupDeclarations {
    /// Nothing: zenoh's session on Windows, where its announcement is compiled out, and what a
    /// face replays to a group of the entities the session held before the group came up,
    /// which neither upstream announces there.
    #[cfg(feature = "group-dialects")]
    None,
    /// Each subscriber declared while the group is up, with id 0, and never retracted, as zenoh
    /// announces a session's subscriber on each group it holds (its queryables and tokens it
    /// does not announce there).
    #[cfg(feature = "group-dialects")]
    Subscribers,
    /// Each subscriber, queryable and liveliness token declared while the group is up, with its
    /// own entity id and literal key, and retracted with both when it is undeclared, as
    /// zenoh-pico declares a session's entities over whatever transport it holds at its
    /// default (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_declare(`).
    Entities,
    /// What a unicast face is told, on the group: each keyexpr the session declares while the
    /// group is up, and each subscriber, queryable and liveliness token with its entity id on
    /// the key it was declared to the peers by, retracted naming its own key. And what the
    /// session asks: the members' keyexprs once, when the group comes up, and the members'
    /// subscribers or queryables for each write filter, whose answer then holds a put back on
    /// the group as on a unicast face. zenoh-pico with `Z_FEATURE_MULTICAST_DECLARATIONS`
    /// (`vendor/zenoh-pico/src/session/keyexpr.c` @ `#if Z_FEATURE_MULTICAST_DECLARATIONS == 0`,
    /// `vendor/zenoh-pico/src/api/api.c` @ `session->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE ||`).
    #[cfg(feature = "group-dialects")]
    Mapped,
}

impl GroupDeclarations {
    /// Whether the group is told each entity by its own id, and asked what a unicast peer is: with
    /// [`Self::Entities`] and [`Self::Mapped`], zenoh-pico's two.
    fn tells_entities(self) -> bool {
        self == Self::Entities || self.declares_keyexprs()
    }

    /// Whether a write filter asks the group, and so whether its answer holds a put back there:
    /// only with [`Self::Mapped`]. On any other group zenoh-pico sends whatever the filter says,
    /// and zenoh routes a group's data whatever its members declared.
    pub fn asks_for_filters(self) -> bool {
        self.declares_keyexprs()
    }

    /// Whether the group is told the session's keyexprs, and so names a key by its declaration
    /// there as a unicast face does: only with [`Self::Mapped`]. zenoh-pico declares no keyexpr
    /// on a multicast transport at its default.
    pub fn declares_keyexprs(self) -> bool {
        #[cfg(feature = "group-dialects")]
        {
            self == Self::Mapped
        }
        #[cfg(not(feature = "group-dialects"))]
        {
            false
        }
    }

    /// Whether the members of the group may declare keyexprs of their own for the session to hold,
    /// each member's apart: on every group but one of [`Self::Entities`], zenoh-pico's default,
    /// whose members declare none. zenoh reads what a member declares on that member's own face
    /// whatever it announces itself (`zenoh/src/net/routing/gateway.rs` @
    /// `tables.data.hats[region].mcast_groups.push(face);`), so its two keep them.
    pub const fn keeps_members_keyexprs(self) -> bool {
        !matches!(self, Self::Entities)
    }

    /// Whether a liveliness subscriber asks the group for its members' tokens: with
    /// [`Self::Entities`] and [`Self::Mapped`], the groups whose session is told its entities.
    /// zenoh-pico sends the subscriber's `Interest` over whatever transport it holds, a group
    /// included (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `z_result_t _z_declare_liveliness_subscriber(`, which sends through `_z_send_declare`).
    /// Without it the subscriber still hears every token a member announces.
    pub fn asks_for_liveliness(self) -> bool {
        self.tells_entities()
    }

    /// Whether a get is asked on the group: with [`Self::Entities`] and [`Self::Mapped`], as
    /// zenoh-pico asks every peer its transport holds and waits for a final from each
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `size_t remote_targets = allow_remote ? _z_transport_get_peers_count(&zn->_tp) : 0;`).
    /// zenoh routes no query onto a group: the group's face is held apart from the faces
    /// (`zenoh/src/net/routing/gateway.rs` @ `tables.data.hats[region].mcast_groups.push(face);`),
    /// the peer hat computes a query's route over the faces alone
    /// (`zenoh/src/net/routing/hat/peer/queries.rs` @ `fn compute_query_route(`) where it adds
    /// every group to a put's (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `for group in self.multicast_groups(tables) {`), and a member's face sends nothing
    /// (`zenoh/src/net/routing/gateway.rs` @ `Arc::new(DummyPrimitives),`). Asked on such a
    /// group, a get would wait for a final from members that send none, and from a member that
    /// has not heard this session's JOIN yet and drops the query, while a consolidated get holds
    /// every reply it already has until then.
    pub fn asks_queries(self) -> bool {
        self.tells_entities()
    }

    /// Whether a member's Interest in what the session declares now is answered on the group: with
    /// [`Self::Entities`] and [`Self::Mapped`], as zenoh-pico answers one on its multicast
    /// transport, a JOIN first, then each declaration it reaches and the `DeclareFinal`
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `// Push a join in case it's a new node`).
    /// zenoh sends a member nothing, neither a declaration nor a final: a member's face sends
    /// through `DummyPrimitives` (`zenoh/src/net/routing/gateway.rs` @
    /// `Arc::new(DummyPrimitives),`), which drops every declaration handed to it
    /// (`zenoh/src/net/primitives/mod.rs` @ `fn send_declare(&self, _msg: &mut Declare) {}`).
    pub fn answers_interests(self) -> bool {
        self.tells_entities()
    }

    /// The id the group is told an entity of kind `what` and id `id` by, or `None` when it is
    /// told nothing of it: zenoh announces its subscribers alone, each as id 0, and zenoh-pico
    /// every subscriber, queryable and token by its entity id. An entity that takes its own
    /// session's traffic alone (`allowed_origin` session-local) is told to no group: neither
    /// upstream declares it to the network. The id is a declaration's, 64 bits wide.
    pub fn announced_id(
        self,
        what: GroupDeclaration,
        id: EntityId,
        allowed_origin: Locality,
    ) -> Option<u64> {
        if allowed_origin == Locality::SessionLocal {
            return None;
        }
        match what {
            #[cfg(feature = "group-dialects")]
            GroupDeclaration::Subscriber if self == Self::Subscribers => Some(0),
            _ if self.tells_entities() => Some(u64::from(id)),
            _ => None,
        }
    }

    /// Whether the group is told an entity it was told of is retracted: with [`Self::Entities`]
    /// and [`Self::Mapped`]. zenoh retracts nothing on a group, its announcement being a
    /// subscriber the group keeps.
    pub fn retracts(self) -> bool {
        self.tells_entities()
    }

    /// How the group is told the key `keyexpr` a link is told as `told`, a declaration's id and
    /// what follows it (`0` and the whole key for a literal, as `WireKey::names_in` and
    /// `RetractionKey::names` read it): by that declaration only when the group is told the
    /// session's keyexprs ([`Self::declares_keyexprs`]), and by the literal otherwise, as
    /// zenoh-pico names a key on a multicast transport at its default. The key is the one a link
    /// is told, a declaration's, a retraction's, a put's and an Interest's alike: whether to name
    /// it by the declaration is the one choice a group makes that a link does not.
    pub fn names<'a>(self, keyexpr: &'a str, told: (ExprId, Option<&'a str>)) -> GroupKey<'a> {
        match told {
            (mapping_id, suffix) if self.declares_keyexprs() && mapping_id != 0 => {
                GroupKey { mapping_id, suffix }
            }
            _ => GroupKey::literal(keyexpr),
        }
    }
}

/// What a session's JOIN beacon advertises on a group, beside its identity and its role:
/// the calling ABI's, because zenoh-pico and zenoh disagree on every one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupProfile {
    /// How long the members hold this session alive after each beacon, in milliseconds.
    pub lease_ms: u64,
    /// How often the session beacons, in milliseconds.
    pub join_interval_ms: u64,
    /// How many members the session holds on the group at once,
    /// `transport/multicast/max_sessions`, or `None` for no cap of its own (zenoh-pico has none).
    /// Not beaconed: it bounds what this session admits.
    pub max_sessions: Option<usize>,
    /// The width of the sequence numbers the session's beacon states, a value of the
    /// `sn-resolution` policy; the Join carries its two-bit code.
    pub seq_num_res: SnResolution,
    /// The 2-bit wire code of the request id resolution.
    pub req_id_res: u8,
    /// The largest batch the session sends on the group.
    pub batch_size: u16,
    /// Whether the session offers the group per-priority conduits.
    pub is_qos: bool,
    /// Whether the group's datagrams are batches with the one-byte `BatchHeader`, compressed
    /// when that pays: `transport/multicast/compression/enabled`. Multicast has no handshake
    /// to switch it on, so every member of the group must state the same.
    pub compression: bool,
}

impl GroupProfile {
    /// The parameters a group session runs with: this profile as its beacon advertises it, for
    /// the session `zid` of role `whatami`, with the session's transmit model, what it rejoins
    /// from fragments and the snapshots of its policies and its limits. One conversion for every
    /// engine, so the
    /// beacons the two engines send for one profile, and the members they admit, are the same.
    pub fn params(
        self,
        whatami: WhatAmI,
        zid: SessionZid,
        tx_queue: TxQueueConf,
        link_rx: LinkRxConf,
        policy: SessionPolicy,
        limits: SessionLimits,
    ) -> MulticastParams {
        let Self {
            lease_ms,
            join_interval_ms,
            max_sessions,
            seq_num_res,
            req_id_res,
            batch_size,
            is_qos,
            compression,
        } = self;
        MulticastParams {
            whatami,
            zid,
            lease_ms,
            join_interval_ms,
            seq_num_res: seq_num_res.wire_code(),
            req_id_res,
            batch_size,
            is_qos,
            compression,
            tx_queue,
            link_rx,
            max_sessions,
            policy,
            limits,
        }
    }
}

/// Two groups of one session stated on one port ([`first_shared_port`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedPort {
    /// The later group's row among the session's groups.
    pub row: usize,
    /// The earlier group's row, whose port `row` states again.
    pub with: usize,
    /// The port both state.
    pub port: u16,
}

/// The first group of `groups` that states the port of an earlier one, whatever the two
/// addresses, families and interfaces: a pair a session's receive must tell apart by where each
/// datagram was sent, since a host may hand a link on a port every group joined on that port (the
/// receiver binds its family's wildcard). Port 0 asks the host for a port of its own and is never
/// shared; one link over several groups is `#join=`, which this does not read; an endpoint that
/// names no UDP group (one that does not parse, or a `reth/` group, which has no port) is the
/// open's to refuse or to join by another rule, and is passed over here.
pub fn first_shared_port(groups: &[GroupJoin]) -> Option<SharedPort> {
    let port_of = |join: &GroupJoin| {
        wz_session_core::group_locator::parse_group_locator(
            &join.endpoint,
            wz_session_core::group_locator::PairRule::OF_THE_BUILD,
        )
        .ok()?
        .udp()
        .map(|group| group.group().port())
        .filter(|port| *port != 0)
    };
    groups.iter().enumerate().find_map(|(row, later)| {
        let port = port_of(later)?;
        let with = groups
            .iter()
            .take(row)
            .position(|earlier| port_of(earlier) == Some(port))?;
        Some(SharedPort { row, with, port })
    })
}

/// The first group of `groups` a session's receive could not tell from an earlier one, the open's
/// refusal: a group sharing an earlier one's port ([`first_shared_port`]) where the receive does
/// not keep each datagram by the address it was sent to (`tells_apart` false), and none where it
/// does, each group link then reading its own group's datagrams alone.
pub fn first_not_told_apart(groups: &[GroupJoin], tells_apart: bool) -> Option<SharedPort> {
    if tells_apart {
        None
    } else {
        first_shared_port(groups)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each rule over every way a session tells a group of its declarations: zenoh-pico's two
    /// (`Entities` at its default, `Mapped` with its declarations switch) are asked queries and
    /// asked for liveliness and answer a member's Interest, only `Mapped` is told keyexprs and asked
    /// by a write filter, and zenoh's two (`Subscribers`, and `None` where it announces nothing)
    /// are asked none of it and answer nothing.
    #[cfg(feature = "group-dialects")]
    #[test]
    fn each_rule_answers_for_every_way_a_group_is_told() {
        for (told, queries, liveliness, keyexprs, filters, answers) in [
            (GroupDeclarations::None, false, false, false, false, false),
            (
                GroupDeclarations::Subscribers,
                false,
                false,
                false,
                false,
                false,
            ),
            (GroupDeclarations::Entities, true, true, false, false, true),
            (GroupDeclarations::Mapped, true, true, true, true, true),
        ] {
            assert_eq!(
                told.keeps_members_keyexprs(),
                told != GroupDeclarations::Entities,
                "{told:?}: zenoh-pico's default group alone declares no keyexpr"
            );
            assert_eq!(told.answers_interests(), answers, "{told:?}");
            assert_eq!(told.asks_queries(), queries, "{told:?}");
            assert_eq!(told.asks_for_liveliness(), liveliness, "{told:?}");
            assert_eq!(told.declares_keyexprs(), keyexprs, "{told:?}");
            assert_eq!(told.asks_for_filters(), filters, "{told:?}");
        }
    }

    /// What a group is told of an entity, by every way a session tells it: the id (zenoh's 0 for
    /// a subscriber alone, zenoh-pico's entity id for each kind, nothing for a session-local
    /// entity), whether its retraction is told, and the key, a declaration only where the group is
    /// told the session's keyexprs.
    #[cfg(feature = "group-dialects")]
    #[test]
    fn what_a_group_is_told_of_an_entity_follows_how_it_is_told() {
        let remote = Locality::Any;
        let sub = GroupDeclaration::Subscriber;
        let qbl = GroupDeclaration::Queryable { complete: true };
        assert_eq!(GroupDeclarations::None.announced_id(sub, 7, remote), None);
        assert_eq!(
            GroupDeclarations::Subscribers.announced_id(sub, 7, remote),
            Some(0)
        );
        assert_eq!(
            GroupDeclarations::Subscribers.announced_id(qbl, 7, remote),
            None
        );
        for told in [GroupDeclarations::Entities, GroupDeclarations::Mapped] {
            assert_eq!(told.announced_id(qbl, 7, remote), Some(7), "{told:?}");
            assert_eq!(
                told.announced_id(GroupDeclaration::Token, 7, remote),
                Some(7)
            );
            assert_eq!(
                told.announced_id(sub, 7, Locality::SessionLocal),
                None,
                "a session-local entity is told to no group"
            );
            assert!(told.retracts());
        }
        assert!(!GroupDeclarations::Subscribers.retracts());
        assert!(!GroupDeclarations::None.retracts());

        for told in [GroupDeclarations::None, GroupDeclarations::Entities] {
            assert_eq!(
                told.names("demo/a", (3, Some("/a"))),
                GroupKey::literal("demo/a"),
                "{told:?} names every key whole"
            );
        }
        assert_eq!(
            GroupDeclarations::Mapped.names("demo/a", (3, Some("/a"))),
            GroupKey {
                mapping_id: 3,
                suffix: Some("/a")
            },
            "a group told the keyexprs names a key by its declaration"
        );
        assert_eq!(
            GroupDeclarations::Mapped.names("demo/a", (3, None)),
            GroupKey {
                mapping_id: 3,
                suffix: None
            },
            "and by the declaration alone where it covers the key"
        );
        assert_eq!(
            GroupDeclarations::Mapped.names("demo/a", (0, Some("demo/a"))),
            GroupKey::literal("demo/a"),
            "a literal stays one"
        );

        // A key as a put names it and as a retraction names it reach the one rule alike.
        use crate::WireKey;
        use wz_session_core::declare_form::RetractionKey;
        let wire = WireKey::aliased_tail(3, "/a".len());
        assert_eq!(
            GroupDeclarations::Mapped.names("demo/a", wire.names_in("demo/a")),
            GroupKey {
                mapping_id: 3,
                suffix: Some("/a")
            }
        );
        let (mapping_id, rest) = RetractionKey::declared(5, "/a").names("demo/a");
        assert_eq!(
            GroupDeclarations::Mapped.names("demo/a", (mapping_id, Some(rest))),
            GroupKey {
                mapping_id: 5,
                suffix: Some("/a")
            }
        );
        assert_eq!(
            GroupDeclarations::Entities.names("demo/a", (mapping_id, Some(rest))),
            GroupKey::literal("demo/a")
        );
    }

    /// A build without `group-dialects` tells every group as zenoh-pico's default does: its
    /// entities by their ids on their literal keys, retracted, asked queries and liveliness, and no
    /// keyexpr or write filter; and no holder keeps a byte of it. Turned red by a second value named
    /// there, or by a rule that answers for another dialect.
    #[cfg(not(feature = "group-dialects"))]
    #[test]
    fn a_build_of_one_dialect_tells_a_group_as_zenoh_picos_default_does() {
        let told = GroupDeclarations::Entities;
        assert_eq!(core::mem::size_of_val(&told), 0);
        assert!(told.asks_queries() && told.asks_for_liveliness());
        assert!(told.answers_interests() && told.retracts());
        assert!(!told.declares_keyexprs() && !told.asks_for_filters());
        assert!(!told.keeps_members_keyexprs());
        let token = GroupDeclaration::Token;
        assert_eq!(told.announced_id(token, 7, Locality::Any), Some(7));
        assert_eq!(told.announced_id(token, 7, Locality::SessionLocal), None);
        assert_eq!(
            told.names("demo/a", (3, Some("/a"))),
            GroupKey::literal("demo/a")
        );
    }

    /// The parameters a profile gives a group session carry every field of the profile and the
    /// session's own identity, role and snapshot as they were handed in.
    #[test]
    fn a_profile_gives_the_group_session_its_every_field() {
        let profile = GroupProfile {
            lease_ms: 7_000,
            join_interval_ms: 300,
            max_sessions: Some(5),
            seq_num_res: wz_session_core::policy::SnResolution::Bits16,
            req_id_res: 0x03,
            batch_size: 1_500,
            is_qos: true,
            compression: true,
        };
        let policy = SessionPolicy::defaults();
        let zid = wz_session_core::session_zid::SessionZid::from_array([0x5a, 0x5b, 0x5c]);
        // A window no snapshot of the build's holds, so the queue handed in is the one read back.
        let tx_queue = TxQueueConf {
            no_progress_us: Some(321),
            ..TxQueueConf::of_snapshot(&policy, &SessionLimits::BUILD)
        };
        let params = profile.params(
            WhatAmI::Router,
            zid,
            tx_queue,
            LinkRxConf::default(),
            policy,
            SessionLimits::BUILD,
        );
        assert_eq!(params.limits, SessionLimits::BUILD);
        assert_eq!(params.whatami, WhatAmI::Router);
        assert_eq!(params.zid, zid);
        assert_eq!(
            (
                params.lease_ms,
                params.join_interval_ms,
                params.max_sessions
            ),
            (7_000, 300, Some(5))
        );
        assert_eq!((params.seq_num_res, params.req_id_res), (0x01, 0x03));
        assert_eq!(params.batch_size, 1_500);
        assert!(params.is_qos && params.compression);
        assert_eq!(
            params.join_rule(),
            policy.group_join_rule(),
            "the snapshot's rule"
        );
        assert_eq!(params.tx_queue, tx_queue);
        assert_eq!(params.link_rx, LinkRxConf::default());
        assert_eq!(params.policy, policy);
    }

    /// The join of `endpoint`, under any profile: only its endpoint is read here.
    fn join_of(endpoint: &str) -> GroupJoin {
        GroupJoin {
            endpoint: endpoint.into(),
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 100,
                max_sessions: None,
                seq_num_res: SnResolution::Bits32,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: LinkSlot::group(0),
            loopback: None,
        }
    }

    /// Two groups on one port are the open's refusal only where the session's receive does not
    /// tell groups apart by destination. Red when a receive that keeps each group's datagrams by
    /// destination is refused shared ports, or one that does not is let have them.
    #[test]
    fn a_receive_that_tells_groups_apart_refuses_no_shared_port() {
        let joins = [
            join_of("udp/239.1.1.1:7447#iface=lo"),
            join_of("udp/239.1.1.2:7447#iface=lo"),
        ];
        assert_eq!(first_not_told_apart(&joins, true), None);
        assert_eq!(
            first_not_told_apart(&joins, false),
            Some(SharedPort {
                row: 1,
                with: 0,
                port: 7447
            })
        );
    }

    /// Two groups on one non-zero port are found, whatever their addresses and families, the
    /// later named by its row and the earlier it shares with; port 0, a distinct port and an
    /// endpoint that is no UDP group are not. Red when the rule compares the whole address, skips
    /// a family, or counts port 0.
    #[test]
    fn two_groups_on_one_port_are_found_and_port_zero_is_never_shared() {
        let rows = |endpoints: &[&str]| {
            first_shared_port(
                &endpoints
                    .iter()
                    .map(|e| join_of(e))
                    .collect::<alloc::vec::Vec<_>>(),
            )
        };
        assert_eq!(
            rows(&["udp/239.1.1.1:7447#iface=lo", "udp/239.1.1.2:7448#iface=lo"]),
            None,
            "two ports"
        );
        assert_eq!(
            rows(&[
                "udp/239.1.1.1:7447#iface=lo",
                "udp/239.1.1.2:7448#iface=lo",
                "udp/239.1.1.3:7447#iface=lo",
            ]),
            Some(SharedPort {
                row: 2,
                with: 0,
                port: 7447
            })
        );
        assert_eq!(
            rows(&["udp/239.1.1.1:7447#iface=lo", "udp/[ff12::1]:7447#iface=lo"]),
            Some(SharedPort {
                row: 1,
                with: 0,
                port: 7447
            }),
            "families do not tell the ports apart"
        );
        assert_eq!(
            rows(&[
                "udp/239.1.1.1:7447#iface=lo",
                "udp/239.1.1.1:7447#iface=lo2"
            ]),
            Some(SharedPort {
                row: 1,
                with: 0,
                port: 7447
            }),
            "one group on two interfaces shares its port"
        );
        assert_eq!(
            rows(&["udp/239.1.1.1:0#iface=lo", "udp/239.1.1.2:0#iface=lo"]),
            None,
            "port 0 asks the host for a port each"
        );
        assert_eq!(
            rows(&["udp/192.0.2.1:7447#iface=lo", "udp/239.1.1.2:7447#iface=lo"]),
            None,
            "an endpoint that is no group is another rule's"
        );
    }
}
