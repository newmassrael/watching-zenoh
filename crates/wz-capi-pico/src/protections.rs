// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config asks its session to be protected by and no session of this library does: its open
//! refuses it, before anything is opened or bound, with the name in the log.
//!
//! Five members of a zenoh document ([`Guard`]) and the user and the password of zenoh-pico's keys.
//! A session opened over one would carry what its config says it must not, so none is stepped over
//! as the members that tune a session are. A member that states what zenoh does with none stated
//! asks for nothing: `null`, `false`, an empty list, an `access_control` that is not `enabled`.
//!
//! `transport/link/protocols` is the one a session can keep to: it is asked of the links the config
//! names, and one that names none outside the list opens. An empty one is an ask too, of no link at
//! all.

use core::fmt;

use crate::config::ConfigState;
use crate::session::OpenConfig;

/// pico `Z_CONFIG_USER_KEY`, which no link of zenoh-pico's reads either
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_USER_KEY 0x43`).
pub(crate) const USER_KEY: u8 = 0x43;
/// pico `Z_CONFIG_PASSWORD_KEY`, as [`USER_KEY`]
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_PASSWORD_KEY 0x44`).
pub(crate) const PASSWORD_KEY: u8 = 0x44;

/// A member of zenoh's document that asks for a protection, by the bit it holds.
#[cfg(feature = "config-document")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Guard {
    /// `access_control`: an ask where it is `enabled`, as zenoh enforces none otherwise
    /// (`zenoh/src/net/routing/interceptor/access_control.rs` @ `if acl_config.enabled {`).
    AccessControl = 1,
    /// `low_pass_filter`: an ask where the list holds a filter.
    LowPassFilter = 2,
    /// `transport/auth`: an ask where any name in it states a value.
    Auth = 4,
    /// `transport/link/tls`: an ask where any name in it but those of [`PASSED`] states one. The
    /// material of a session's `tls/` links is its keys' and its endpoints'.
    Tls = 8,
    /// `transport/link/protocols`: an ask of each link the config names, whatever the list holds: one
    /// of no name, or of names no link has, allows none, as zenoh's does
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `if !self.config.supported_links.contains(&link_kind) {`).
    Protocols = 16,
}

#[cfg(feature = "config-document")]
impl Guard {
    /// The guards whose ask no session keeps, whatever else the config states.
    const UNKEPT: u8 =
        Self::AccessControl as u8 | Self::LowPassFilter as u8 | Self::Auth as u8 | Self::Tls as u8;
}

/// The names of `transport/link/tls` that ask for no protection: a session that does not read
/// `verify_name_on_connect` checks the name whatever it states, and the others size a socket.
#[cfg(feature = "config-document")]
const PASSED: [&str; 3] = ["verify_name_on_connect", "so_sndbuf", "so_rcvbuf"];

/// What the documents a config was handed state of the guards.
#[cfg(feature = "config-document")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Protections {
    /// The guards a document states, asking or not.
    stated: u8,
    /// Those of them that ask.
    asked: u8,
    /// The links `transport/link/protocols` lists, each by its place in `Scheme::NAMED`.
    links: u16,
}

#[cfg(all(feature = "config-document", feature = "log-sink"))]
pub(crate) use document::states;

#[cfg(feature = "config-document")]
mod document {
    use wz_session_core::endpoint::{read_endpoint, Scheme};
    use wz_session_core::json5_lex::{Json5Keyword, Lexer};
    use wz_session_core::json5_rows::{after_element, after_member, next_element, Refused};

    use super::{Guard, Protections, PASSED};
    use crate::config_members::at_keyword;

    impl Protections {
        /// What the member of `guard` states, whose `value` was read past once, at most `depth`
        /// deep: a value that cannot be read again asks, so no fault of a reader opens a session
        /// less protected than its config says.
        pub(crate) fn read(&mut self, guard: Guard, value: Lexer<'_>, depth: usize) {
            let asks = match guard {
                Guard::AccessControl => enabled(value, depth),
                Guard::LowPassFilter => lists(value),
                Guard::Auth => states(value, depth, &[]),
                Guard::Tls => states(value, depth, &PASSED),
                Guard::Protocols => {
                    self.links = 0;
                    let null = at_keyword(&value)
                        && matches!(value.clone().keyword(), Ok(Json5Keyword::Null));
                    if !null {
                        // A value that is no list leaves none allowed.
                        self.links = links(value, depth).unwrap_or(0);
                    }
                    Ok(!null)
                }
            };
            let bit = guard as u8;
            self.stated |= bit;
            if asks.unwrap_or(true) {
                self.asked |= bit;
            }
        }

        /// What stands once this, a document's, is taken over `held`, that of the document before
        /// it: a guard it does not state is as the one before left it.
        pub(crate) fn over(self, held: Self) -> Self {
            let links = if self.stated & Guard::Protocols as u8 == 0 {
                held.links
            } else {
                self.links
            };
            Self {
                stated: self.stated | held.stated,
                asked: self.asked | (held.asked & !self.stated),
                links,
            }
        }

        /// The guards that ask for what a session whose links are at `endpoints` does not do.
        pub(super) fn unkept<'e>(self, mut endpoints: impl Iterator<Item = &'e str>) -> u8 {
            let unkept = self.asked & Guard::UNKEPT;
            let protocols = self.asked & Guard::Protocols as u8;
            if protocols != 0 && endpoints.any(|endpoint| !self.lists(endpoint)) {
                unkept | protocols
            } else {
                unkept
            }
        }

        /// Whether the list names the link of `endpoint`. A text that names no link is refused by
        /// the open's own reading of it.
        fn lists(self, endpoint: &str) -> bool {
            link_bit(read_endpoint(endpoint).scheme).is_none_or(|bit| self.links & bit != 0)
        }
    }

    /// The bit of `scheme` in [`Protections::links`]: none for a text no link is named by.
    fn link_bit(scheme: Scheme) -> Option<u16> {
        let place = Scheme::NAMED.iter().position(|named| *named == scheme)?;
        1u16.checked_shl(u32::try_from(place).ok()?)
    }

    /// The links the list next in `value` names. A name no link has lists none, as zenoh's.
    fn links(mut value: Lexer<'_>, depth: usize) -> Result<u16, Refused> {
        if value.peek() != Some(b'[') {
            return Err(Refused);
        }
        value.bump();
        let mut links = 0;
        while next_element(&mut value)? {
            let element = value.clone();
            value.skip_value(depth)?;
            links |= listed(element);
            after_element(&mut value)?;
        }
        Ok(links)
    }

    /// The bit of the link the element next in `element` names, nothing where it names none.
    fn listed(mut element: Lexer<'_>) -> u16 {
        let name = element.at_string().then(|| element.string().ok()).flatten();
        let named = name.and_then(|name| {
            Scheme::NAMED
                .into_iter()
                .find(|named| name.eq_str(named.as_str()))
        });
        named.and_then(link_bit).unwrap_or(0)
    }

    /// Whether the value next in `value` is a list of something.
    fn lists(mut value: Lexer<'_>) -> Result<bool, Refused> {
        if value.peek() != Some(b'[') {
            return Ok(false);
        }
        value.bump();
        next_element(&mut value)
    }

    /// Whether the object next in `value` has a member `enabled` that is `true`.
    fn enabled(mut value: Lexer<'_>, depth: usize) -> Result<bool, Refused> {
        if value.peek() != Some(b'{') {
            return Ok(false);
        }
        value.bump();
        while let Some(name) = value.next_member()? {
            if name.eq_str("enabled") {
                return is_true(value);
            }
            value.skip_value(depth)?;
            after_member(&mut value)?;
        }
        Ok(false)
    }

    /// Whether the value next in `value` is `true`.
    fn is_true(mut value: Lexer<'_>) -> Result<bool, Refused> {
        Ok(at_keyword(&value) && matches!(value.keyword()?, Json5Keyword::True))
    }

    /// Whether the value next in `value` states something, at most `depth` deep: `null`,
    /// `false`, an empty list and an object whose members state nothing do not. The members of an
    /// object that `passed` names are not asked.
    pub(crate) fn states(
        mut value: Lexer<'_>,
        depth: usize,
        passed: &[&str],
    ) -> Result<bool, Refused> {
        match value.peek() {
            Some(b'{') => {
                let depth = depth.checked_sub(1).ok_or(Refused)?;
                value.bump();
                while let Some(name) = value.next_member()? {
                    let member = value.clone();
                    value.skip_value(depth)?;
                    after_member(&mut value)?;
                    let asked = !passed.iter().any(|passed| name.eq_str(passed));
                    if asked && states(member, depth, passed)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Some(b'[') => lists(value),
            _ if at_keyword(&value) => is_true(value),
            _ => Ok(true),
        }
    }
}

/// What a config asks for and its session would not do, by the names the config states it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unkept {
    /// The guards of its document ([`Guard`]).
    #[cfg(feature = "config-document")]
    guards: u8,
    user: bool,
    password: bool,
}

impl Unkept {
    /// What `cfg`, read as `open`, asks for and its session would not do: `None` where nothing.
    #[inline(always)]
    pub(crate) fn of(cfg: &ConfigState, open: &OpenConfig<'_>) -> Option<Self> {
        let keys = cfg.entries.holds_any::<USER_KEY, PASSWORD_KEY>();
        #[cfg(feature = "config-document")]
        let keys = keys || cfg.policies.protections().asked != 0;
        if keys {
            Self::judged(cfg, open)
        } else {
            None
        }
    }

    /// [`Self::of`] of a config that states one of them.
    #[cold]
    #[inline(never)]
    fn judged(cfg: &ConfigState, open: &OpenConfig<'_>) -> Option<Self> {
        // An empty text is how a program that fills every key states that it has none.
        let stated = |key| cfg.get(key).is_some_and(|value| !value.is_empty());
        let unkept = Self {
            #[cfg(feature = "config-document")]
            guards: cfg.policies.protections().unkept(endpoints(cfg, open)),
            user: stated(USER_KEY),
            password: stated(PASSWORD_KEY),
        };
        #[cfg(not(feature = "config-document"))]
        let _ = open;
        let asks = unkept.user || unkept.password;
        #[cfg(feature = "config-document")]
        let asks = asks || unkept.guards != 0;
        asks.then_some(unkept)
    }
}

/// The members of the document of `cfg` that its session, read as `open`, does not read. A config
/// that names no endpoint finds its node by scouting, and the list of links judges none it finds.
#[cfg(all(feature = "config-document", feature = "log-sink"))]
#[inline(always)]
pub(crate) fn unread(cfg: &ConfigState, open: &OpenConfig<'_>) -> crate::config_members::Unread {
    let mut unread = cfg.policies.document_unread();
    let protocols = cfg.policies.protections().asked & Guard::Protocols as u8 != 0;
    if protocols && endpoints(cfg, open).next().is_none() {
        unread.note_guard(Guard::Protocols);
    }
    unread
}

/// Every endpoint `cfg`, read as `open`, names.
#[cfg(feature = "config-document")]
fn endpoints<'c>(cfg: &'c ConfigState, open: &OpenConfig<'c>) -> impl Iterator<Item = &'c str> {
    let listens = cfg.values(crate::config::Z_CONFIG_LISTEN_KEY).iter();
    let endpoints = open.connect.iter().chain(listens);
    #[cfg(feature = "session-groups")]
    let endpoints = endpoints.chain(crate::session_groups::row_endpoints(cfg));
    endpoints
}

/// The names alone: what a config states by one of them may be a secret.
impl fmt::Display for Unkept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut apart = "";
        #[cfg(feature = "config-document")]
        crate::config_members::each_guard(|guard, path| {
            if self.guards & guard as u8 == 0 {
                return Ok(());
            }
            write!(f, "{apart}{path}")?;
            apart = ", ";
            Ok(())
        })?;
        for (stated, name) in [
            (self.user, "Z_CONFIG_USER_KEY"),
            (self.password, "Z_CONFIG_PASSWORD_KEY"),
        ] {
            if stated {
                write!(f, "{apart}{name}")?;
                apart = ", ";
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Z_CONFIG_CONNECT_KEY;
    use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_OK};
    use crate::session::{open_config, read_open, OpenRefused, ReadEndpoints};

    /// A user or a password no link of the library's sends or asks for refuses the open under the
    /// key's name, and tells none of its value; an empty one states that there is none. Turned red
    /// by a key held in silence, by an empty text taken for a user, or by a value in the line.
    #[test]
    fn a_user_or_a_password_refuses_the_open_and_an_empty_one_does_not() {
        let refusal = |keys: &[(u8, &str)]| {
            let mut cfg = ConfigState::default();
            assert_eq!(cfg.insert(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447"), Z_OK);
            for (key, value) in keys {
                assert_eq!(cfg.insert(*key, value), Z_OK);
            }
            let open = open_config(&cfg);
            let mut stated = crate::config_limits::Stated::OPENING;
            let refused = read_open(&cfg, &open, &mut ReadEndpoints::unread(), stated.at()).err();
            let named = Unkept::of(&cfg, open.as_ref().expect("a client"));
            assert_eq!(refused, named.map(|_| OpenRefused::Unkept), "{keys:?}");
            named.map(|named| named.to_string())
        };
        assert_eq!(refusal(&[]), None, "CONTROL");
        assert_eq!(refusal(&[(USER_KEY, ""), (PASSWORD_KEY, "")]), None);
        assert_eq!(
            refusal(&[(USER_KEY, "alice")]).as_deref(),
            Some("Z_CONFIG_USER_KEY")
        );
        assert_eq!(
            refusal(&[(USER_KEY, ""), (PASSWORD_KEY, "secret")]).as_deref(),
            Some("Z_CONFIG_PASSWORD_KEY")
        );
        assert_eq!(
            refusal(&[(USER_KEY, "alice"), (PASSWORD_KEY, "secret")]).as_deref(),
            Some("Z_CONFIG_USER_KEY, Z_CONFIG_PASSWORD_KEY")
        );
        assert_eq!(OpenRefused::Unkept.code(), ZEXT_ERR_UNSUPPORTED);
    }
}
