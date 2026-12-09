// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one link of a session is opened with apart from the session's (`link-settings`): the
//! width of the sequence numbers it offers, its first sequence number, the stack that carries it,
//! its batch, its lease and its keep-alive, and of a group its beacon interval and its member
//! capacity, each stated for an endpoint the configuration dials, listens on or joins
//! (`docs/design/zext-link-settings.md`, `docs/design/link-settings-pace.md`).
//!
//! The rules every engine and every ABI reads here, so a statement is judged once and alike:
//!
//! * A statement is kept whole or not at all ([`LinkStatements::state`]): every member is judged
//!   before it replaces the one stated for the same endpoint, and no member of an earlier
//!   statement survives it.
//! * A width is one the build's `sn-resolution` domain holds ([`crate::sn::sn_resolution_admitted`]),
//!   and an origin lies on the ring of the width the same statement states.
//! * An origin of a statement that leaves the width to the session lies on the session's ring,
//!   judged at the open, once the session's width is known ([`LinkStatements::admit_under`]).
//! * A value that sizes memory or the wire (a batch, a group's member capacity) is at most the
//!   layer outside it ([`OuterLayer`]), whose buffers and tables the open sized; a value of time
//!   (a lease, a keep-alive count, a beacon interval) is any but zero, as the session's own is.
//! * A member of a group's kind is stated for a group, and a keep-alive for a link: a group has no
//!   keep-alive and a link no beacon.
//! * The origin a link announces is the stated one projected onto the ring its handshake
//!   negotiated, as zenoh projects its derived one (`SessionLinkActions::state_initial_sn`): a
//!   peer may narrow the ring the statement was judged against.
//!
//! The statements are data an open is handed and holds on the heap; a link made after the open
//! reads them where they lie and takes no memory.

use alloc::string::String;
use alloc::vec::Vec;

use crate::policy::SnResolution;

/// The stack a link rides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkCarrier {
    /// The configuration's: the program's transport when the session is handed one, the system's
    /// sockets otherwise.
    #[default]
    Config,
    /// The system's sockets, whether or not the session is handed a transport of the program's.
    System,
    /// The transport the program supplies.
    Program,
}

impl LinkCarrier {
    /// Whether a link stated this carrier rides the program's transport, in a session that is
    /// handed one (`has_transport`) or not.
    pub const fn rides_program(self, has_transport: bool) -> bool {
        match self {
            Self::Config => has_transport,
            Self::System => false,
            Self::Program => true,
        }
    }
}

/// What one link is opened with apart from the session's. Every member's default is the session's
/// own (its width, its derived origin, the configuration's carrier, its batch, lease and pace), so
/// a statement that sets none opens the link as no statement does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkSettings {
    /// The width of the sequence numbers the link offers; `None` for the session's.
    pub sn_resolution: Option<SnResolution>,
    /// The link's first sequence number; `None` for the one the session derives.
    pub initial_sn: Option<u64>,
    /// The stack the link rides.
    pub carrier: LinkCarrier,
    /// The batch the link offers, at most the outer layer's; `None` for the session's, or the
    /// group's.
    pub batch_size: Option<u16>,
    /// The lease the link or the group advertises, in milliseconds; `None` for the session's.
    pub lease_ms: Option<u64>,
    /// The keepalives a link sends in one lease; `None` for the session's. A link's alone.
    pub keep_alive: Option<u32>,
    /// How often the session beacons on a group, in milliseconds; `None` for the group's. A
    /// group's alone.
    pub join_interval_ms: Option<u64>,
    /// How many members the session holds on a group, at most the group's own cap; `None` for
    /// the group's. A group's alone.
    pub max_members: Option<usize>,
}

/// A member of a statement, as a refusal names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkMember {
    /// [`LinkSettings::batch_size`].
    Batch,
    /// [`LinkSettings::lease_ms`].
    Lease,
    /// [`LinkSettings::keep_alive`].
    KeepAlive,
    /// [`LinkSettings::join_interval_ms`].
    JoinInterval,
    /// [`LinkSettings::max_members`].
    Members,
}

/// What an endpoint's statement is judged against at the open: the layer outside it, a session's
/// link or one of its groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OuterLayer {
    /// The width the link offers where the statement states none.
    pub sn_resolution: SnResolution,
    /// The batch the outer layer offers, which bounds the statement's.
    pub batch_size: u16,
    /// Whether the endpoint is a group's.
    pub group: bool,
    /// The member cap of the group, which bounds the statement's; `None` for none of its own.
    pub max_members: Option<usize>,
}

/// Why a statement of a link was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkSettingsRefused {
    /// A width the build's `sn-resolution` domain leaves out.
    WidthOutsideDomain {
        /// The width stated.
        width: SnResolution,
    },
    /// An origin past the ring of the width it is judged against.
    OriginPastRing {
        /// The origin stated.
        origin: u64,
        /// The largest number of the ring.
        ring: u64,
    },
    /// The heap had no room to keep the statement.
    NoRoom,
    /// A member stated as zero, which names no value: a lease, a keep-alive count, a beacon
    /// interval, a batch and a member cap are each at least 1.
    Zero(LinkMember),
    /// A member of a group's kind stated for a link, or a keep-alive for a group.
    NotOfItsKind(LinkMember),
    /// A batch or a member cap past the outer layer's, whose memory the open sized.
    PastOuter {
        /// The member.
        member: LinkMember,
        /// The value stated.
        stated: u64,
        /// The outer layer's.
        outer: u64,
    },
}

/// The largest sequence number of the ring `width` names, in the wire's word.
pub const fn ring_of(width: SnResolution) -> u64 {
    crate::sn::wire::mask_from_res(width as u8)
}

impl LinkSettings {
    /// The width the link offers in a session of width `session`.
    pub const fn width(&self, session: SnResolution) -> SnResolution {
        match self.sn_resolution {
            Some(width) => width,
            None => session,
        }
    }

    /// The statement, judged on its own: no member stated as zero, a width the build's domain
    /// holds, and an origin on the ring of the width it states. What it is judged by against the
    /// layer outside it is judged at the open ([`Self::admit_under`]).
    pub fn judged(self) -> Result<Self, LinkSettingsRefused> {
        let zero = [
            (LinkMember::Batch, self.batch_size.map(u64::from)),
            (LinkMember::Lease, self.lease_ms),
            (LinkMember::KeepAlive, self.keep_alive.map(u64::from)),
            (LinkMember::JoinInterval, self.join_interval_ms),
            (
                LinkMember::Members,
                self.max_members.map(|members| members as u64),
            ),
        ]
        .into_iter()
        .find(|(_, value)| *value == Some(0));
        if let Some((member, _)) = zero {
            return Err(LinkSettingsRefused::Zero(member));
        }
        if let Some(width) = self.sn_resolution {
            if crate::sn::sn_resolution_admitted(width).is_err() {
                return Err(LinkSettingsRefused::WidthOutsideDomain { width });
            }
            if let Some(origin) = self.initial_sn {
                let ring = ring_of(width);
                if origin > ring {
                    return Err(LinkSettingsRefused::OriginPastRing { origin, ring });
                }
            }
        }
        Ok(self)
    }

    /// Whether the statement may open the link or the group `outer` describes: each member of
    /// its endpoint's kind, its origin on the ring of the width the link offers, and its batch and
    /// member cap within the outer layer's.
    pub fn admit_under(&self, outer: OuterLayer) -> Result<(), LinkSettingsRefused> {
        let foreign = if outer.group {
            self.keep_alive.is_some().then_some(LinkMember::KeepAlive)
        } else if self.join_interval_ms.is_some() {
            Some(LinkMember::JoinInterval)
        } else if self.max_members.is_some() {
            Some(LinkMember::Members)
        } else {
            None
        };
        if let Some(member) = foreign {
            return Err(LinkSettingsRefused::NotOfItsKind(member));
        }
        let ring = ring_of(self.width(outer.sn_resolution));
        if let Some(origin) = self.initial_sn.filter(|origin| *origin > ring) {
            return Err(LinkSettingsRefused::OriginPastRing { origin, ring });
        }
        if let Some(batch) = self.batch_size.filter(|batch| *batch > outer.batch_size) {
            return Err(LinkSettingsRefused::PastOuter {
                member: LinkMember::Batch,
                stated: u64::from(batch),
                outer: u64::from(outer.batch_size),
            });
        }
        if let Some((members, cap)) = self
            .max_members
            .zip(outer.max_members)
            .filter(|(members, cap)| members > cap)
        {
            return Err(LinkSettingsRefused::PastOuter {
                member: LinkMember::Members,
                stated: members as u64,
                outer: cap as u64,
            });
        }
        Ok(())
    }

    /// The batch the link offers under an outer layer that offers `outer`.
    pub fn batch(&self, outer: u16) -> u16 {
        self.batch_size.unwrap_or(outer)
    }

    /// The lease the link or the group advertises under an outer layer that advertises `outer`.
    pub fn lease(&self, outer: u64) -> u64 {
        self.lease_ms.unwrap_or(outer)
    }
}

/// The statements of a session's links, each named by its endpoint as the configuration writes it:
/// the locator a link is dialled to, listened for or joined on. The peer's zid is not known before
/// the handshake, so a link is named by its endpoint; a link accepted on a listener takes its
/// listener's statement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkStatements {
    links: Vec<(String, LinkSettings)>,
}

impl LinkStatements {
    /// No link stated apart.
    pub const fn new() -> Self {
        Self { links: Vec::new() }
    }

    /// State `settings` for the link to `locator`, in place of whatever was stated for it before,
    /// once every member is judged ([`LinkSettings::judged`]). A refused statement leaves the
    /// statements as they were, the earlier one for `locator` included; so does a heap with no
    /// room for a new endpoint ([`LinkSettingsRefused::NoRoom`]).
    pub fn state(
        &mut self,
        locator: &str,
        settings: LinkSettings,
    ) -> Result<(), LinkSettingsRefused> {
        let settings = settings.judged()?;
        if let Some((_, held)) = self.links.iter_mut().find(|(stated, _)| stated == locator) {
            *held = settings;
            return Ok(());
        }
        // Taken fallibly: a door of a C library answers a full heap rather than ending the
        // program.
        let mut named = String::new();
        named
            .try_reserve_exact(locator.len())
            .map_err(|_| LinkSettingsRefused::NoRoom)?;
        named.push_str(locator);
        self.links
            .try_reserve(1)
            .map_err(|_| LinkSettingsRefused::NoRoom)?;
        self.links.push((named, settings));
        Ok(())
    }

    /// A copy of the statements, taken fallibly as [`Self::state`] takes one: what an open holds
    /// once the configuration it was opened from is let go of.
    pub fn try_clone(&self) -> Result<Self, LinkSettingsRefused> {
        let mut copy = Self::new();
        copy.links
            .try_reserve_exact(self.links.len())
            .map_err(|_| LinkSettingsRefused::NoRoom)?;
        for (locator, settings) in self.iter() {
            copy.state(locator, *settings)?;
        }
        Ok(copy)
    }

    /// The statement of the link to `locator`, when one was made for it.
    pub fn of(&self, locator: Option<&str>) -> Option<LinkSettings> {
        let locator = locator?;
        self.links
            .iter()
            .find(|(stated, _)| stated == locator)
            .map(|(_, settings)| *settings)
    }

    /// Each endpoint stated, with its statement, in the order they were first stated.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &LinkSettings)> {
        self.links
            .iter()
            .map(|(locator, settings)| (locator.as_str(), settings))
    }

    /// Whether no link is stated apart.
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    /// Whether a session may open its links under these statements, each judged against the
    /// layer `outer_of` gives its endpoint ([`LinkSettings::admit_under`]). The refusal names the
    /// endpoint whose statement it judged.
    pub fn admit_under(
        &self,
        outer_of: impl Fn(&str) -> OuterLayer,
    ) -> Result<(), (&str, LinkSettingsRefused)> {
        self.iter().try_for_each(|(locator, settings)| {
            settings
                .admit_under(outer_of(locator))
                .map_err(|refused| (locator, refused))
        })
    }

    /// The first endpoint stated that `names` does not hold: a statement no link of the session
    /// would read.
    pub fn first_unnamed(&self, names: impl Fn(&str) -> bool) -> Option<&str> {
        self.iter()
            .map(|(locator, _)| locator)
            .find(|locator| !names(locator))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIAL: &str = "tcp/192.0.2.7:7447";
    const LISTEN: &str = "udp/0.0.0.0:7448";

    const BATCH: u16 = 2048;

    /// A link of a session of width `width` and batch [`BATCH`].
    fn link_under(width: SnResolution) -> OuterLayer {
        OuterLayer {
            sn_resolution: width,
            batch_size: BATCH,
            group: false,
            max_members: None,
        }
    }

    /// A group of batch [`BATCH`] and member cap `cap`.
    fn group_under(cap: Option<usize>) -> OuterLayer {
        OuterLayer {
            group: true,
            max_members: cap,
            ..link_under(SnResolution::Bits32)
        }
    }

    fn width_of(width: SnResolution) -> LinkSettings {
        LinkSettings {
            sn_resolution: Some(width),
            ..LinkSettings::default()
        }
    }

    /// The rings are zenoh's. Turned red by a ring read off another width's code.
    #[test]
    fn each_width_has_the_ring_zenoh_masks_with() {
        assert_eq!(ring_of(SnResolution::Bits8), 0x7F);
        assert_eq!(ring_of(SnResolution::Bits16), 0x3FFF);
        assert_eq!(ring_of(SnResolution::Bits32), 0x0FFF_FFFF);
        assert_eq!(ring_of(SnResolution::Bits64), u64::MAX >> 1);
    }

    /// A statement that sets nothing is the session's: its width, the configuration's carrier.
    #[test]
    fn a_statement_of_nothing_opens_the_link_as_the_session_does() {
        let settings = LinkSettings::default();
        assert_eq!(settings.width(SnResolution::Bits16), SnResolution::Bits16);
        assert_eq!(settings.initial_sn, None);
        assert!(settings.carrier.rides_program(true));
        assert!(!settings.carrier.rides_program(false));
        assert!(!LinkCarrier::System.rides_program(true));
        assert!(LinkCarrier::Program.rides_program(false));
    }

    /// An origin is judged against the ring of the width the same statement states: its last
    /// number is admitted, the one past it refused. Turned red by a check against the session's
    /// ring, or by `>=` where the ring's last number is a valid origin.
    #[test]
    fn an_origin_past_the_stated_ring_is_refused() {
        let at_end = LinkSettings {
            initial_sn: Some(0x3FFF),
            ..width_of(SnResolution::Bits16)
        };
        assert_eq!(at_end.judged(), Ok(at_end));
        let past = LinkSettings {
            initial_sn: Some(0x4000),
            ..width_of(SnResolution::Bits16)
        };
        assert_eq!(
            past.judged(),
            Err(LinkSettingsRefused::OriginPastRing {
                origin: 0x4000,
                ring: 0x3FFF
            })
        );
        // With no width of its own, the origin waits for the session's.
        let session_width = LinkSettings {
            initial_sn: Some(0x4000),
            ..LinkSettings::default()
        };
        assert_eq!(session_width.judged(), Ok(session_width));
        assert_eq!(
            session_width.admit_under(link_under(SnResolution::Bits32)),
            Ok(())
        );
        assert_eq!(
            session_width.admit_under(link_under(SnResolution::Bits16)),
            Err(LinkSettingsRefused::OriginPastRing {
                origin: 0x4000,
                ring: 0x3FFF
            })
        );
        assert_eq!(
            past.admit_under(link_under(SnResolution::Bits32)),
            Err(LinkSettingsRefused::OriginPastRing {
                origin: 0x4000,
                ring: 0x3FFF
            }),
            "a stated width is the ring, whatever the session's"
        );
    }

    /// A width outside the build's domain is refused by the domain's own test.
    #[test]
    fn a_width_the_domain_leaves_out_is_refused() {
        for width in [
            SnResolution::Bits8,
            SnResolution::Bits16,
            SnResolution::Bits32,
            SnResolution::Bits64,
        ] {
            let judged = width_of(width).judged();
            if crate::sn::sn_resolution_admitted(width).is_ok() {
                assert_eq!(judged, Ok(width_of(width)));
            } else {
                assert_eq!(
                    judged,
                    Err(LinkSettingsRefused::WidthOutsideDomain { width })
                );
            }
        }
    }

    /// A statement replaces the one for its endpoint whole, and a refused one leaves the earlier
    /// in force. Turned red by a merge of members, or by a refusal that clears the endpoint.
    #[test]
    fn a_statement_replaces_the_earlier_whole_and_a_refused_one_nothing() {
        let mut statements = LinkStatements::new();
        let first = LinkSettings {
            initial_sn: Some(9),
            carrier: LinkCarrier::System,
            ..width_of(SnResolution::Bits16)
        };
        assert_eq!(statements.state(DIAL, first), Ok(()));
        let refused = LinkSettings {
            initial_sn: Some(0x80),
            ..width_of(SnResolution::Bits8)
        };
        assert!(statements.state(DIAL, refused).is_err());
        assert_eq!(
            statements.of(Some(DIAL)),
            Some(first),
            "the refused left none"
        );
        let second = width_of(SnResolution::Bits8);
        assert_eq!(statements.state(DIAL, second), Ok(()));
        assert_eq!(
            statements.of(Some(DIAL)),
            Some(second),
            "neither the origin nor the carrier of the first survives"
        );
        assert_eq!(statements.iter().count(), 1);
        assert_eq!(
            statements.try_clone(),
            Ok(statements.clone()),
            "a copy holds the same"
        );
        assert_eq!(statements.of(Some(LISTEN)), None);
        assert_eq!(statements.of(None), None);
    }

    /// The open's two checks: the origin of each statement on its link's ring, and an endpoint no
    /// link of the session names, each refusal naming the endpoint.
    #[test]
    fn the_open_names_the_endpoint_it_refuses() {
        let mut statements = LinkStatements::new();
        assert!(statements.is_empty());
        let origin = LinkSettings {
            initial_sn: Some(0x200),
            ..LinkSettings::default()
        };
        assert_eq!(statements.state(DIAL, LinkSettings::default()), Ok(()));
        assert_eq!(statements.state(LISTEN, origin), Ok(()));
        assert_eq!(
            statements.admit_under(|_| link_under(SnResolution::Bits16)),
            Ok(())
        );
        assert_eq!(
            statements.admit_under(|_| link_under(SnResolution::Bits8)),
            Err((
                LISTEN,
                LinkSettingsRefused::OriginPastRing {
                    origin: 0x200,
                    ring: 0x7F
                }
            ))
        );
        assert_eq!(
            statements.first_unnamed(|locator| locator == DIAL),
            Some(LISTEN)
        );
        assert_eq!(
            statements.first_unnamed(|locator| locator == DIAL || locator == LISTEN),
            None
        );
    }
    /// A statement of one member at a value.
    type StatedAs = fn(u8) -> LinkSettings;

    /// Every member that names a count or a span is at least 1. Turned red by dropping a member
    /// from the zero check, or by a check of `>= 1` read as `> 1`.
    #[test]
    fn a_member_stated_as_zero_is_refused() {
        let cases: [(LinkMember, StatedAs); 5] = [
            (LinkMember::Batch, |n| LinkSettings {
                batch_size: Some(u16::from(n)),
                ..LinkSettings::default()
            }),
            (LinkMember::Lease, |n| LinkSettings {
                lease_ms: Some(u64::from(n)),
                ..LinkSettings::default()
            }),
            (LinkMember::KeepAlive, |n| LinkSettings {
                keep_alive: Some(u32::from(n)),
                ..LinkSettings::default()
            }),
            (LinkMember::JoinInterval, |n| LinkSettings {
                join_interval_ms: Some(u64::from(n)),
                ..LinkSettings::default()
            }),
            (LinkMember::Members, |n| LinkSettings {
                max_members: Some(usize::from(n)),
                ..LinkSettings::default()
            }),
        ];
        for (member, stated) in cases {
            assert_eq!(
                stated(0).judged(),
                Err(LinkSettingsRefused::Zero(member)),
                "{member:?} of zero"
            );
            assert_eq!(stated(1).judged(), Ok(stated(1)), "{member:?} of one");
        }
        let mut statements = LinkStatements::new();
        assert_eq!(
            statements.state(DIAL, cases[1].1(0)),
            Err(LinkSettingsRefused::Zero(LinkMember::Lease)),
            "the door's statement is judged whole"
        );
        assert!(statements.is_empty());
    }

    /// A batch and a member cap are at most the outer layer's, whose memory the open sized; the
    /// outer layer's own value is admitted. Turned red by `>=` in place of `>`, or by a cap
    /// judged where the group states none of its own.
    #[test]
    fn a_batch_or_a_member_cap_past_the_outer_layer_is_refused() {
        let batch = |batch| LinkSettings {
            batch_size: Some(batch),
            ..LinkSettings::default()
        };
        let under = link_under(SnResolution::Bits32);
        assert_eq!(batch(BATCH).admit_under(under), Ok(()));
        assert_eq!(batch(BATCH).admit_under(group_under(None)), Ok(()));
        assert_eq!(
            batch(BATCH + 1).admit_under(under),
            Err(LinkSettingsRefused::PastOuter {
                member: LinkMember::Batch,
                stated: u64::from(BATCH + 1),
                outer: u64::from(BATCH),
            })
        );
        let members = |members| LinkSettings {
            max_members: Some(members),
            ..LinkSettings::default()
        };
        assert_eq!(members(8).admit_under(group_under(Some(8))), Ok(()));
        assert_eq!(
            members(9).admit_under(group_under(Some(8))),
            Err(LinkSettingsRefused::PastOuter {
                member: LinkMember::Members,
                stated: 9,
                outer: 8,
            })
        );
        assert_eq!(
            members(9).admit_under(group_under(None)),
            Ok(()),
            "a group with no cap of its own bounds no statement"
        );
    }

    /// A keep-alive is a link's, a beacon interval and a member cap a group's; a lease and a batch
    /// are both's. Turned red by a kind check that reads the wrong side, or that lets a member
    /// through.
    #[test]
    fn a_member_of_the_other_kind_is_refused() {
        let keep_alive = LinkSettings {
            keep_alive: Some(3),
            ..LinkSettings::default()
        };
        let join = LinkSettings {
            join_interval_ms: Some(500),
            ..LinkSettings::default()
        };
        let members = LinkSettings {
            max_members: Some(4),
            ..LinkSettings::default()
        };
        let link = link_under(SnResolution::Bits32);
        let group = group_under(None);
        assert_eq!(keep_alive.admit_under(link), Ok(()));
        assert_eq!(
            keep_alive.admit_under(group),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::KeepAlive))
        );
        assert_eq!(join.admit_under(group), Ok(()));
        assert_eq!(
            join.admit_under(link),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::JoinInterval))
        );
        assert_eq!(members.admit_under(group), Ok(()));
        assert_eq!(
            members.admit_under(link),
            Err(LinkSettingsRefused::NotOfItsKind(LinkMember::Members))
        );
        let both = LinkSettings {
            lease_ms: Some(30_000),
            batch_size: Some(512),
            ..LinkSettings::default()
        };
        assert_eq!(both.admit_under(link), Ok(()));
        assert_eq!(both.admit_under(group), Ok(()));
    }

    /// An unstated batch or lease is the outer layer's, a stated one the link's. Turned red by a
    /// stated value that does not replace the outer, or an unstated one that is not it.
    #[test]
    fn an_unstated_batch_or_lease_is_the_outer_layers() {
        let unstated = LinkSettings::default();
        assert_eq!(unstated.batch(BATCH), BATCH);
        assert_eq!(unstated.lease(10_000), 10_000);
        let stated = LinkSettings {
            batch_size: Some(256),
            lease_ms: Some(1_500),
            ..LinkSettings::default()
        };
        assert_eq!(stated.batch(BATCH), 256);
        assert_eq!(stated.lease(10_000), 1_500);
    }

    /// The open judges each endpoint against its own layer: a group's endpoint as a group's.
    /// Turned red by one layer for every endpoint.
    #[test]
    fn the_open_judges_each_endpoint_against_its_own_layer() {
        let mut statements = LinkStatements::new();
        let join = LinkSettings {
            join_interval_ms: Some(500),
            ..LinkSettings::default()
        };
        assert_eq!(statements.state(LISTEN, join), Ok(()));
        let outer_of = |locator: &str| {
            if locator == LISTEN {
                group_under(None)
            } else {
                link_under(SnResolution::Bits32)
            }
        };
        assert_eq!(statements.admit_under(outer_of), Ok(()));
        assert_eq!(
            statements.admit_under(|_| link_under(SnResolution::Bits32)),
            Err((
                LISTEN,
                LinkSettingsRefused::NotOfItsKind(LinkMember::JoinInterval)
            ))
        );
    }
}
