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

use wz_session_core::locator_grammar::split_byte;

use crate::config::ConfigState;
use crate::session::OpenConfig;

/// pico `Z_CONFIG_USER_KEY`, which no link of zenoh-pico's reads either
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_USER_KEY 0x43`).
pub(crate) const USER_KEY: u8 = 0x43;
/// pico `Z_CONFIG_PASSWORD_KEY`, as [`USER_KEY`]
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @ `#define Z_CONFIG_PASSWORD_KEY 0x44`).
pub(crate) const PASSWORD_KEY: u8 = 0x44;

/// A member of zenoh's document that asks for a protection, by its number among them.
#[cfg(feature = "config-document")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Guard {
    /// `access_control`: an ask where it is `enabled`, as zenoh enforces none otherwise
    /// (`zenoh/src/net/routing/interceptor/access_control.rs` @ `if acl_config.enabled {`).
    AccessControl,
    /// `low_pass_filter`: an ask where the list holds a filter.
    LowPassFilter,
    /// `transport/auth`: an ask where any name in it states a value.
    Auth,
    /// `transport/link/protocols`: an ask of each link the config names, whatever the list holds: one
    /// of no name, or of names no link has, allows none, as zenoh's does
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `if !self.config.supported_links.contains(&link_kind) {`).
    Protocols,
    /// `transport/link/tls`: an ask where any name in it but those of [`PASSED`] states one. The
    /// material of a session's `tls/` links is its keys' and its endpoints'.
    Tls,
}

#[cfg(feature = "config-document")]
impl Guard {
    const ALL: [Self; 5] = [
        Self::AccessControl,
        Self::LowPassFilter,
        Self::Auth,
        Self::Protocols,
        Self::Tls,
    ];

    /// The places in [`NAMES`] of the member and of the names within it, a bit each.
    const fn names(self) -> u32 {
        match self {
            Self::AccessControl => 1,
            Self::LowPassFilter => 1 << 1,
            Self::Auth => 0x3ff << 2,
            Self::Protocols => 1 << 12,
            Self::Tls => 0xffff << 13,
        }
    }

    /// The bit of the member itself, the first of them: told for a name within it that zenoh's
    /// config has not.
    const fn itself(self) -> u32 {
        let names = self.names();
        names & names.wrapping_neg()
    }

    /// Its bit among the guards a document states.
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Every name a config asks for a protection by, a line each, in the order an open tells them: a
/// name within `transport/auth` or `transport/link/tls` by its path below it ([`within`]). One
/// text, which a build places with no address to be made good as it is loaded.
#[cfg(feature = "config-document")]
const NAMES: &str = "access_control
low_pass_filter
transport/auth
usrpwd/user
usrpwd/password
usrpwd/dictionary_file
pubkey/public_key_pem
pubkey/private_key_pem
pubkey/public_key_file
pubkey/private_key_file
pubkey/key_size
pubkey/known_keys_file
transport/link/protocols
transport/link/tls
root_ca_certificate
root_ca_certificate_base64
listen_private_key
listen_private_key_base64
listen_certificate
listen_certificate_base64
enable_mtls
connect_private_key
connect_private_key_base64
connect_certificate
connect_certificate_base64
close_link_on_expiration
verify_name_on_connect
so_sndbuf
so_rcvbuf
Z_CONFIG_USER_KEY
Z_CONFIG_PASSWORD_KEY";
#[cfg(not(feature = "config-document"))]
const NAMES: &str = "Z_CONFIG_USER_KEY
Z_CONFIG_PASSWORD_KEY";

/// The bits of the two keys, the last of [`NAMES`].
const USER: u32 = PASSWORD >> 1;
const PASSWORD: u32 = if cfg!(feature = "config-document") {
    1 << 30
} else {
    1 << 1
};

/// The names of `transport/link/tls` that ask for no protection, by their bits in [`NAMES`]: a
/// session that does not read `verify_name_on_connect` checks the name whatever it states, and the
/// others size a socket.
#[cfg(feature = "config-document")]
const PASSED: u32 = 0b111 << 26;

/// The path of the member the name at `place` of [`NAMES`] lies within, to be written before it.
fn within(place: usize) -> &'static str {
    match place {
        #[cfg(feature = "config-document")]
        3..=11 => "transport/auth/",
        #[cfg(feature = "config-document")]
        14..=28 => "transport/link/tls/",
        _ => "",
    }
}

/// The name at `place` of [`NAMES`].
// Out of line where a table is written of the names too, which asks for one at three places.
#[cfg_attr(feature = "open-table-tool", inline(never))]
fn name_at(place: usize) -> &'static str {
    split_byte(NAMES, b'\n').nth(place).unwrap_or_default()
}

/// What the documents a config was handed state of the guards.
#[cfg(feature = "config-document")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Protections {
    /// The guards a document states, asking or not ([`Guard::bit`]).
    stated: u8,
    /// The links `transport/link/protocols` lists, each by its place in `Scheme::NAMED`.
    links: u16,
    /// The names that ask, by their places in [`NAMES`].
    names: u32,
}

#[cfg(all(feature = "config-document", feature = "log-sink"))]
pub(crate) use document::states;

#[cfg(feature = "config-document")]
mod document {
    use wz_session_core::endpoint::{read_endpoint, Scheme};
    use wz_session_core::json5_lex::{Json5Keyword, Json5Str, Lexer};
    use wz_session_core::json5_rows::{after_element, after_member, next_element, Refused};
    use wz_session_core::locator_grammar::{split_byte, split_once_byte};

    use super::{Guard, Protections, NAMES, PASSED};
    use crate::config_members::at_keyword;

    impl Protections {
        /// What the member of `guard` states, whose `value` was read past once, at most `depth`
        /// deep: a value that cannot be read again asks, so no fault of a reader opens a session
        /// less protected than its config says.
        pub(crate) fn read(&mut self, guard: Guard, value: Lexer<'_>, depth: usize) {
            let itself = guard.itself();
            let whole = |asks| if asks { itself } else { 0 };
            let asks = match guard {
                Guard::AccessControl => enabled(value, depth).map(whole),
                Guard::LowPassFilter => lists(value).map(whole),
                Guard::Auth | Guard::Tls => {
                    asking(value, depth, (guard.names() & !itself, 0), itself)
                }
                Guard::Protocols => {
                    self.links = 0;
                    let null = at_keyword(&value)
                        && matches!(value.clone().keyword(), Ok(Json5Keyword::Null));
                    if !null {
                        // A value that is no list leaves none allowed.
                        self.links = links(value, depth).unwrap_or(0);
                    }
                    Ok(whole(!null))
                }
            };
            self.stated |= guard.bit();
            self.names = (self.names & !guard.names()) | asks.unwrap_or(itself);
        }

        /// What stands once this, a document's, is taken over `held`, that of the document before
        /// it: a guard it does not state is as the one before left it.
        pub(crate) fn over(self, held: Self) -> Self {
            let links = if self.stated & Guard::Protocols.bit() == 0 {
                held.links
            } else {
                self.links
            };
            let mut left = held.names;
            for guard in Guard::ALL {
                if self.stated & guard.bit() != 0 {
                    left &= !guard.names();
                }
            }
            Self {
                stated: self.stated | held.stated,
                links,
                names: self.names | left,
            }
        }

        /// The names that ask for what a session whose links are at `endpoints` does not do.
        pub(super) fn unkept<'e>(self, mut endpoints: impl Iterator<Item = &'e str>) -> u32 {
            let protocols = self.names & Guard::Protocols.names();
            if protocols != 0 && !endpoints.any(|endpoint| !self.lists(endpoint)) {
                self.names & !protocols
            } else {
                self.names
            }
        }

        /// Whether the list names the link of `endpoint`. A text that names no link is refused by
        /// the open's own reading of it.
        fn lists(self, endpoint: &str) -> bool {
            link_bit(read_endpoint(endpoint).scheme).is_none_or(|bit| self.links & bit != 0)
        }
    }

    /// The names of the value next in `value` that state something, at most `depth` deep. The value
    /// is that of the names of `below`, the bits of those whose paths begin with its own and the
    /// bytes of that path with its `/`: `itself` is told for one that is of no name.
    fn asking(
        mut value: Lexer<'_>,
        depth: usize,
        below: (u32, usize),
        itself: u32,
    ) -> Result<u32, Refused> {
        if value.peek() != Some(b'{') {
            let named = if below.0.is_power_of_two() {
                below.0
            } else {
                itself
            };
            return Ok(if states(value, depth)? { named } else { 0 });
        }
        let depth = depth.checked_sub(1).ok_or(Refused::Value)?;
        value.bump();
        let mut names = 0;
        while let Some(name) = value.next_member()? {
            let member = value.clone();
            value.skip_value(depth)?;
            after_member(&mut value)?;
            let below = step(below, name);
            if below.0 & PASSED == 0 {
                names |= asking(member, depth, below, itself)?;
            }
        }
        Ok(names)
    }

    /// The names of `below` whose next name on the path is `name`, and the bytes of the path to there
    /// with its `/`.
    fn step((below, at): (u32, usize), name: Json5Str<'_>) -> (u32, usize) {
        let (mut found, mut to) = (0, at);
        let mut bit = 1u32;
        for path in split_byte(NAMES, b'\n') {
            if below & bit != 0 {
                if let Some(rest) = path.get(at..) {
                    let next = split_once_byte(rest, b'/').map_or(rest, |(next, _)| next);
                    if name.eq_str(next) {
                        found |= bit;
                        to = at.saturating_add(next.len()).saturating_add(1);
                    }
                }
            }
            bit = bit.rotate_left(1);
        }
        (found, to)
    }

    /// The bit of `scheme` in [`Protections::links`]: none for a text no link is named by.
    pub(super) fn link_bit(scheme: Scheme) -> Option<u16> {
        let place = Scheme::NAMED.iter().position(|named| *named == scheme)?;
        1u16.checked_shl(u32::try_from(place).ok()?)
    }

    /// The links the list next in `value` names. A name no link has lists none, as zenoh's.
    fn links(mut value: Lexer<'_>, depth: usize) -> Result<u16, Refused> {
        if value.peek() != Some(b'[') {
            return Err(Refused::Value);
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
    /// `false`, an empty list and an object whose members state nothing do not.
    pub(crate) fn states(mut value: Lexer<'_>, depth: usize) -> Result<bool, Refused> {
        match value.peek() {
            Some(b'{') => {
                let depth = depth.checked_sub(1).ok_or(Refused::Value)?;
                value.bump();
                while value.next_member()?.is_some() {
                    let member = value.clone();
                    value.skip_value(depth)?;
                    after_member(&mut value)?;
                    if states(member, depth)? {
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

/// What a config's documents state of the guards as an open table holds it (`crate::open_table`), a
/// row for each: a guard stated, by its member's name, a name that asks, and a link the list of
/// `transport/link/protocols` names.
#[cfg(feature = "open-table")]
mod table {
    use wz_session_core::endpoint::Scheme;
    use wz_session_core::locator_grammar::split_byte;

    use super::document::link_bit;
    #[cfg(feature = "open-table-tool")]
    use super::name_at;
    use super::{within, Guard, Protections, NAMES, USER};
    use crate::open_table::frame::{Row, ABSENT};
    use crate::result::ZResult;

    const STATED: u32 = 1;
    const ASKS: u32 = 2;
    const LINK: u32 = 3;

    /// The bit of `name` among those of a guard, which [`NAMES`] has before the two keys', by its
    /// whole path.
    fn bit_of(name: &str) -> Option<u32> {
        let place = split_byte(NAMES, b'\n')
            .take(USER.trailing_zeros() as usize)
            .enumerate()
            .position(|(place, named)| name.strip_prefix(within(place)) == Some(named))?;
        1u32.checked_shl(u32::try_from(place).ok()?)
    }

    // Every name a guard has is before the two keys'.
    const _: () = assert!(Guard::Tls.names().leading_zeros() == USER.leading_zeros() + 1);

    impl Protections {
        /// What `row` states. A protection this library knows no name of is refused ([`ABSENT`]):
        /// passed over, the session would be opened less protected than its config says.
        pub(crate) fn state_row(&mut self, row: &Row<'_>) -> Result<(), ZResult> {
            let name = row.text(1);
            match row.word(0) {
                STATED => {
                    let bit = bit_of(name);
                    let guard = Guard::ALL
                        .into_iter()
                        .find(|guard| bit == Some(guard.itself()));
                    self.stated |= guard.ok_or(ABSENT)?.bit();
                }
                ASKS => self.names |= bit_of(name).ok_or(ABSENT)?,
                // A link this library has no name for is one it opens none of, so its listing allows
                // nothing here.
                LINK => self.links |= link_bit(Scheme::named(name)).unwrap_or(0),
                _ => return Err(ABSENT),
            }
            Ok(())
        }

        /// A row for each thing stated: what it is, and its name in two pieces.
        #[cfg(feature = "open-table-tool")]
        pub(crate) fn each_row(&self, write: &mut dyn FnMut(u32, &'static str, &'static str)) {
            // Destructured whole, so a member added is refused here until a table holds it.
            let Self {
                stated,
                links,
                names,
            } = *self;
            let mut named = |what: u32, bit: u32| {
                let place = bit.trailing_zeros() as usize;
                write(what, within(place), name_at(place));
            };
            for guard in Guard::ALL {
                if stated & guard.bit() != 0 {
                    named(STATED, guard.itself());
                }
            }
            for bit in (0..u32::BITS).map(|place| 1u32 << place) {
                if names & bit != 0 {
                    named(ASKS, bit);
                }
            }
            for scheme in Scheme::NAMED {
                if link_bit(scheme).is_some_and(|bit| links & bit != 0) {
                    write(LINK, "", scheme.as_str());
                }
            }
        }
    }
}

/// What a config asks for and its session would not do, by the names the config states it by: their
/// places in [`NAMES`], a bit each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unkept(u32);

impl Unkept {
    /// What `cfg`, read as `open`, asks for and its session would not do: `None` where nothing.
    #[inline(always)]
    pub(crate) fn of(cfg: &ConfigState, open: &OpenConfig<'_>) -> Option<Self> {
        let keys = cfg.entries.holds_any::<USER_KEY, PASSWORD_KEY>();
        #[cfg(feature = "config-document")]
        let keys = keys || cfg.policies.protections().names != 0;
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
        #[cfg(feature = "config-document")]
        let mut names = cfg.policies.protections().unkept(endpoints(cfg, open));
        #[cfg(not(feature = "config-document"))]
        let mut names = 0;
        #[cfg(not(feature = "config-document"))]
        let _ = open;
        for (key, bit) in [(USER_KEY, USER), (PASSWORD_KEY, PASSWORD)] {
            // An empty text is how a program that fills every key states that it has none.
            if cfg.get(key).is_some_and(|value| !value.is_empty()) {
                names |= bit;
            }
        }
        (names != 0).then_some(Self(names))
    }

    /// Tell the log their names, and none of what a config states by one, which may be a secret.
    pub(crate) fn tell(self) {
        #[cfg(feature = "log-sink")]
        crate::told_names::tell(
            "z_open: the config asks for what no session of this library protects by: ",
            u128::from(self.0),
            |place, told| {
                told.push(within(place));
                told.push(name_at(place));
            },
        );
        #[cfg(not(feature = "log-sink"))]
        wz_session_core::diag_warn!(
            "z_open: the config asks for what no session of this library protects by: {self}"
        );
    }
}

/// The members of the document of `cfg` that its session, read as `open`, does not read. A config
/// that names no endpoint finds its node by scouting, and the list of links judges none it finds.
#[cfg(all(feature = "config-document", feature = "log-sink"))]
#[inline(always)]
pub(crate) fn unread(cfg: &ConfigState, open: &OpenConfig<'_>) -> crate::config_members::Unread {
    let mut unread = cfg.policies.document_unread();
    let protocols = cfg.policies.protections().names & Guard::Protocols.names() != 0;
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

/// Their names, each parted from the next by a comma.
#[cfg(any(test, not(feature = "log-sink")))]
impl core::fmt::Display for Unkept {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut apart = "";
        for place in (0..32).filter(|place| self.0.rotate_right(*place) & 1 != 0) {
            let place = place as usize;
            write!(f, "{apart}{}{}", within(place), name_at(place))?;
            apart = ", ";
        }
        Ok(())
    }
}

// The open refuses an endpoint of a link the build lacks before it asks for these.
#[cfg(all(test, any(feature = "link-tcp", feature = "link-udp")))]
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
        let endpoint = if cfg!(feature = "link-tcp") {
            "tcp/127.0.0.1:7447"
        } else {
            "udp/127.0.0.1:7447"
        };
        let refusal = |keys: &[(u8, &str)]| {
            let mut cfg = ConfigState::default();
            assert_eq!(cfg.insert(Z_CONFIG_CONNECT_KEY, endpoint), Z_OK);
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
