// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The active-scouting window, with no socket and no executor in it.
//!
//! A scouting window asks the multicast group who is there and collects the answers for a
//! budget: one Scout goes out, Hellos come back, and the window ends when its deadline passes
//! (or at the first Hello, for the lookup a session open makes). The rules of it are the
//! session's: what a Scout says, what a Hello is, which datagrams a window takes as an answer and
//! which it names and drops, and when it is over. The sockets and the clock are a host's, and a
//! host is whatever holds a multicast socket: the tokio runtime's drive loop (`.await` on its link
//! driver, a `select!` against its timer), or a blocking loop over the operating system's sockets
//! that serves a C program stepping its own session.
//!
//! So the window is one value a host PUMPS ([`window::ScoutWindow`]): the generated machine
//! over the plain values its actions write. A host opens it and sends the Scout that came out,
//! tells it whether the send went, hands it each datagram that arrives and the time that has
//! passed, and stops when it is resolved; a host with a loop of its own over its sockets hands
//! them to [`window::ScoutWindow::run`], the one loop every such host runs.
//!
//! ## IO ownership: the actions are pure, the host owns the socket
//!
//! `scout_emit` encodes a Scout frame the window answers from its `open`;
//! `record_hello_and_emit` marks the staged Hello taken, which the window's record keeps. That
//! keeps the actions testable with no socket, and makes the `link.tx_failed` arm real: a failed
//! multicast send feeds `LinkTxFailed` and is not unreachable.
//!
//! The inbound Hello READ is the record's and not the action's, and that placement is
//! load-bearing: zenoh-pico decodes before its MID switch and `continue`s on failure
//! (`vendor/zenoh-pico/src/session/scout.c` @ `_z_scouting_message_decode`), so a malformed
//! datagram never reaches the machine. An action cannot reproduce that, because it runs after its
//! transition's guard has already picked the target state.
//!
//! ## Where a window records its Hellos
//!
//! What a window takes goes to the record its host lends it ([`window::HelloRecord`]): a host
//! with no heap lends a table of the bytes each Hello arrived in ([`hello_table::HelloTable`]),
//! one with a heap a list of decoded Hellos ([`hello_list::HelloList`]). The window holds
//! neither, so an image links the record it uses and one window.
//!
//! ## Timeout ownership: the host owns the clock
//!
//! The generated machine is code-generated `no_std` (`NoOpHal`), so a `<send delay>` would be a
//! dead element: it arms no timer and owns only the `scout.timer.elapsed` transition. The host
//! reads its own clock and hands the window the time ([`window::ScoutWindow::tick`]), which
//! raises the timeout once the budget has passed since the Scout went out.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ops::Deref;

use sce_forge_runtime::codec::{Bounded, SceCursor};
use wz_codecs::scout::{Scout, ScoutParts};
use wz_codecs::scouting_hello::ScoutingHelloView;
use wz_codecs::scouting_scout::{ScoutingScoutParts, ScoutingScoutWire};
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;

use crate::ext_admit::{ChainAdmission, ExtCarrier, ScoutingExtRule};
use crate::lent_layout::Layout;
use crate::link::LostCause;
pub use crate::scout_initiator::hello_advances_window;
#[cfg(feature = "scout-rx-verdicts")]
pub use crate::scout_initiator::{classify_ignored_scout_rx, ScoutRxIgnored};
pub use crate::scout_params::ScoutParams;
use crate::session_zid::SessionZid;

/// The most bytes a Scout datagram holds: its header and the longest body the codec writes. The
/// window states no extension of a Scout.
pub const SCOUT_DATAGRAM_BYTES: usize = 1 + Scout::<'static>::MAX_ENCODED_BYTES;

/// One Scout datagram, encoded where it is held: what a window stages for its host to send, in
/// bytes of its own and none of the heap.
#[derive(Clone, Copy)]
pub struct ScoutFrame {
    bytes: [u8; SCOUT_DATAGRAM_BYTES],
    len: usize,
}

impl ScoutFrame {
    /// The datagram's bytes.
    pub fn as_slice(&self) -> &[u8] {
        // `len` is where the encoder's sink over `bytes` stopped.
        self.bytes.get(..self.len).unwrap_or_default()
    }
}

impl Deref for ScoutFrame {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl core::fmt::Debug for ScoutFrame {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl PartialEq for ScoutFrame {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for ScoutFrame {}

impl PartialEq<[u8]> for ScoutFrame {
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<Vec<u8>> for ScoutFrame {
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

/// The Scout of `params` as one datagram: the header, the protocol's version, the flags byte
/// stating `what` and, when the window names its asker, the zid. `None` when it does not fit a
/// frame, which no Scout this codec writes does; the host then reports the send as failed.
///
/// Its own frame so the Scout's write is one symbol a footprint build can name: Layer F reads
/// `codec-scout`'s elision by it.
#[inline(never)]
fn scout_frame(params: &ScoutParams) -> Option<ScoutFrame> {
    // `what` in the flags byte's low three bits; the I flag and the zid's length above them are
    // the document's, from whether a zid is presented. No zid is the Scout that names no asker
    // (I clear), as zenoh's own is.
    let mut flags = Scout::new();
    flags.set_what(params.what);
    let zid = params.zid.as_ref().map(SessionZid::as_field);
    let body = ScoutParts {
        version: wire_const::PROTOCOL_VERSION,
        cbyte: flags.cbyte,
        // A zid holds its bytes within the codec's own bounds (`zid_len_m1` is four bits).
        zid: zid.as_ref().map(Bounded::lent).into(),
    };
    // The whole message, header and chain included, by its document
    // (`sources/codecs/scouting_scout.scxml`).
    let message = ScoutingScoutParts {
        header: wire_const::S_MID_SCOUT,
        body,
        extensions: Default::default(),
    };
    let mut frame = ScoutFrame {
        bytes: [0; SCOUT_DATAGRAM_BYTES],
        len: 0,
    };
    // Laid out over the session's one sink, so the codec's writer is the layout's instance and no
    // second sink of the codec is made a trait object for the Scout alone.
    let mut out = Layout::window(&mut frame.bytes);
    let Ok(()) = ScoutingScoutWire::encode_form(&message, &mut out);
    let left = out.left()?;
    frame.len = SCOUT_DATAGRAM_BYTES.checked_sub(left)?;
    Some(frame)
}

/// How many datagrams a window observed and did not take as a Hello, which every window keeps
/// whatever record it lends ([`window::ScoutWindow::ignored_counts`]). By verdict (`ScoutRxIgnored`) with `scout-rx-verdicts`;
/// without it in one count, as zenoh-pico's scout names one error for each
/// (`vendor/zenoh-pico/src/session/scout.c` @ `ret = _Z_ERR_MESSAGE_UNEXPECTED;`), and no datagram
/// is classified.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IgnoredCounts {
    /// [`ScoutRxIgnored::Undecodable`].
    #[cfg(feature = "scout-rx-verdicts")]
    pub undecodable: usize,
    /// [`ScoutRxIgnored::SelfEcho`].
    #[cfg(feature = "scout-rx-verdicts")]
    pub self_echo: usize,
    /// [`ScoutRxIgnored::ForeignScout`].
    #[cfg(feature = "scout-rx-verdicts")]
    pub foreign_scout: usize,
    /// [`ScoutRxIgnored::UnknownMid`], whatever the MID.
    #[cfg(feature = "scout-rx-verdicts")]
    pub unknown_mid: usize,
    /// [`ScoutRxIgnored::LocatorlessHello`].
    #[cfg(feature = "scout-rx-verdicts")]
    pub locatorless_hello: usize,
    /// Every datagram not taken that the window read no verdict for, whatever it was.
    not_taken: usize,
}

impl IgnoredCounts {
    /// One more datagram not taken, read for no verdict.
    fn count_one(&mut self) {
        self.not_taken = self.not_taken.saturating_add(1);
    }

    /// One more datagram of the verdict `why`.
    #[cfg(feature = "scout-rx-verdicts")]
    fn count(&mut self, why: &ScoutRxIgnored) {
        let slot = match why {
            ScoutRxIgnored::Undecodable => &mut self.undecodable,
            ScoutRxIgnored::SelfEcho => &mut self.self_echo,
            ScoutRxIgnored::ForeignScout => &mut self.foreign_scout,
            ScoutRxIgnored::UnknownMid { .. } => &mut self.unknown_mid,
            ScoutRxIgnored::LocatorlessHello => &mut self.locatorless_hello,
        };
        *slot = slot.saturating_add(1);
    }

    /// How many datagrams in all.
    pub fn total(&self) -> usize {
        #[cfg(feature = "scout-rx-verdicts")]
        {
            self.undecodable
                .saturating_add(self.self_echo)
                .saturating_add(self.foreign_scout)
                .saturating_add(self.unknown_mid)
                .saturating_add(self.locatorless_hello)
                .saturating_add(self.not_taken)
        }
        #[cfg(not(feature = "scout-rx-verdicts"))]
        {
            self.not_taken
        }
    }
}

/// One decoded Hello, carrying what zenoh-pico's `_z_hello_t` carries: protocol version, the
/// peer's role, its zid, and ALL of its locators.
///
/// Mirrors `_z_hello_t` field for field; pico builds it in `_z_scout_inner`'s HELLO arm
/// (`vendor/zenoh-pico/src/session/scout.c`), including the `else` branch that clears the locator
/// vector and keeps the hello.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoutedHello {
    /// Protocol version byte, verbatim from the wire.
    pub version: u8,
    /// The peer's role, decoded from the low 2 bits of the Hello `cbyte`. A Hello whose bits name
    /// none of the three is not decoded into one ([`decode_scouted_hello`]).
    pub whatami: WhatAmI,
    /// The peer's zid, verbatim. Its length rides the `cbyte` high nibble; the codec has already
    /// applied that, so this is the id bytes alone, and a Hello naming no zid a node can have is
    /// not decoded into one ([`decode_scouted_hello`]).
    pub zid: SessionZid,
    /// EVERY locator the Hello advertised, in wire order. Empty for a locator-less Hello, which
    /// is a real peer that advertised no address and not an absence of discovery.
    pub locators: Vec<String>,
}

/// Decode one inbound scouting datagram into a [`ScoutedHello`], or `None` when it is not a
/// well-formed Hello.
///
/// This is zenoh-pico's `_z_scouting_message_decode` position in `__z_scout_loop`: a datagram
/// that fails to decode is `continue`d, never reaches the MID switch, is never recorded and never
/// ends the window.
///
/// `bytes` is the whole datagram, read by the message's document
/// (`sources/codecs/scouting_hello.scxml`): the header byte, whose locators-present flag the
/// document binds to the body's list, the body, and the extension chain the header's Z flag
/// announces. The caller has already matched the MID. A Hello whose chain carries a mandatory
/// extension is taken or refused as this build's preset says ([`ScoutingExtRule::BUILD`]), and
/// its chain judged by the build's rules ([`ChainRules::BUILD`](crate::ext_admit::ChainRules)):
/// the heap list's read, whose host reads past wherever the build does; a window over a lent table
/// reads by the rules its host hands it ([`hello_table::HelloTable::read_chains_by`]).
pub fn decode_scouted_hello(bytes: &[u8]) -> Option<ScoutedHello> {
    decode_scouted_hello_by(
        bytes,
        ScoutingExtRule::BUILD,
        crate::ext_admit::ChainRules::BUILD,
    )
}

/// [`decode_scouted_hello`] with its chain read by `rule` and judged by `rules`: the read of a
/// session's window, which reads by its session's policies
/// ([`hello_list::HelloList::read_chains_by`]).
pub fn decode_scouted_hello_by(
    bytes: &[u8],
    rule: ScoutingExtRule,
    rules: crate::ext_admit::ChainRules,
) -> Option<ScoutedHello> {
    let mut hello = ScoutingHelloView::default();
    let whatami = read_hello(bytes, rule, rules, &mut hello)?;
    let hello = hello.body;
    // A Hello naming a zid no node has is no Hello, as for zenoh's decoder
    // (`crate::scouting_message::parse_scouting` cites it).
    let zid = SessionZid::new(hello.zid.into_inner().as_slice()).ok()?;
    Some(ScoutedHello {
        version: hello.version,
        whatami,
        zid,
        locators: hello
            .locators
            .as_option()
            .map(|locs| locs.inner().iter().map(|l| l.locator.to_string()).collect())
            .unwrap_or_default(),
    })
}

/// The role the Hello `bytes` hold names, the Hello read into `view`, the caller's own, as a
/// participant reads it: each entry of its chain shown to the chain admission as the read decodes
/// it by `rules`, and the message refused where `rule` refuses the verdict. A view handed back by
/// value was moved twice on its way to the caller. `None` for bytes that are no well-formed Hello, whose chain
/// `rule` refuses, or whose role bits name no role, as zenoh's decoder refuses them
/// (`commons/zenoh-codec/src/scouting/hello.rs` @ `_ => return Err(DidntRead),`). The one read of a
/// Hello for both forms a window keeps it in, and the one hook its chain is shown to, which the
/// session's control reads show theirs to as well.
#[inline(never)]
fn read_hello<'a>(
    bytes: &'a [u8],
    rule: ScoutingExtRule,
    rules: crate::ext_admit::ChainRules,
    view: &mut ScoutingHelloView<'a>,
) -> Option<WhatAmI> {
    let mut hook = ChainAdmission::new(rules, ExtCarrier::Scouting(wire_const::S_MID_HELLO));
    ScoutingHelloView::decode_with(&mut SceCursor::new(bytes), view, &mut hook).ok()?;
    if rule.refuses(hook.verdict()) {
        return None;
    }
    WhatAmI::from_wire(view.body.cbyte)
}

/// The id the scouting machine is built under (the host gives a machine its id, and the generated
/// constructor refuses a text that is not an XML Nmtoken). A constant, so that refusal is never
/// met.
const SCOUTING_SESSION_ID: sce_rust_runtime::helpers::session_id::SessionId =
    sce_rust_runtime::session_id!("scouting");

/// zenoh's default scouting multicast locator.
pub const MULTICAST_LOCATOR_DEFAULT: &str = "udp/224.0.0.224:7446";

/// The default scouting budget, in milliseconds (pico `Z_CONFIG_SCOUTING_TIMEOUT_DEFAULT`).
pub const SCOUTING_TIMEOUT_DEFAULT_MS: u64 = 1000;

/// The default `what` mask (pico `Z_CONFIG_SCOUTING_WHAT_DEFAULT`): router and peer.
pub const SCOUTING_WHAT_DEFAULT: u8 = 0x03;

/// The tick a host that polls its sockets paces its window by, in milliseconds.
pub const SCOUT_TICK_MS: u64 = 50;

/// The first window of a scout that asks again and its longest one, in milliseconds: a Scout goes
/// out at the start of each, and the next window is twice the last, as zenoh's scout paces its
/// Scouts (`zenoh/src/net/runtime/orchestrator.rs` @ `const SCOUT_PERIOD_INCREASE_FACTOR: u32 = 2;`).
/// zenoh-pico's scout asks once for its whole budget and reads neither.
pub const SCOUT_INITIAL_PERIOD_MS: u64 = 1_000;
/// See [`SCOUT_INITIAL_PERIOD_MS`].
pub const SCOUT_MAX_PERIOD_MS: u64 = 8_000;

/// Parse a `udp/ADDR:PORT` multicast locator. An IPv6 group is bracketed, as a socket address
/// writes it (`udp/[ff05::231]:7446`). The text is cut by the grammar's one reader of an endpoint
/// ([`crate::endpoint::read_endpoint`]) and the address read by the image's one reader of
/// address text ([`crate::address_text::read_socket_addr`]), which reads what `SocketAddr`'s
/// `FromStr` reads, so a scout links no second reader of either.
///
/// The locator's config is read with zenoh-pico's keys of a UDP link
/// (`vendor/zenoh-pico/include/zenoh-pico/link/config/udp.h` @ `#define UDP_CONFIG_ARGC 3`), each
/// with the meaning it has for a scout:
/// - `iface=<name>`: the interface the Scout leaves by, as zenoh-pico's scout opens its one link on
///   the interface its locator names (`vendor/zenoh-pico/src/session/scout.c` @
///   `const char *iface = _z_str_intmap_get(&endpoint._config, UDP_CONFIG_IFACE_KEY);`) and that
///   link binds and sends by it (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
///   `static z_result_t _z_udp_posix_configure_interface(`). The last one written stands, as
///   zenoh-pico's map keeps the last value of a key (`_z_str_intmap_insert`).
/// - `tout=<ms>`: the receive timeout of the link's socket, which bounds a read that waits. A scout
///   reads only the links its wait found readable (`vendor/zenoh-pico/src/session/scout.c` @
///   `if (_z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT) < _Z_RES_OK) {`), and a window
///   here waits by readiness and never in a read, so the key is read and bounds nothing.
/// - `join=<group>`: a group a multicast link joins besides its own
///   (`vendor/zenoh-pico/src/link/multicast/udp.c` @
///   `const char *join = _z_str_intmap_get(&self->_endpoint._config, UDP_CONFIG_JOIN_KEY);`). A
///   scout's link is a unicast one, which joins nothing, so the key is read and joins nothing.
///
/// Refused, by what it is ([`ScoutingLocatorRefusal`]): a locator that is not a `udp/` group, a
/// pair with no `=`, which zenoh-pico's reader refuses as well
/// (`vendor/zenoh-pico/src/protocol/config.c` @ `_Z_ERROR_LOG(_Z_ERR_CONFIG_INVALID_VALUE);`), an
/// `iface=` whose last value is empty, which names no interface, and any other key, of the config
/// or of the metadata, by its name. zenoh-pico's reader ends at the first key it does not know and
/// keeps what came before it (`if (found == false) {`), so a key after it is dropped unread; here
/// the locator is refused instead: a scout that searches somewhere the caller did not ask about is
/// worse than an error.
///
/// Out of line: a scout and an open's lookup each read their group, and the reader inlined into
/// the scout was a second copy of it.
#[inline(never)]
pub fn parse_multicast_locator(
    locator: &str,
) -> Result<ScoutingLocator<'_>, ScoutingLocatorRefusal<'_>> {
    use crate::endpoint::{read_endpoint, EndpointView, Scheme};
    /// The keys of zenoh-pico's UDP link, `iface` the first of them.
    const KEYS: &[&str] = match Scheme::Udp.pico_config_keys() {
        Some(keys) => keys,
        None => &[],
    };
    let parts = read_endpoint(locator);
    if parts.scheme != Scheme::Udp {
        return Err(ScoutingLocatorRefusal::NotAGroup);
    }
    // zenoh-pico's link reads no key of a locator's metadata, so a reading of it with no key stops
    // at its first pair.
    let metadata = EndpointView {
        config: parts.metadata,
        ..parts
    }
    .link_config(&[]);
    let config = parts.link_config(KEYS);
    match metadata.stopped().or(config.stopped()) {
        Some(Err(pair)) => return Err(ScoutingLocatorRefusal::NoValue(pair)),
        Some(Ok(key)) => return Err(ScoutingLocatorRefusal::UnreadKey(key)),
        None => {}
    }
    let iface = config.first_value();
    if iface == Some("") {
        return Err(ScoutingLocatorRefusal::NoInterface);
    }
    let addr = crate::address_text::read_socket_addr(parts.address.as_bytes())
        .ok_or(ScoutingLocatorRefusal::NotAGroup)?;
    Ok(ScoutingLocator {
        group: (addr.ip(), addr.port()),
        iface,
    })
}

/// A scouting locator as [`parse_multicast_locator`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScoutingLocator<'a> {
    /// The group the Scout is sent to and its port.
    pub group: (core::net::IpAddr, u16),
    /// The interface the Scout leaves by, as the locator's `#iface=` names it; `None` for every
    /// interface the window walks.
    pub iface: Option<&'a str>,
}

/// Why [`parse_multicast_locator`] refuses a locator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoutingLocatorRefusal<'a> {
    /// Not a `udp/` locator whose address is a group's socket address.
    NotAGroup,
    /// A pair of the metadata or the config with no `=`, as written.
    NoValue(&'a str),
    /// An `iface=` with no name, which names no interface.
    NoInterface,
    /// A key a scout does not read, by its name.
    UnreadKey(&'a str),
}

impl<'a> ScoutingLocatorRefusal<'a> {
    /// The refusal as a log writes it: its cause in one word, and the pair or the key of the
    /// locator it names, empty where it names none. A word and the locator's own text, so a log
    /// of it carries no text form of the refusal.
    pub const fn cause(&self) -> (&'static str, &'a str) {
        match *self {
            Self::NotAGroup => ("not_a_group", ""),
            Self::NoValue(pair) => ("no_value", pair),
            Self::NoInterface => ("no_interface", ""),
            Self::UnreadKey(key) => ("unread_key", key),
        }
    }
}

/// Hand the window's peers to `on_hello` in UPSTREAM'S DELIVERY ORDER, which is the REVERSE of
/// arrival, and return how many were delivered.
///
/// This is not a detail: it is observable through both C ABIs. `_z_scout_inner` accumulates with
/// `_z_hello_slist_push_empty`, which PREPENDS (`vendor/zenoh-pico/src/collections/list.c` @
/// `_z_list_t *_z_list_push(`), and `_z_scout` then drains from the head
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_hello_slist_t *hellos = _z_scout_inner(`). So
/// a pico program's closure sees the LAST responder first. The window records in arrival order,
/// the useful order for everything else, so the reversal lives here, at the one seam where
/// upstream's contract is imitated, and not in the accumulator where it would be a strange rule
/// with no reason attached.
///
/// Delivery happens AFTER the window for the same reason: upstream's callback is not called from
/// inside the scouting loop. `_z_scout_inner` returns a list and only then is it drained, so a
/// pico program prints nothing for the whole budget and then everything at once. Firing per-Hello
/// would be a divergence in this implementation's favour, which is still a divergence.
pub fn deliver_in_upstream_order(
    hellos: &[ScoutedHello],
    mut on_hello: impl FnMut(&ScoutedHello),
) -> usize {
    for hello in hellos.iter().rev() {
        on_hello(hello);
    }
    hellos.len()
}

/// How a scouting window ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScoutOutcome {
    /// A Hello arrived and a locator was captured.
    Discovered(String),
    /// The window elapsed with no usable Hello.
    TimedOut,
    /// The scouting link was lost before the window resolved.
    LinkLost(LostCause),
    /// The bounded iteration budget was exhausted (a test guard).
    IterationLimit,
}

pub mod hello_list;
pub mod hello_table;
pub mod window;

/// A Hello datagram as the wire spells it: `[S_MID_HELLO | L][version][cbyte][zid][n][len][locator]...`,
/// the role in the low two bits of the flags byte and the zid's length less one above them.
#[cfg(test)]
fn hello_wire(whatami: u8, zid: &[u8], locators: &[&str]) -> Vec<u8> {
    const L_FLAG: u8 = 0x20;
    let header = wire_const::S_MID_HELLO | if locators.is_empty() { 0 } else { L_FLAG };
    let zid_len_m1 = u8::try_from(zid.len() - 1).expect("a zid of at most 16 bytes");
    let mut bytes = alloc::vec![
        header,
        wire_const::PROTOCOL_VERSION,
        (whatami & 0x03) | (zid_len_m1 << 4)
    ];
    bytes.extend_from_slice(zid);
    // A length as the wire writes it: seven bits a byte, the low ones first.
    let push_length = |bytes: &mut Vec<u8>, mut length: usize| {
        while length >= 0x80 {
            bytes.push(u8::try_from(length & 0x7f).expect("seven bits") | 0x80);
            length >>= 7;
        }
        bytes.push(u8::try_from(length).expect("seven bits"));
    };
    if !locators.is_empty() {
        push_length(&mut bytes, locators.len());
        for locator in locators {
            push_length(&mut bytes, locator.len());
            bytes.extend_from_slice(locator.as_bytes());
        }
    }
    bytes
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod scouting_probe;
