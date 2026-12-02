// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one link of a session is opened with apart from the session's (`link-settings`): the
//! width of the sequence numbers it offers, its first sequence number, and the stack that carries
//! it, each stated for an endpoint the configuration dials, listens on or joins
//! (`docs/design/zext-link-settings.md`).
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
/// own (its width, its derived origin, the configuration's carrier), so a statement that sets none
/// opens the link as no statement does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkSettings {
    /// The width of the sequence numbers the link offers; `None` for the session's.
    pub sn_resolution: Option<SnResolution>,
    /// The link's first sequence number; `None` for the one the session derives.
    pub initial_sn: Option<u64>,
    /// The stack the link rides.
    pub carrier: LinkCarrier,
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

    /// The statement, judged on its own: a width the build's domain holds, and an origin on the
    /// ring of the width it states. An origin of a statement that states no width is judged at the
    /// open ([`Self::admit_under`]).
    pub fn judged(self) -> Result<Self, LinkSettingsRefused> {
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

    /// Whether the statement may open a link of a session of width `session`: its origin lies on
    /// the ring of the width the link offers.
    pub fn admit_under(&self, session: SnResolution) -> Result<(), LinkSettingsRefused> {
        let ring = ring_of(self.width(session));
        match self.initial_sn {
            Some(origin) if origin > ring => {
                Err(LinkSettingsRefused::OriginPastRing { origin, ring })
            }
            _ => Ok(()),
        }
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

    /// Whether a session of width `session` may open its links under these statements: each
    /// origin lies on the ring of the width its link offers ([`LinkSettings::admit_under`]). The
    /// refusal names the endpoint whose statement it judged.
    pub fn admit_under(&self, session: SnResolution) -> Result<(), (&str, LinkSettingsRefused)> {
        self.iter().try_for_each(|(locator, settings)| {
            settings
                .admit_under(session)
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
        assert_eq!(session_width.admit_under(SnResolution::Bits32), Ok(()));
        assert_eq!(
            session_width.admit_under(SnResolution::Bits16),
            Err(LinkSettingsRefused::OriginPastRing {
                origin: 0x4000,
                ring: 0x3FFF
            })
        );
        assert_eq!(
            past.admit_under(SnResolution::Bits32),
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
        assert_eq!(statements.admit_under(SnResolution::Bits16), Ok(()));
        assert_eq!(
            statements.admit_under(SnResolution::Bits8),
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
}
